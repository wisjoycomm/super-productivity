use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 50 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct AppState {
    pub data_dir: PathBuf,
    pub pwa_dir: Option<PathBuf>,
    pub username: String,
    pub password: String,
    pub cors_origin: String,
    pub started_at: Instant,
    locks: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>,
}

impl AppState {
    pub fn new(
        data_dir: PathBuf,
        pwa_dir: Option<PathBuf>,
        username: String,
        password: String,
        cors_origin: String,
    ) -> Self {
        Self {
            data_dir,
            pwa_dir,
            username,
            password,
            cors_origin,
            started_at: Instant::now(),
            locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    async fn path_lock(&self, path: &Path) -> Arc<Mutex<()>> {
        let mut map = self.locks.lock().await;
        map.entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }
}

struct ParsedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

pub fn strong_etag(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(66);
    hex.push('"');
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex.push('"');
    hex
}

fn normalize_etag(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("W/")
        .or_else(|| trimmed.strip_prefix("w/"))
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

pub fn resolve_safe_path(root: &Path, uri_path: &str) -> Result<PathBuf, ()> {
    let decoded = percent_decode(uri_path)?;
    if decoded.contains('\0') {
        return Err(());
    }
    let mut out = root.to_path_buf();
    for seg in decoded.split(['/', '\\']) {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." || seg.contains(':') {
            return Err(());
        }
        out.push(seg);
    }
    Ok(out)
}

fn percent_decode(input: &str) -> Result<String, ()> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(());
            }
            let hi = hex_val(bytes[i + 1]).ok_or(())?;
            let lo = hex_val(bytes[i + 2]).ok_or(())?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn check_basic_auth(headers: &HashMap<String, String>, user: &str, pass: &str) -> bool {
    let Some(auth) = headers.get("authorization") else {
        return false;
    };
    let Some(token) = auth
        .strip_prefix("Basic ")
        .or_else(|| auth.strip_prefix("basic "))
    else {
        return false;
    };
    let Ok(decoded) = BASE64.decode(token.trim()) else {
        return false;
    };
    let Ok(creds) = String::from_utf8(decoded) else {
        return false;
    };
    let Some((u, p)) = creds.split_once(':') else {
        return false;
    };
    constant_time_eq(u.as_bytes(), user.as_bytes())
        && constant_time_eq(p.as_bytes(), pass.as_bytes())
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn format_http_date(time: SystemTime) -> String {
    let dt: DateTime<Utc> = time.into();
    dt.to_rfc2822().replace("+0000", "GMT")
}

struct HttpResponse {
    status: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn empty(status: &'static str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn text(status: &'static str, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".to_string(), content_type.to_string())],
            body: body.into(),
        }
    }

    fn with_header(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
}

pub async fn handle_stream(mut stream: TcpStream, state: AppState) {
    let req = match read_request(&mut stream).await {
        Ok(r) => r,
        Err(_) => return,
    };

    let resp = dispatch(req, &state).await;
    let mut head = format!("HTTP/1.1 {}\r\n", resp.status);
    for (k, v) in &resp.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\n\
         Access-Control-Allow-Origin: {}\r\n\
         Access-Control-Allow-Methods: OPTIONS, GET, HEAD, PUT, DELETE, MKCOL, PROPFIND\r\n\
         Access-Control-Allow-Headers: Authorization, Content-Type, Depth, If-Match, If-None-Match\r\n\
         Access-Control-Expose-Headers: ETag, Content-Length, Last-Modified\r\n\
         Connection: close\r\n\
         \r\n",
        resp.body.len(),
        state.cors_origin
    ));

    let _ = stream.write_all(head.as_bytes()).await;
    if !resp.body.is_empty() {
        let _ = stream.write_all(&resp.body).await;
    }
}

