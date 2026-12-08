use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CompanionConfig {
    pub sleep_on_close: bool,
    pub start_minimized: bool,
    pub bridge_port: u16,
    pub shortcut: String,
    pub overlay_shortcut: String,
    pub show_overlay_on_track: bool,
    pub telegram_bot_token: String,
    pub telegram_chat_id: String,
}

impl Default for CompanionConfig {
    fn default() -> Self {
        Self {
            sleep_on_close: true,
            start_minimized: false,
            bridge_port: 24242,
            shortcut: "Ctrl+Alt+S".to_string(),
            overlay_shortcut: "Ctrl+Alt+O".to_string(),
            show_overlay_on_track: true,
            telegram_bot_token: String::new(),
            telegram_chat_id: String::new(),
        }
    }
}

impl CompanionConfig {
    pub fn telegram_enabled(&self) -> bool {
        !self.telegram_bot_token.trim().is_empty() && !self.telegram_chat_id.trim().is_empty()
    }
}

const DEFAULT_CONFIG_TEMPLATE: &str = r#"# Super Productivity Lite — Companion Configuration
# Edit this file and restart the app to apply changes.

# Destroy the WebView2 window process when closed (idle) so background RAM drops to ~10-15 MB.
# When tracking a task or in Focus Mode, closing hides the window instead so timers never stop.
sleep_on_close = true

# Boot directly into the system tray without opening the main window
start_minimized = false

# Local loopback HTTP bridge port (127.0.0.1:<port>)
bridge_port = 24242

# Global shortcut to wake/sleep the main window
shortcut = "Ctrl+Alt+S"

# Global shortcut to toggle the mini floating timer overlay
overlay_shortcut = "Ctrl+Alt+O"

# Automatically show the mini floating overlay when tracking starts
show_overlay_on_track = true

# Optional: Telegram Bot for Android notifications & quick capture
# 1. Create a bot via @BotFather -> copy token below
# 2. Message @userinfobot (or your bot) -> put your numeric chat ID below
telegram_bot_token = ""
telegram_chat_id = ""
"#;

pub fn data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("super-productivity-lite");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".super-productivity-lite");
        }
    }
    PathBuf::from(".super-productivity-lite")
}

pub fn load_or_init_config(dir: &Path) -> CompanionConfig {
    if let Err(err) = fs::create_dir_all(dir) {
        eprintln!("[config] failed to create data dir {:?}: {err}", dir);
    }
    let path = dir.join("companion.toml");
    let mut cfg = match fs::read_to_string(&path) {
        Ok(raw) => toml::from_str::<CompanionConfig>(&raw).unwrap_or_else(|err| {
            eprintln!("[config] invalid companion.toml, using defaults: {err}");
            CompanionConfig::default()
        }),
        Err(_) => {
            if let Err(err) = fs::write(&path, DEFAULT_CONFIG_TEMPLATE) {
                eprintln!("[config] failed to write template {:?}: {err}", path);
            }
            CompanionConfig::default()
        }
    };

    apply_env_overrides(&mut cfg, |k| std::env::var(k).ok());
    cfg
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

pub fn apply_env_overrides<F>(cfg: &mut CompanionConfig, get_env: F)
where
    F: Fn(&str) -> Option<String>,
{
    if let Some(v) = get_env("SP_TELEGRAM_BOT_TOKEN").filter(|s| !s.trim().is_empty()) {
        cfg.telegram_bot_token = v.trim().to_string();
    }
    if let Some(v) = get_env("SP_TELEGRAM_CHAT_ID").filter(|s| !s.trim().is_empty()) {
        cfg.telegram_chat_id = v.trim().to_string();
    }
    if let Some(v) = get_env("SP_BRIDGE_PORT") {
        if let Ok(port) = v.trim().parse::<u16>() {
            if port > 0 {
                cfg.bridge_port = port;
            }
        }
    }
    if let Some(v) = get_env("SP_SHORTCUT").filter(|s| !s.trim().is_empty()) {
        cfg.shortcut = v.trim().to_string();
    }
    if let Some(v) = get_env("SP_OVERLAY_SHORTCUT").filter(|s| !s.trim().is_empty()) {
        cfg.overlay_shortcut = v.trim().to_string();
    }
    if let Some(v) = get_env("SP_SLEEP_ON_CLOSE").and_then(|s| parse_bool(&s)) {
        cfg.sleep_on_close = v;
    }
    if let Some(v) = get_env("SP_START_MINIMIZED").and_then(|s| parse_bool(&s)) {
        cfg.start_minimized = v;
    }
    if let Some(v) = get_env("SP_SHOW_OVERLAY_ON_TRACK").and_then(|s| parse_bool(&s)) {
        cfg.show_overlay_on_track = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_template_parse_cleanly() {
        let parsed: CompanionConfig = toml::from_str(DEFAULT_CONFIG_TEMPLATE).unwrap();
        assert_eq!(parsed, CompanionConfig::default());
        assert!(!parsed.telegram_enabled());
        assert_eq!(parsed.overlay_shortcut, "Ctrl+Alt+O");
    }

    #[test]
    fn env_overrides_take_precedence() {
        let mut cfg = CompanionConfig::default();
        apply_env_overrides(&mut cfg, |k| match k {
            "SP_TELEGRAM_BOT_TOKEN" => Some(" 123:abc ".to_string()),
            "SP_TELEGRAM_CHAT_ID" => Some(" 998877 ".to_string()),
            "SP_BRIDGE_PORT" => Some("25252".to_string()),
            "SP_SLEEP_ON_CLOSE" => Some("false".to_string()),
            "SP_START_MINIMIZED" => Some("true".to_string()),
            "SP_SHOW_OVERLAY_ON_TRACK" => Some("false".to_string()),
            _ => None,
        });
        assert!(cfg.telegram_enabled());
        assert_eq!(cfg.telegram_bot_token, "123:abc");
        assert_eq!(cfg.telegram_chat_id, "998877");
        assert_eq!(cfg.bridge_port, 25252);
        assert!(!cfg.sleep_on_close);
        assert!(cfg.start_minimized);
        assert!(!cfg.show_overlay_on_track);
    }
}
