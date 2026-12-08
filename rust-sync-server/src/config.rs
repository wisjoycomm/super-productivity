use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ServerConfig {
    pub bind: String,
    pub data_dir: PathBuf,
    pub pwa_dir: Option<PathBuf>,
    pub username: String,
    pub password: String,
    pub cors_origin: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:8080".to_string(),
            data_dir: PathBuf::from("./data"),
            pwa_dir: None,
            username: "admin".to_string(),
            password: String::new(),
            cors_origin: "*".to_string(),
        }
    }
}

const DEFAULT_SERVER_TOML: &str = r#"# Super Productivity Rust WebDAV Sync Server Configuration
bind = "0.0.0.0:8080"
data_dir = "./data"
# Optional: path to built Angular PWA (dist/pwa) to serve the Android/Web app at /
# When set, WebDAV sync moves to /dav/ (e.g. https://your-domain/dav)
# pwa_dir = "./pwa"
username = "admin"
# Set a strong password here or via the SP_SYNC_PASSWORD environment variable:
password = ""
cors_origin = "*"
"#;

pub fn load_config(config_path: &PathBuf) -> Result<ServerConfig, String> {
    let mut cfg = match fs::read_to_string(config_path) {
        Ok(raw) => toml::from_str::<ServerConfig>(&raw)
            .map_err(|e| format!("Invalid {}: {e}", config_path.display()))?,
        Err(_) => {
            if let Some(parent) = config_path.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            let _ = fs::write(config_path, DEFAULT_SERVER_TOML);
            ServerConfig::default()
        }
    };

    apply_env(&mut cfg, |k| std::env::var(k).ok());

    if cfg.password.trim().is_empty() {
        return Err(format!(
            "Sync password is empty. Set SP_SYNC_PASSWORD env var or edit password in {}",
            config_path.display()
        ));
    }

    Ok(cfg)
}

pub fn apply_env<F>(cfg: &mut ServerConfig, get_env: F)
where
    F: Fn(&str) -> Option<String>,
{
    if let Some(v) = get_env("SP_SYNC_BIND").filter(|s| !s.trim().is_empty()) {
        cfg.bind = v.trim().to_string();
    }
    if let Some(v) = get_env("SP_SYNC_DATA_DIR").filter(|s| !s.trim().is_empty()) {
        cfg.data_dir = PathBuf::from(v.trim());
    }
    if let Some(v) = get_env("SP_SYNC_PWA_DIR").filter(|s| !s.trim().is_empty()) {
        cfg.pwa_dir = Some(PathBuf::from(v.trim()));
    }
    if let Some(v) = get_env("SP_SYNC_USER").filter(|s| !s.trim().is_empty()) {
        cfg.username = v.trim().to_string();
    }
    if let Some(v) = get_env("SP_SYNC_PASSWORD").filter(|s| !s.trim().is_empty()) {
        cfg.password = v.trim().to_string();
    }
    if let Some(v) = get_env("SP_SYNC_CORS_ORIGIN").filter(|s| !s.trim().is_empty()) {
        cfg.cors_origin = v.trim().to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_template_and_applies_env_overrides() {
        let mut cfg: ServerConfig = toml::from_str(DEFAULT_SERVER_TOML).unwrap();
        assert_eq!(cfg.bind, "0.0.0.0:8080");
        assert!(cfg.pwa_dir.is_none());
        apply_env(&mut cfg, |k| match k {
            "SP_SYNC_BIND" => Some("127.0.0.1:9090".to_string()),
            "SP_SYNC_PWA_DIR" => Some("./pwa".to_string()),
            "SP_SYNC_USER" => Some("myuser".to_string()),
            "SP_SYNC_PASSWORD" => Some("secret123".to_string()),
            _ => None,
        });
        assert_eq!(cfg.bind, "127.0.0.1:9090");
        assert_eq!(cfg.pwa_dir, Some(PathBuf::from("./pwa")));
        assert_eq!(cfg.username, "myuser");
        assert_eq!(cfg.password, "secret123");
    }
}