async fn dispatch(req: ParsedRequest, state: &AppState) -> HttpResponse {
    if req.method == "OPTIONS" {
        return HttpResponse::empty("200 OK")
            .with_header("DAV", "1, 2")
            .with_header("Allow", "OPTIONS, GET, HEAD, PUT, DELETE, MKCOL, PROPFIND");
    }

    if req.method == "GET" && req.path == "/healthz" {
        let payload = serde_json::json!({
            "ok": true,
            "pwaEnabled": state.pwa_dir.is_some(),
            "uptimeSec": state.started_at.elapsed().as_secs(),
        });
        return HttpResponse::text(
            "200 OK",
            "application/json; charset=utf-8",
            payload.to_string(),
        );
    }

    let dav_rel_path = if let Some(pwa_dir) = &state.pwa_dir {
        if req.path == "/dav" || req.path.starts_with("/dav/") {
            let stripped = req.path.strip_prefix("/dav").unwrap_or("/");
            if stripped.is_empty() {
                "/"
            } else {
                stripped
            }
        } else if req.method == "GET" || req.method == "HEAD" {
            return handle_pwa_static(pwa_dir, &req.path, req.method == "HEAD").await;
        } else {
            return HttpResponse::empty("404 Not Found");
        }
    } else {
        req.path.as_str()
    };

    if !check_basic_auth(&req.headers, &state.username, &state.password) {
        return HttpResponse::text(
            "401 Unauthorized",
            "text/plain; charset=utf-8",
            b"Unauthorized".to_vec(),
        )
        .with_header("WWW-Authenticate", "Basic realm=\"Super Productivity Sync\"");
    }

    let Ok(fs_path) = resolve_safe_path(&state.data_dir, dav_rel_path) else {
        return HttpResponse::text("400 Bad Request", "text/plain", b"Invalid path".to_vec());
    };

    match req.method.as_str() {
        "GET" => handle_get(&fs_path, false).await,
        "HEAD" => handle_get(&fs_path, true).await,
        "PUT" => handle_put(&fs_path, &req.headers, &req.body, state).await,
        "MKCOL" => handle_mkcol(&fs_path).await,
        "DELETE" => handle_delete(&fs_path, state).await,
        "PROPFIND" => handle_propfind(&fs_path, &req.path, &req.headers).await,
        _ => HttpResponse::empty("405 Method Not Allowed"),
    }
}

fn mime_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") | Some("webmanifest") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("xml") => "application/xml; charset=utf-8",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn handle_pwa_static(pwa_dir: &Path, uri_path: &str, head_only: bool) -> HttpResponse {
    let Ok(mut target) = resolve_safe_path(pwa_dir, uri_path) else {
        return HttpResponse::text("400 Bad Request", "text/plain", b"Invalid path".to_vec());
    };

    let is_dir = fs::metadata(&target).await.is_ok_and(|m| m.is_dir());
    if is_dir || uri_path == "/" {
        target = pwa_dir.join("index.html");
    } else if fs::metadata(&target).await.is_err() {
        let has_extension = target.extension().is_some();
        if has_extension {
            return HttpResponse::empty("404 Not Found");
        }
        target = pwa_dir.join("index.html");
    }

    let Ok(bytes) = fs::read(&target).await else {
        return HttpResponse::empty("404 Not Found");
    };

    let file_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let cache_control = match file_name {
        "index.html" | "ngsw.json" | "ngsw-worker.js" | "sw.js" | "manifest.json" => "no-cache",
        _ => "public, max-age=31536000, immutable",
    };
    let mime = mime_type_for_path(&target);
    HttpResponse {
        status: "200 OK",
        headers: vec![
            ("Content-Type".to_string(), mime.to_string()),
            ("Cache-Control".to_string(), cache_control.to_string()),
        ],
        body: if head_only { Vec::new() } else { bytes },
    }
}

async fn handle_get(path: &Path, head_only: bool) -> HttpResponse {
    let Ok(meta) = fs::metadata(path).await else {
        return HttpResponse::empty("404 Not Found");
    };
    if meta.is_dir() {
        return HttpResponse::empty("405 Method Not Allowed");
    }
    let Ok(bytes) = fs::read(path).await else {
        return HttpResponse::empty("404 Not Found");
    };
    let etag = strong_etag(&bytes);
    let len_str = bytes.len().to_string();
    let mut resp = HttpResponse {
        status: "200 OK",
        headers: vec![
            ("Content-Type".to_string(), "application/octet-stream".to_string()),
            ("ETag".to_string(), etag),
        ],
        body: if head_only { Vec::new() } else { bytes },
    };
    if head_only {
        resp.headers.push(("X-Content-Length".to_string(), len_str));
    }
    if let Ok(mtime) = meta.modified() {
        resp.headers.push(("Last-Modified".to_string(), format_http_date(mtime)));
    }
    resp
}

