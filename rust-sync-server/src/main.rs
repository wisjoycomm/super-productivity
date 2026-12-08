mod config;
mod webdav;

use std::path::PathBuf;
use tokio::fs;
use tokio::net::TcpListener;
use webdav::{handle_stream, AppState};

#[tokio::main]
async fn main() {
    let config_path = std::env::var("SP_SYNC_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("server.toml"));

    let cfg = match config::load_config(&config_path) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[sp-sync-server] {err}");
            std::process::exit(1);
        }
    };

    if let Err(err) = fs::create_dir_all(&cfg.data_dir).await {
        eprintln!(
            "[sp-sync-server] failed to create data_dir {:?}: {err}",
            cfg.data_dir
        );
        std::process::exit(1);
    }

    let listener = match TcpListener::bind(&cfg.bind).await {
        Ok(l) => l,
        Err(err) => {
            eprintln!("[sp-sync-server] failed to bind {}: {err}", cfg.bind);
            std::process::exit(1);
        }
    };

    println!(
        "[sp-sync-server] listening on http://{} (data: {:?}, pwa: {:?}, user: {})",
        cfg.bind, cfg.data_dir, cfg.pwa_dir, cfg.username
    );

    let state = AppState::new(
        cfg.data_dir,
        cfg.pwa_dir,
        cfg.username,
        cfg.password,
        cfg.cors_origin,
    );

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                println!("[sp-sync-server] shutting down...");
                break;
            }
            accepted = listener.accept() => {
                if let Ok((stream, _)) = accepted {
                    let st = state.clone();
                    tokio::spawn(async move {
                        handle_stream(stream, st).await;
                    });
                }
            }
        }
    }
}
