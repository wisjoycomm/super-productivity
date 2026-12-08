# Ultra-Lightweight Rust WebDAV Sync & Custom Android PWA Server (`sp-sync-server`)

A single-binary Rust server built for Super Productivity Lite (Desktop + custom Android PWA), with:

- **Strong SHA-256 ETags** + atomic per-path `If-Match` / `If-None-Match` CAS writes (`412 Precondition Failed` on stale overwrites)
- **Built-in CORS headers** so WebView2 / Android / browsers sync directly
- **Optional Android PWA Hosting (`SP_SYNC_PWA_DIR`):** Serves your custom `dist/pwa` bundle (including `ai-command` multi-provider) at `/` so Android Chrome can **Install / Add to Home Screen** and run offline, while exposing authenticated WebDAV sync at `/dav`.
- **Tiny footprint** (~2–5 MB RAM, ~0.7 MB binary)

## Run locally (Windows or Linux)

### Mode 1: WebDAV Sync only (endpoint at `/`)

```powershell
$env:SP_SYNC_USER = "admin"
$env:SP_SYNC_PASSWORD = "your-strong-password"
./target/release/sp-sync-server.exe
```

### Mode 2: Custom Android PWA at `/` + WebDAV Sync at `/dav`

```powershell
$env:SP_SYNC_USER = "admin"
$env:SP_SYNC_PASSWORD = "your-strong-password"
$env:SP_SYNC_PWA_DIR = "../dist/pwa"
./target/release/sp-sync-server.exe
```

Or run via Docker:

```bash
docker compose up -d --build
```

## Connect Super Productivity

1. Open **Settings → Sync & Backup → Sync Provider → WebDAV**
2. **Server URL:**
   - Mode 1: `http://127.0.0.1:8080` (or `https://sync.yourdomain.com`)
   - Mode 2: `https://sync.yourdomain.com/dav`
3. **Username / Password:** matching `SP_SYNC_USER` and `SP_SYNC_PASSWORD`
4. **Sync folder path:** `super-productivity`

On Android, open `https://sync.yourdomain.com` in Chrome → **Install app / Add to Home Screen** to use your exact custom build with multi-provider AI offline!

## Health check

`GET /healthz` returns `{"ok":true,"pwaEnabled":...,"uptimeSec":...}` without authentication.