async fn handle_put(
    path: &Path,
    headers: &HashMap<String, String>,
    body: &[u8],
    state: &AppState,
) -> HttpResponse {
    let lock = state.path_lock(path).await;
    let _guard = lock.lock().await;

    let existing_bytes = fs::read(path).await.ok();
    let exists = existing_bytes.is_some();

    if let Some(if_match) = headers.get("if-match") {
        let target = normalize_etag(if_match);
        let matches = match &existing_bytes {
            Some(bytes) => target == "*" || target == strong_etag(bytes),
            None => false,
        };
        if !matches {
            return HttpResponse::empty("412 Precondition Failed");
        }
    }

    if let Some(if_none_match) = headers.get("if-none-match") {
        let target = normalize_etag(if_none_match);
        if exists {
            let current = strong_etag(existing_bytes.as_deref().unwrap_or(&[]));
            if target == "*" || target == current {
                return HttpResponse::empty("412 Precondition Failed");
            }
        }
    }

    if let Some(parent) = path.parent() {
        if let Err(err) = fs::create_dir_all(parent).await {
            eprintln!("[webdav] mkdir failed: {err}");
            return HttpResponse::empty("500 Internal Server Error");
        }
    }

    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_name = format!(
        ".tmp.{}.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
        nanos
    );
    let tmp_path = path.with_file_name(tmp_name);
    if let Err(err) = fs::write(&tmp_path, body).await {
        eprintln!("[webdav] write temp failed: {err}");
        return HttpResponse::empty("500 Internal Server Error");
    }
    if fs::rename(&tmp_path, path).await.is_err() {
        if let Err(err) = fs::write(path, body).await {
            eprintln!("[webdav] fallback write failed: {err}");
            let _ = fs::remove_file(&tmp_path).await;
            return HttpResponse::empty("500 Internal Server Error");
        }
        let _ = fs::remove_file(&tmp_path).await;
    }

    let etag = strong_etag(body);
    HttpResponse::empty(if exists { "204 No Content" } else { "201 Created" })
        .with_header("ETag", etag)
}

async fn handle_mkcol(path: &Path) -> HttpResponse {
    if fs::metadata(path).await.is_ok() {
        return HttpResponse::empty("405 Method Not Allowed");
    }
    match fs::create_dir_all(path).await {
        Ok(_) => HttpResponse::empty("201 Created"),
        Err(_) => HttpResponse::empty("409 Conflict"),
    }
}

async fn handle_delete(path: &Path, state: &AppState) -> HttpResponse {
    let lock = state.path_lock(path).await;
    let _guard = lock.lock().await;

    let Ok(meta) = fs::metadata(path).await else {
        return HttpResponse::empty("404 Not Found");
    };
    let res = if meta.is_dir() {
        fs::remove_dir_all(path).await
    } else {
        fs::remove_file(path).await
    };
    if res.is_ok() {
        HttpResponse::empty("204 No Content")
    } else {
        HttpResponse::empty("500 Internal Server Error")
    }
}

async fn handle_propfind(
    path: &Path,
    uri_path: &str,
    headers: &HashMap<String, String>,
) -> HttpResponse {
    let Ok(meta) = fs::metadata(path).await else {
        return HttpResponse::empty("404 Not Found");
    };
    let depth = headers.get("depth").map(String::as_str).unwrap_or("1");
    let clean_uri = if uri_path.is_empty() { "/" } else { uri_path };

    let mut responses = String::new();
    responses.push_str(&build_propfind_entry(path, clean_uri, &meta).await);

    if meta.is_dir() && depth != "0" {
        if let Ok(mut rd) = fs::read_dir(path).await {
            let base = clean_uri.trim_end_matches('/');
            while let Ok(Some(entry)) = rd.next_entry().await {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(".tmp.") {
                    continue;
                }
                if let Ok(child_meta) = entry.metadata().await {
                    let child_href = if base.is_empty() {
                        format!("/{name}")
                    } else {
                        format!("{base}/{name}")
                    };
                    responses.push_str(&build_propfind_entry(&entry.path(), &child_href, &child_meta).await);
                }
            }
        }
    }

    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <D:multistatus xmlns:D=\"DAV:\">\n\
         {responses}</D:multistatus>\n"
    );
    HttpResponse::text("207 Multi-Status", "application/xml; charset=utf-8", xml)
}

