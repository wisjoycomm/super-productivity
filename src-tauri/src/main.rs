#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod bridge;
mod config;
mod inbox;
mod memory;
mod overlay;
mod reminders;
mod runtime_state;
mod telegram;

use runtime_state::RuntimeState;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

const TRAY_ID: &str = "main-tray";

fn update_tray_tooltip(
    app: &AppHandle,
    state: &RuntimeState,
    is_awake: &Arc<AtomicBool>,
    is_hidden: &Arc<AtomicBool>,
) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let tip = state.tray_tooltip(
            is_awake.load(Ordering::Relaxed),
            is_hidden.load(Ordering::Relaxed),
        );
        let _ = tray.set_tooltip(Some(tip));
    }
}

fn wake_or_create_window(
    app: &AppHandle,
    state: &RuntimeState,
    is_awake: &Arc<AtomicBool>,
    is_hidden: &Arc<AtomicBool>,
) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        is_awake.store(true, Ordering::Relaxed);
        is_hidden.store(false, Ordering::Relaxed);
        update_tray_tooltip(app, state, is_awake, is_hidden);
        return;
    }

    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Super Productivity")
        .inner_size(1280.0, 820.0)
        .min_inner_size(480.0, 600.0)
        .center()
        .resizable(true);

    match builder.build() {
        Ok(win) => {
            let _ = win.set_focus();
            is_awake.store(true, Ordering::Relaxed);
            is_hidden.store(false, Ordering::Relaxed);
            update_tray_tooltip(app, state, is_awake, is_hidden);
        }
        Err(err) => eprintln!("[tauri] failed to build main window: {err}"),
    }
}

fn hide_window(
    app: &AppHandle,
    state: &RuntimeState,
    is_awake: &Arc<AtomicBool>,
    is_hidden: &Arc<AtomicBool>,
    hud: &overlay::OverlayController,
    show_overlay_on_track: bool,
) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
        is_hidden.store(true, Ordering::Relaxed);
        update_tray_tooltip(app, state, is_awake, is_hidden);
        if show_overlay_on_track && state.should_keep_alive_on_close() {
            hud.show();
        }
    }
}

fn force_sleep_window(
    app: &AppHandle,
    state: &RuntimeState,
    is_awake: &Arc<AtomicBool>,
    is_hidden: &Arc<AtomicBool>,
    force_sleep: &Arc<AtomicBool>,
) {
    if let Some(win) = app.get_webview_window("main") {
        force_sleep.store(true, Ordering::SeqCst);
        let _ = win.close();
        is_awake.store(false, Ordering::Relaxed);
        is_hidden.store(false, Ordering::Relaxed);
        update_tray_tooltip(app, state, is_awake, is_hidden);
    }
}

fn toggle_window(
    app: &AppHandle,
    state: &RuntimeState,
    is_awake: &Arc<AtomicBool>,
    is_hidden: &Arc<AtomicBool>,
    hud: &overlay::OverlayController,
    show_overlay_on_track: bool,
) {
    if let Some(win) = app.get_webview_window("main") {
        let is_visible = win.is_visible().unwrap_or(false);
        let is_minimized = win.is_minimized().unwrap_or(false);
        if is_visible && !is_minimized {
            if state.should_keep_alive_on_close() {
                hide_window(app, state, is_awake, is_hidden, hud, show_overlay_on_track);
            } else {
                let _ = win.close();
            }
            return;
        }
    }
    wake_or_create_window(app, state, is_awake, is_hidden);
}

fn open_folder_in_explorer(dir: &PathBuf) {
    #[cfg(target_os = "windows")]
    let _ = Command::new("explorer").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = Command::new("xdg-open").arg(dir).spawn();
}

