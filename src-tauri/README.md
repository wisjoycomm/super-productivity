# Super Productivity Lite (Tauri 2 + Rust Companion)

Lightweight Windows desktop wrapper around the full Super Productivity Angular app (including multi-provider `ai-command`, live tracking seconds, and 2-way `LiteCompanionService`), designed to run continuously with minimal memory.

## Key Features

- **Smart Sleep-to-Tray (`sleep_on_close = true`):**
  - When **idle**: closing the window destroys the WebView2 renderer process so background RAM drops to ~10–15 MB while Rust keeps running in the system tray (along with background task reminders & Telegram bot).
  - When **tracking a task or in Focus Mode**: closing the window automatically hides it to the tray instead of destroying it, keeping your live timer and Pomodoro running uninterrupted.
  - Press `Ctrl+Alt+S` or click the tray icon to wake/restore anytime with IndexedDB data preserved.
- **Start Minimized & Windows Autostart:**
  - Toggle **Start with Windows (Minimized)** right from the tray menu (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`), or set `start_minimized = true` in `companion.toml` so boot creates zero WebView2 processes until needed.
- **Always-on-Top Mini Floating Overlay (`Ctrl+Alt+O`):**
  - Standalone ~4 KB floating timer bar showing the active task, live ticking clock, **Play/Pause**, **Mark Done (`✓`)**, **Open Main Window**, and **Close** controls (set `show_overlay_on_track = true` to auto-open on tracking).
- **Local Loopback Bridge (`http://127.0.0.1:24242`):**
  - `GET /health`, `POST /snapshot`, `GET /inbox`, `POST /inbox/ack`, `POST /command`, `GET /commands`, `POST /notify`, `POST /proxy`.
- **Optional Telegram Bot (for Android push + quick capture):**
  Open the config folder from the tray menu (**Open Config Folder**) and fill in `telegram_bot_token` and `telegram_chat_id` inside `companion.toml`, then restart the app.

## Build (Slim Desktop + Android PWA)

```powershell
node tools/build-tauri-win.js
```

Outputs:

- Desktop binary: `src-tauri/target/release/super-productivity-lite.exe`
- Offline Android PWA bundle: `dist/pwa/` (can be hosted at `/` via `rust-sync-server`)