async fn build_propfind_entry(path: &Path, href: &str, meta: &std::fs::Metadata) -> String {
    let is_dir = meta.is_dir();
    let displayname = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let normalized_href = if is_dir && !href.ends_with('/') {
        format!("{href}/")
    } else {
        href.to_string()
    };
    let lastmod = meta
        .modified()
        .map(format_http_date)
        .unwrap_or_else(|_| "Thu, 01 Jan 1970 00:00:00 GMT".to_string());

    if is_dir {
        format!(
            "  <D:response>\n\
             \x20   <D:href>{}</D:href>\n\
             \x20   <D:propstat>\n\
             \x20     <D:prop>\n\
             \x20       <D:displayname>{}</D:displayname>\n\
             \x20       <D:getlastmodified>{}</D:getlastmodified>\n\
             \x20       <D:resourcetype><D:collection/></D:resourcetype>\n\
             \x20     </D:prop>\n\
             \x20     <D:status>HTTP/1.1 200 OK</D:status>\n\
             \x20   </D:propstat>\n\
             \x20 </D:response>\n",
            xml_escape(&normalized_href),
            xml_escape(&displayname),
            xml_escape(&lastmod)
        )
    } else {
        let bytes = fs::read(path).await.unwrap_or_default();
        let etag = strong_etag(&bytes);
        format!(
            "  <D:response>\n\
             \x20   <D:href>{}</D:href>\n\
             \x20   <D:propstat>\n\
             \x20     <D:prop>\n\
             \x20       <D:displayname>{}</D:displayname>\n\
             \x20       <D:getcontentlength>{}</D:getcontentlength>\n\
             \x20       <D:getlastmodified>{}</D:getlastmodified>\n\
             \x20       <D:getetag>{}</D:getetag>\n\
             \x20       <D:resourcetype/>\n\
             \x20       <D:getcontenttype>application/octet-stream</D:getcontenttype>\n\
             \x20     </D:prop>\n\
             \x20     <D:status>HTTP/1.1 200 OK</D:status>\n\
             \x20   </D:propstat>\n\
             \x20 </D:response>\n",
            xml_escape(&normalized_href),
            xml_escape(&displayname),
            bytes.len(),
            xml_escape(&lastmod),
            xml_escape(&etag)
        )
    }
}

async fn read_request(stream: &mut TcpStream) -> Result<ParsedRequest, ()> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = tokio::time::timeout(IO_TIMEOUT, stream.read(&mut tmp))
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(());
        }
    };

    let header_str = std::str::from_utf8(&buf[..header_end]).map_err(|_| ())?;
    let mut lines = header_str.split("\r\n");
    let req_line = lines.next().ok_or(())?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().ok_or(())?.to_ascii_uppercase();
    let target = parts.next().ok_or(())?;
    let path = target.split('?').next().unwrap_or("/").to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    if headers
        .get("expect")
        .is_some_and(|v| v.eq_ignore_ascii_case("100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
    }

    let body_start = header_end + 4;
    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));

    let body = if is_chunked {
        read_chunked_body(stream, &buf[body_start..]).await?
    } else {
        let content_len = headers
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        if content_len > MAX_BODY_BYTES {
            return Err(());
        }
        while buf.len() < body_start + content_len {
            let n = tokio::time::timeout(IO_TIMEOUT, stream.read(&mut tmp))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let end = (body_start + content_len).min(buf.len());
        buf[body_start..end].to_vec()
    };

    Ok(ParsedRequest {
        method,
        path,
        headers,
        body,
    })
}

