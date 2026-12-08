use crate::inbox::InboxStore;
use crate::memory::current_rss_mb;
use crate::runtime_state::{RuntimeState, SnapshotPayload};
use crate::telegram::TelegramClient;
use chrono::Utc;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Method, Url};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub body: String,
}

#[derive(Debug, Deserialize)]
struct AckRequest {
    ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CommandRequest {
    action: String,
}

#[derive(Debug, Deserialize)]
struct NotifyRequest {
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default = "default_true")]
    telegram: bool,
}

#[derive(Debug, Deserialize)]
struct ProxyRequest {
    #[serde(default = "default_get")]
    method: String,
    url: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_get() -> String {
    "GET".to_string()
}

pub fn is_blocked_proxy_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw).map_err(|_| "Invalid proxy URL".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Only http:// and https:// URLs are allowed".to_string());
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty()
        || host == "169.254.169.254"
        || host == "metadata.google.internal"
        || host == "[fd00:ec2::254]"
        || host == "fd00:ec2::254"
    {
        return Err("Blocked target host".to_string());
    }
    Ok(parsed)
}

#[allow(clippy::too_many_arguments)]
pub async fn run_bridge(
    port: u16,
    inbox: InboxStore,
    state: RuntimeState,
    telegram: Option<TelegramClient>,
    is_awake: Arc<AtomicBool>,
    is_hidden: Arc<AtomicBool>,
    started_at: Instant,
    on_snapshot_applied: Arc<dyn Fn(bool) + Send + Sync>,
    on_wake: Arc<dyn Fn() + Send + Sync>,
    on_show_overlay: Arc<dyn Fn() + Send + Sync>,
    on_hide_overlay: Arc<dyn Fn() + Send + Sync>,
    on_toggle_overlay: Arc<dyn Fn() + Send + Sync>,
) {
    let addr = format!("127.0.0.1:{port}");
    let listener = match TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(err) => {
            eprintln!("[bridge] failed to bind {addr}: {err}");
            return;
        }
    };
    eprintln!("[bridge] listening on http://{addr}");
    let proxy_client = Client::builder()
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_else(|_| Client::new());

    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let inbox = inbox.clone();
        let state = state.clone();
        let telegram = telegram.clone();
        let is_awake = is_awake.clone();
        let is_hidden = is_hidden.clone();
        let proxy_client = proxy_client.clone();
        let on_snapshot_applied = on_snapshot_applied.clone();
        let on_wake = on_wake.clone();
        let on_show_overlay = on_show_overlay.clone();
        let on_hide_overlay = on_hide_overlay.clone();
        let on_toggle_overlay = on_toggle_overlay.clone();
        tokio::spawn(async move {
            handle_connection(
                stream,
                inbox,
                state,
                telegram,
                is_awake,
                is_hidden,
                started_at,
                proxy_client,
                on_snapshot_applied,
                on_wake,
                on_show_overlay,
                on_hide_overlay,
                on_toggle_overlay,
            )
            .await;
        });
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_connection(
    mut stream: TcpStream,
    inbox: InboxStore,
    state: RuntimeState,
    telegram: Option<TelegramClient>,
    is_awake: Arc<AtomicBool>,
    is_hidden: Arc<AtomicBool>,
    started_at: Instant,
    proxy_client: Client,
    on_snapshot_applied: Arc<dyn Fn(bool) + Send + Sync>,
    on_wake: Arc<dyn Fn() + Send + Sync>,
    on_show_overlay: Arc<dyn Fn() + Send + Sync>,
    on_hide_overlay: Arc<dyn Fn() + Send + Sync>,
    on_toggle_overlay: Arc<dyn Fn() + Send + Sync>,
) {
    let Ok(req) = read_http_request(&mut stream).await else {
        return;
    };

    let (status, content_type, body) = if req.method == "OPTIONS" {
        ("204 No Content", "text/plain", String::new())
    } else if req.method == "GET" && req.path == "/health" {
        let summary = state.summary();
        let payload = serde_json::json!({
            "ok": true,
            "awake": is_awake.load(Ordering::Relaxed),
            "hidden": is_hidden.load(Ordering::Relaxed),
            "rssMb": current_rss_mb(),
            "uptimeSec": started_at.elapsed().as_secs(),
            "pendingInbox": inbox.len(),
            "telegramEnabled": telegram.is_some(),
            "isTracking": summary.is_tracking,
            "currentTaskTitle": summary.current_task_title,
            "currentTaskTimeSpentMs": summary.current_task_time_spent_ms,
            "snapshotAtMs": summary.snapshot_at_ms,
            "isFocusActive": summary.is_focus_active,
            "todayCount": summary.today_count,
            "armedReminders": summary.armed_reminders,
            "connected": summary.connected,
        });
        ("200 OK", "application/json", payload.to_string())
    } else if req.method == "GET" && req.path == "/inbox" {
        let payload = serde_json::json!({ "items": inbox.list() });
        ("200 OK", "application/json", payload.to_string())
    } else if req.method == "POST" && req.path == "/inbox/ack" {
        match serde_json::from_str::<AckRequest>(&req.body) {
            Ok(ack) => {
                let removed = inbox.ack(&ack.ids);
                (
                    "200 OK",
                    "application/json",
                    serde_json::json!({ "removed": removed }).to_string(),
                )
            }
            Err(_) => (
                "400 Bad Request",
                "application/json",
                r#"{"error":"Invalid JSON body; expected { ids: string[] }"}"#.to_string(),
            ),
        }
    } else if req.method == "POST" && req.path == "/snapshot" {
        match serde_json::from_str::<SnapshotPayload>(&req.body) {
            Ok(snap) => {
                let tracking_started = state.apply_snapshot(snap, Utc::now().timestamp_millis());
                on_snapshot_applied(tracking_started);
                ("200 OK", "application/json", r#"{"ok":true}"#.to_string())
            }
            Err(_) => (
                "400 Bad Request",
                "application/json",
                r#"{"error":"Invalid snapshot payload"}"#.to_string(),
            ),
        }
    } else if req.method == "GET" && req.path == "/commands" {
        let payload = serde_json::json!({ "commands": state.drain_commands() });
        ("200 OK", "application/json", payload.to_string())
    } else if req.method == "POST" && req.path == "/command" {
        match serde_json::from_str::<CommandRequest>(&req.body) {
            Ok(cmd) => {
                match cmd.action.as_str() {
                    "wake" => on_wake(),
                    "showOverlay" => on_show_overlay(),
                    "hideOverlay" => on_hide_overlay(),
                    "toggleOverlay" => on_toggle_overlay(),
                    "togglePlay" | "markCurrentDone" => {
                        if !is_awake.load(Ordering::Relaxed) {
                            on_wake();
                        }
                        state.push_command(cmd.action);
                    }
                    _ => {
                        return write_http_response(
                            &mut stream,
                            "400 Bad Request",
                            "application/json",
                            r#"{"error":"Unknown command action"}"#,
                        )
                        .await;
                    }
                }
                ("200 OK", "application/json", r#"{"ok":true}"#.to_string())
            }
            Err(_) => (
                "400 Bad Request",
                "application/json",
                r#"{"error":"Invalid JSON body; expected { action: string }"}"#.to_string(),
            ),
        }
    } else if req.method == "POST" && req.path == "/notify" {
        match serde_json::from_str::<NotifyRequest>(&req.body) {
            Ok(n) => {
                let mut telegram_sent = false;
                if n.telegram {
                    if let Some(tg) = &telegram {
                        let formatted = if n.body.trim().is_empty() {
                            n.title.clone()
                        } else {
                            format!("{}\n{}", n.title, n.body)
                        };
                        if let Err(err) = tg.send_message(&formatted).await {
                            eprintln!("[bridge] telegram send failed: {err}");
                        } else {
                            telegram_sent = true;
                        }
                    }
                }
                (
                    "200 OK",
                    "application/json",
                    serde_json::json!({ "ok": true, "telegramSent": telegram_sent }).to_string(),
                )
            }
            Err(_) => (
                "400 Bad Request",
                "application/json",
                r#"{"error":"Invalid JSON body; expected { title: string }"}"#.to_string(),
            ),
        }
    } else if req.method == "POST" && req.path == "/proxy" {
        handle_proxy(&proxy_client, &req.body).await
    } else {
        (
            "404 Not Found",
            "application/json",
            r#"{"error":"Not found"}"#.to_string(),
        )
    };

    write_http_response(&mut stream, status, content_type, &body).await;
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) {
    let response = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type\r\n\
         Connection: close\r\n\
         \r\n\
         {body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

async fn handle_proxy(
    client: &Client,
    raw_body: &str,
) -> (&'static str, &'static str, String) {
    let Ok(proxy_req) = serde_json::from_str::<ProxyRequest>(raw_body) else {
        return (
            "400 Bad Request",
            "application/json",
            r#"{"error":"Invalid proxy request"}"#.to_string(),
        );
    };
    let target = match is_blocked_proxy_url(&proxy_req.url) {
        Ok(u) => u,
        Err(msg) => {
            return (
                "400 Bad Request",
                "application/json",
                serde_json::json!({ "error": msg }).to_string(),
            );
        }
    };
    let Ok(method) = Method::from_bytes(proxy_req.method.trim().to_ascii_uppercase().as_bytes())
    else {
        return (
            "400 Bad Request",
            "application/json",
            r#"{"error":"Invalid HTTP method"}"#.to_string(),
        );
    };

    let mut header_map = HeaderMap::new();
    for (k, v) in proxy_req.headers {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            header_map.insert(name, val);
        }
    }

    let mut builder = client.request(method, target).headers(header_map);
    if let Some(b) = proxy_req.body {
        builder = builder.body(b);
    }

    match builder.send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let mut resp_headers = HashMap::new();
            for (k, v) in resp.headers() {
                if let Ok(val) = v.to_str() {
                    resp_headers.insert(k.as_str().to_string(), val.to_string());
                }
            }
            let text = resp.text().await.unwrap_or_default();
            (
                "200 OK",
                "application/json",
                serde_json::json!({
                    "status": status,
                    "headers": resp_headers,
                    "body": text,
                })
                .to_string(),
            )
        }
        Err(err) => (
            "502 Bad Gateway",
            "application/json",
            serde_json::json!({ "error": err.to_string() }).to_string(),
        ),
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest, ()> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let read_res = tokio::time::timeout(READ_TIMEOUT, stream.read(&mut tmp))
            .await
            .map_err(|_| ())?;
        let n = read_res.map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > 16 * 1024 {
            return Err(());
        }
    };

    let header_str = std::str::from_utf8(&buf[..header_end]).map_err(|_| ())?;
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next().ok_or(())?;
    let mut req_parts = request_line.split_whitespace();
    let method = req_parts.next().ok_or(())?.to_ascii_uppercase();
    let raw_target = req_parts.next().ok_or(())?;
    let path = raw_target.split('?').next().unwrap_or("/").to_string();

    let content_length = lines
        .find_map(|line| {
            let (name, val) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                val.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0)
        .min(MAX_BODY_BYTES);

    let body_start = header_end + 4;
    while buf.len() < body_start + content_length {
        let read_res = tokio::time::timeout(READ_TIMEOUT, stream.read(&mut tmp))
            .await
            .map_err(|_| ())?;
        let n = read_res.map_err(|_| ())?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    let body_end = (body_start + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[body_start..body_end]).into_owned();
    Ok(HttpRequest { method, path, body })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_crlf_header_boundary() {
        let raw = b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n";
        assert_eq!(find_header_end(raw), Some(raw.len() - 4));
        assert_eq!(find_header_end(b"GET /health HTTP/1.1\r\n"), None);
    }

    #[test]
    fn blocks_cloud_metadata_and_non_http_proxy_urls() {
        assert!(is_blocked_proxy_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(is_blocked_proxy_url("http://metadata.google.internal./").is_err());
        assert!(is_blocked_proxy_url("file:///C:/Windows/win.ini").is_err());
        assert!(is_blocked_proxy_url("https://example.com/dav").is_ok());
    }
}