fn main() {
    let data_dir = config::data_dir();
    let cfg = config::load_or_init_config(&data_dir);
    if cfg.telegram_enabled() {
        eprintln!("[config] telegram bot enabled");
    }

    let launched_minimized =
        cfg.start_minimized || std::env::args().any(|arg| arg == "--minimized");

    let inbox = inbox::InboxStore::load(data_dir.join("inbox.json"));
    let runtime_state = RuntimeState::default();
    let hud = overlay::OverlayController::start(runtime_state.clone());
    let tg_client = telegram::TelegramClient::new(
        cfg.telegram_bot_token.clone(),
        cfg.telegram_chat_id.clone(),
    );

    let is_awake = Arc::new(AtomicBool::new(!launched_minimized));
    let is_hidden = Arc::new(AtomicBool::new(false));
    let allow_exit = Arc::new(AtomicBool::new(false));
    let force_sleep = Arc::new(AtomicBool::new(false));
    let started_at = Instant::now();
    let sleep_on_close = cfg.sleep_on_close;
    let show_overlay_on_track = cfg.show_overlay_on_track;

    let shortcut_label = cfg.shortcut.clone();
    let overlay_shortcut_label = cfg.overlay_shortcut.clone();
    let parsed_main_sc = shortcut_label.parse::<Shortcut>().ok();
    let parsed_overlay_sc = overlay_shortcut_label.parse::<Shortcut>().ok();

    let state_shortcut = runtime_state.clone();
    let is_awake_shortcut = is_awake.clone();
    let is_hidden_shortcut = is_hidden.clone();
    let hud_shortcut = hud.clone();

    let state_setup = runtime_state.clone();
    let is_awake_setup = is_awake.clone();
    let is_hidden_setup = is_hidden.clone();
    let allow_exit_setup = allow_exit.clone();
    let force_sleep_setup = force_sleep.clone();
    let data_dir_setup = data_dir.clone();
    let hud_setup = hud.clone();
    let bridge_port = cfg.bridge_port;

    let state_run = runtime_state.clone();
    let is_awake_run = is_awake.clone();
    let is_hidden_run = is_hidden.clone();
    let force_sleep_run = force_sleep.clone();
    let allow_exit_run = allow_exit.clone();
    let hud_run = hud.clone();

    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    if parsed_overlay_sc.as_ref() == Some(shortcut) {
                        hud_shortcut.toggle();
                    } else if parsed_main_sc.as_ref() == Some(shortcut) {
                        toggle_window(
                            app,
                            &state_shortcut,
                            &is_awake_shortcut,
                            &is_hidden_shortcut,
                            &hud_shortcut,
                            show_overlay_on_track,
                        );
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let open_label = format!("Open Super Productivity ({})", shortcut_label);
            let overlay_label = format!("Toggle HUD Overlay ({})", overlay_shortcut_label);
            let open_item = MenuItemBuilder::with_id("open", open_label).build(app)?;
            let overlay_item = MenuItemBuilder::with_id("overlay", overlay_label).build(app)?;
            let lock_item =
                CheckMenuItemBuilder::with_id("overlay_lock", "Lock HUD Overlay (Click-Through)")
                    .checked(hud_setup.is_click_through())
                    .build(app)?;
            let hide_item =
                MenuItemBuilder::with_id("hide", "Hide to Tray (Keep Timer)").build(app)?;
            let sleep_item =
                MenuItemBuilder::with_id("sleep", "Force Sleep (Free RAM)").build(app)?;
            let autostart_item =
                CheckMenuItemBuilder::with_id("autostart", "Start with Windows (Minimized)")
                    .checked(autostart::is_enabled())
                    .build(app)?;
            let config_item =
                MenuItemBuilder::with_id("config", "Open Config Folder").build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit").build(app)?;

            let menu = MenuBuilder::new(app)
                .items(&[
                    &open_item,
                    &overlay_item,
                    &lock_item,
                    &hide_item,
                    &sleep_item,
                    &autostart_item,
                    &config_item,
                    &quit_item,
                ])
                .build()?;

            let state_menu = state_setup.clone();
            let is_awake_menu = is_awake_setup.clone();
            let is_hidden_menu = is_hidden_setup.clone();
            let force_sleep_menu = force_sleep_setup.clone();
            let allow_exit_menu = allow_exit_setup.clone();
            let data_dir_menu = data_dir_setup.clone();
            let autostart_item_menu = autostart_item.clone();
            let lock_item_menu = lock_item.clone();
            let hud_menu = hud_setup.clone();

            let state_tray = state_setup.clone();
            let is_awake_tray = is_awake_setup.clone();
            let is_hidden_tray = is_hidden_setup.clone();

            let mut tray_builder = TrayIconBuilder::with_id(TRAY_ID)
                .menu(&menu)
                .tooltip("Super Productivity Lite")
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "open" => wake_or_create_window(
                        app,
                        &state_menu,
                        &is_awake_menu,
                        &is_hidden_menu,
                    ),
                    "overlay" => hud_menu.toggle(),
                    "overlay_lock" => {
                        let next = !hud_menu.is_click_through();
                        hud_menu.set_click_through(next);
                        let _ = lock_item_menu.set_checked(next);
                    }
                    "hide" => hide_window(
                        app,
                        &state_menu,
                        &is_awake_menu,
                        &is_hidden_menu,
                        &hud_menu,
                        show_overlay_on_track,
                    ),
                    "sleep" => force_sleep_window(
                        app,
                        &state_menu,
                        &is_awake_menu,
                        &is_hidden_menu,
                        &force_sleep_menu,
                    ),
                    "autostart" => {
                        let next = !autostart::is_enabled();
                        if let Err(err) = autostart::set_enabled(next) {
                            eprintln!("[autostart] failed to update registry: {err}");
                        }
                        let _ = autostart_item_menu.set_checked(autostart::is_enabled());
                    }
                    "config" => open_folder_in_explorer(&data_dir_menu),
                    "quit" => {
                        allow_exit_menu.store(true, Ordering::SeqCst);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(move |tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        wake_or_create_window(
                            tray.app_handle(),
                            &state_tray,
                            &is_awake_tray,
                            &is_hidden_tray,
                        );
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            tray_builder.build(app)?;

            if !launched_minimized {
                wake_or_create_window(app.handle(), &state_setup, &is_awake_setup, &is_hidden_setup);
            } else {
                update_tray_tooltip(app.handle(), &state_setup, &is_awake_setup, &is_hidden_setup);
            }

            if !shortcut_label.trim().is_empty() {
                if let Err(err) = app.global_shortcut().register(shortcut_label.as_str()) {
                    eprintln!("[shortcut] could not register '{}': {err}", shortcut_label);
                }
            }
            if !overlay_shortcut_label.trim().is_empty() {
                if let Err(err) = app.global_shortcut().register(overlay_shortcut_label.as_str()) {
                    eprintln!(
                        "[shortcut] could not register '{}': {err}",
                        overlay_shortcut_label
                    );
                }
            }

            let inbox_bridge = inbox.clone();
            let state_bridge = state_setup.clone();
            let tg_bridge = tg_client.clone();
            let is_awake_bridge = is_awake_setup.clone();
            let is_hidden_bridge = is_hidden_setup.clone();

            let app_snap = app.handle().clone();
            let state_snap = state_setup.clone();
            let is_awake_snap = is_awake_setup.clone();
            let is_hidden_snap = is_hidden_setup.clone();
            let hud_snap = hud_setup.clone();
            let on_snapshot_applied: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |started| {
                update_tray_tooltip(&app_snap, &state_snap, &is_awake_snap, &is_hidden_snap);
                hud_snap.refresh();
                if show_overlay_on_track && started {
                    hud_snap.show();
                }
            });

            let app_wake_bridge = app.handle().clone();
            let state_wake_bridge = state_setup.clone();
            let is_awake_wake_bridge = is_awake_setup.clone();
            let is_hidden_wake_bridge = is_hidden_setup.clone();
            let on_wake_bridge: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                let app_main = app_wake_bridge.clone();
                let st = state_wake_bridge.clone();
                let aw = is_awake_wake_bridge.clone();
                let hd = is_hidden_wake_bridge.clone();
                let _ = app_wake_bridge.run_on_main_thread(move || {
                    wake_or_create_window(&app_main, &st, &aw, &hd);
                });
            });

            let hud_show = hud_setup.clone();
            let on_show_overlay: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                hud_show.show();
            });

            let hud_hide = hud_setup.clone();
            let on_hide_overlay: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                hud_hide.hide();
            });

            let hud_toggle = hud_setup.clone();
            let on_toggle_overlay: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                hud_toggle.toggle();
            });

            tauri::async_runtime::spawn(async move {
                bridge::run_bridge(
                    bridge_port,
                    inbox_bridge,
                    state_bridge,
                    tg_bridge,
                    is_awake_bridge,
                    is_hidden_bridge,
                    started_at,
                    on_snapshot_applied,
                    on_wake_bridge,
                    on_show_overlay,
                    on_hide_overlay,
                    on_toggle_overlay,
                )
                .await;
            });

            let state_rem = state_setup.clone();
            let tg_rem = tg_client.clone();
            tauri::async_runtime::spawn(async move {
                reminders::run_reminder_loop(state_rem, tg_rem).await;
            });

            if let Some(tg_poll) = tg_client {
                let app_handle = app.handle().clone();
                let state_tg = state_setup.clone();
                let is_awake_tg = is_awake_setup.clone();
                let is_hidden_tg = is_hidden_setup.clone();
                let state_wake = state_setup.clone();
                let is_awake_wake = is_awake_setup.clone();
                let is_hidden_wake = is_hidden_setup.clone();
                let inbox_tg = inbox.clone();
                let on_wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                    let app_main = app_handle.clone();
                    let st = state_wake.clone();
                    let aw = is_awake_wake.clone();
                    let hd = is_hidden_wake.clone();
                    let _ = app_handle.run_on_main_thread(move || {
                        wake_or_create_window(&app_main, &st, &aw, &hd);
                    });
                });
                tauri::async_runtime::spawn(async move {
                    telegram::run_polling_loop(
                        tg_poll,
                        inbox_tg,
                        state_tg,
                        is_awake_tg,
                        is_hidden_tg,
                        on_wake,
                    )
                    .await;
                });
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(move |app_handle, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            if allow_exit_run.load(Ordering::SeqCst) {
                return;
            }
            if force_sleep_run.swap(false, Ordering::SeqCst) {
                return;
            }
            if sleep_on_close && state_run.should_keep_alive_on_close() {
                api.prevent_close();
                hide_window(
                    app_handle,
                    &state_run,
                    &is_awake_run,
                    &is_hidden_run,
                    &hud_run,
                    show_overlay_on_track,
                );
            }
        }
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Destroyed,
            ..
        } if label == "main" => {
            is_awake_run.store(false, Ordering::Relaxed);
            is_hidden_run.store(false, Ordering::Relaxed);
            update_tray_tooltip(app_handle, &state_run, &is_awake_run, &is_hidden_run);
        }
        RunEvent::ExitRequested { api, .. } => {
            if sleep_on_close && !allow_exit_run.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use tauri_plugin_global_shortcut::Shortcut;

    #[test]
    fn default_shortcuts_parse_cleanly() {
        assert!("Ctrl+Alt+S".parse::<Shortcut>().is_ok());
        assert!("Ctrl+Alt+O".parse::<Shortcut>().is_ok());
    }
}