async fn read_chunked_body(stream: &mut TcpStream, initial: &[u8]) -> Result<Vec<u8>, ()> {
    let mut raw = initial.to_vec();
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut tmp = [0u8; 4096];

    loop {
        while raw[pos..].windows(2).position(|w| w == b"\r\n").is_none() {
            let n = tokio::time::timeout(IO_TIMEOUT, stream.read(&mut tmp))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        let line_rel = raw[pos..].windows(2).position(|w| w == b"\r\n").ok_or(())?;
        let size_line = std::str::from_utf8(&raw[pos..pos + line_rel]).map_err(|_| ())?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(size_hex, 16).map_err(|_| ())?;
        pos += line_rel + 2;

        if chunk_len == 0 {
            return Ok(out);
        }
        if out.len() + chunk_len > MAX_BODY_BYTES {
            return Err(());
        }

        while raw.len() < pos + chunk_len + 2 {
            let n = tokio::time::timeout(IO_TIMEOUT, stream.read(&mut tmp))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len + 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn rejects_path_traversal_attempts() {
        let root = PathBuf::from("/srv/sync");
        assert!(resolve_safe_path(&root, "/../etc/passwd").is_err());
        assert!(resolve_safe_path(&root, "/%2e%2e/secret").is_err());
        assert!(resolve_safe_path(&root, "/C:/windows/win.ini").is_err());
        assert_eq!(
            resolve_safe_path(&root, "/sp/sync.json").unwrap(),
            root.join("sp").join("sync.json")
        );
    }

    async fn send_raw(addr: std::net::SocketAddr, raw: &[u8]) -> String {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(raw).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn webdav_lifecycle_and_cas_etag_work_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "sp-sync-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let state = AppState::new(
            dir.clone(),
            None,
            "alice".to_string(),
            "s3cr3t".to_string(),
            "*".to_string(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_state = state.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let st = server_state.clone();
                tokio::spawn(async move {
                    handle_stream(stream, st).await;
                });
            }
        });

        let health = send_raw(addr, b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(health.starts_with("HTTP/1.1 200 OK"));
        assert!(health.contains("\"ok\":true"));

        let unauth = send_raw(addr, b"GET /sync/data.json HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized"));

        let auth_hdr = format!("Basic {}", BASE64.encode("alice:s3cr3t"));

        let opts = send_raw(addr, b"OPTIONS /sync/data.json HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(opts.starts_with("HTTP/1.1 200 OK"));
        assert!(opts.contains("Access-Control-Allow-Origin: *"));

        let mkcol = send_raw(
            addr,
            format!("MKCOL /sync HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\n\r\n").as_bytes(),
        )
        .await;
        assert!(mkcol.starts_with("HTTP/1.1 201 Created"));

        let put1 = send_raw(
            addr,
            format!(
                "PUT /sync/data.json HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\nContent-Length: 9\r\n\r\n{{\"v\":1}}\r\n"
            )
            .as_bytes(),
        )
        .await;
        assert!(put1.starts_with("HTTP/1.1 201 Created"));
        let expected_etag = strong_etag(b"{\"v\":1}\r\n");
        assert!(put1.contains(&format!("ETag: {expected_etag}")));

        let propfind = send_raw(
            addr,
            format!("PROPFIND /sync HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\nDepth: 1\r\n\r\n").as_bytes(),
        )
        .await;
        assert!(propfind.starts_with("HTTP/1.1 207 Multi-Status"));
        assert!(propfind.contains("<D:displayname>data.json</D:displayname>"));
        assert!(propfind.contains(&xml_escape(&expected_etag)));

        let put2 = send_raw(
            addr,
            format!(
                "PUT /sync/data.json HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\nIf-Match: {expected_etag}\r\nContent-Length: 7\r\n\r\n{{\"v\":2}}"
            )
            .as_bytes(),
        )
        .await;
        assert!(put2.starts_with("HTTP/1.1 204 No Content"));

        let put_stale = send_raw(
            addr,
            format!(
                "PUT /sync/data.json HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\nIf-Match: {expected_etag}\r\nContent-Length: 7\r\n\r\n{{\"v\":3}}"
            )
            .as_bytes(),
        )
        .await;
        assert!(put_stale.starts_with("HTTP/1.1 412 Precondition Failed"));

        let put_exists = send_raw(
            addr,
            format!(
                "PUT /sync/data.json HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\nIf-None-Match: *\r\nContent-Length: 7\r\n\r\n{{\"v\":4}}"
            )
            .as_bytes(),
        )
        .await;
        assert!(put_exists.starts_with("HTTP/1.1 412 Precondition Failed"));

        let del = send_raw(
            addr,
            format!("DELETE /sync/data.json HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\n\r\n").as_bytes(),
        )
        .await;
        assert!(del.starts_with("HTTP/1.1 204 No Content"));

        let get_after = send_raw(
            addr,
            format!("GET /sync/data.json HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\n\r\n").as_bytes(),
        )
        .await;
        assert!(get_after.starts_with("HTTP/1.1 404 Not Found"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn serves_pwa_at_root_and_authenticated_webdav_under_dav() {
        let base = std::env::temp_dir().join(format!(
            "sp-pwa-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let data_dir = base.join("data");
        let pwa_dir = base.join("pwa");
        std::fs::create_dir_all(&pwa_dir).unwrap();
        std::fs::write(pwa_dir.join("index.html"), "<html>SP PWA</html>").unwrap();

        let state = AppState::new(
            data_dir,
            Some(pwa_dir),
            "alice".to_string(),
            "s3cr3t".to_string(),
            "*".to_string(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_state = state.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let st = server_state.clone();
                tokio::spawn(async move {
                    handle_stream(stream, st).await;
                });
            }
        });

        let root_page = send_raw(addr, b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(root_page.starts_with("HTTP/1.1 200 OK"));
        assert!(root_page.contains("SP PWA"));

        let unauth_dav = send_raw(addr, b"GET /dav/sync.json HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(unauth_dav.starts_with("HTTP/1.1 401 Unauthorized"));

        let auth_hdr = format!("Basic {}", BASE64.encode("alice:s3cr3t"));
        let put_dav = send_raw(
            addr,
            format!(
                "PUT /dav/sync.json HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\nContent-Length: 4\r\n\r\ntest"
            )
            .as_bytes(),
        )
        .await;
        assert!(put_dav.starts_with("HTTP/1.1 201 Created"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
