use crate::inbox::InboxStore;
use crate::memory::current_rss_mb;
use crate::runtime_state::RuntimeState;
use reqwest::Client;
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramCommand {
    Help,
    Add(String),
    Inbox,
    Today,
    Remind { minutes: u64, message: String },
    Status,
    Wake,
}

pub fn parse_command(text: &str) -> TelegramCommand {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return TelegramCommand::Help;
    }
    if !trimmed.starts_with('/') {
        return TelegramCommand::Add(trimmed.to_string());
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let raw_cmd = parts.next().unwrap_or("");
    let cmd = raw_cmd.split('@').next().unwrap_or("").to_ascii_lowercase();
    let arg = parts.next().unwrap_or("").trim();

    match cmd.as_str() {
        "/start" | "/help" => TelegramCommand::Help,
        "/add" => {
            if arg.is_empty() {
                TelegramCommand::Help
            } else {
                TelegramCommand::Add(arg.to_string())
            }
        }
        "/inbox" => TelegramCommand::Inbox,
        "/today" => TelegramCommand::Today,
        "/status" => TelegramCommand::Status,
        "/wake" => TelegramCommand::Wake,
        "/remind" => {
            let mut rparts = arg.splitn(2, char::is_whitespace);
            let mins_str = rparts.next().unwrap_or("");
            let msg = rparts.next().unwrap_or("").trim();
            if let Ok(minutes) = mins_str.parse::<u64>() {
                if (1..=1440).contains(&minutes) && !msg.is_empty() {
                    return TelegramCommand::Remind {
                        minutes,
                        message: msg.to_string(),
                    };
                }
            }
            TelegramCommand::Help
        }
        _ => TelegramCommand::Help,
    }
}

#[derive(Clone)]
pub struct TelegramClient {
    http: Client,
    bot_token: String,
    chat_id: String,
}

impl TelegramClient {
    pub fn new(bot_token: String, chat_id: String) -> Option<Self> {
        if bot_token.trim().is_empty() || chat_id.trim().is_empty() {
            return None;
        }
        let http = Client::builder()
            .timeout(Duration::from_secs(35))
            .build()
            .ok()?;
        Some(Self {
            http,
            bot_token: bot_token.trim().to_string(),
            chat_id: chat_id.trim().to_string(),
        })
    }

    fn api_url(&self, method: &str) -> String {
        format!("https://api.telegram.org/bot{}/{}", self.bot_token, method)
    }

    pub async fn send_message(&self, text: &str) -> Result<(), String> {
        let payload = serde_json::json!({
            "chat_id": self.chat_id,
            "text": text,
        });
        let res = self
            .http
            .post(self.api_url("sendMessage"))
            .json(&payload)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            let status = res.status();
            let body = res.text().await.unwrap_or_default();
            return Err(format!("Telegram HTTP {status}: {body}"));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct GetUpdatesResponse {
    ok: bool,
    #[serde(default)]
    result: Vec<TgUpdate>,
}

#[derive(Debug, Deserialize)]
struct TgUpdate {
    update_id: i64,
    message: Option<TgMessage>,
}

#[derive(Debug, Deserialize)]
struct TgMessage {
    chat: TgChat,
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TgChat {
    id: i64,
}

pub async fn run_polling_loop(
    client: TelegramClient,
    inbox: InboxStore,
    state: RuntimeState,
    is_awake: Arc<AtomicBool>,
    is_hidden: Arc<AtomicBool>,
    on_wake: Arc<dyn Fn() + Send + Sync>,
) {
    let mut offset: i64 = 0;
    loop {
        let url = format!(
            "{}?timeout=25&allowed_updates=[\"message\"]&offset={}",
            client.api_url("getUpdates"),
            offset
        );
        match client.http.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(parsed) = resp.json::<GetUpdatesResponse>().await {
                    if parsed.ok {
                        for upd in parsed.result {
                            offset = upd.update_id + 1;
                            if let Some(msg) = upd.message {
                                if msg.chat.id.to_string() != client.chat_id {
                                    continue;
                                }
                                if let Some(text) = msg.text {
                                    handle_incoming(
                                        &client,
                                        &inbox,
                                        &state,
                                        &is_awake,
                                        &is_hidden,
                                        &on_wake,
                                        &text,
                                    )
                                    .await;
                                }
                            }
                        }
                    }
                }
            }
            Ok(resp) => {
                eprintln!("[telegram] getUpdates status {}", resp.status());
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            Err(err) => {
                eprintln!("[telegram] poll error: {err}");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

async fn handle_incoming(
    client: &TelegramClient,
    inbox: &InboxStore,
    state: &RuntimeState,
    is_awake: &Arc<AtomicBool>,
    is_hidden: &Arc<AtomicBool>,
    on_wake: &Arc<dyn Fn() + Send + Sync>,
    text: &str,
) {
    let reply = match parse_command(text) {
        TelegramCommand::Help => concat!(
            "Super Productivity Lite Bot:\n",
            "• Gửi text bất kỳ hoặc /add <task> -> tự động thêm vào app\n",
            "• /today -> xem danh sách task hôm nay (kể cả khi Desktop sleep)\n",
            "• /inbox -> xem các task đang chờ kéo vào app\n",
            "• /remind <phút> <nội dung> -> hẹn nhắc gửi về Android\n",
            "• /status -> xem trạng thái Desktop, Timer & RAM\n",
            "• /wake -> đánh thức cửa sổ Desktop"
        )
        .to_string(),
        TelegramCommand::Add(title) => {
            let item = inbox.add(title, "telegram");
            format!(
                "Đã thêm vào Inbox: \"{}\" (sẽ tự đẩy vào app khi mở/sync).",
                item.title
            )
        }
        TelegramCommand::Today => {
            let tasks = state.today_tasks();
            if tasks.is_empty() {
                "Chưa có task nào cho Today (hoặc app chưa gửi snapshot lần đầu).".to_string()
            } else {
                let lines: Vec<String> = tasks
                    .iter()
                    .take(30)
                    .map(|t| {
                        let mark = if t.is_done { "✅" } else { "⬜" };
                        let time = if t.estimate_min > 0 || t.spent_min > 0 {
                            format!(" ({}m/{}m)", t.spent_min, t.estimate_min)
                        } else {
                            String::new()
                        };
                        format!("{mark} {}{time}", t.title)
                    })
                    .collect();
                format!("Today ({}):\n{}", tasks.len(), lines.join("\n"))
            }
        }
        TelegramCommand::Inbox => {
            let items = inbox.list();
            if items.is_empty() {
                "Inbox hiện đang trống.".to_string()
            } else {
                let lines: Vec<String> = items
                    .iter()
                    .enumerate()
                    .map(|(i, it)| format!("{}. {}", i + 1, it.title))
                    .collect();
                format!("Inbox ({}):\n{}", items.len(), lines.join("\n"))
            }
        }
        TelegramCommand::Remind { minutes, message } => {
            let client_clone = client.clone();
            let msg_clone = message.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(minutes * 60)).await;
                let _ = client_clone
                    .send_message(&format!("⏰ Nhắc việc: {}", msg_clone))
                    .await;
            });
            format!("Đã hẹn nhắc sau {} phút: \"{}\"", minutes, message)
        }
        TelegramCommand::Status => {
            let awake = is_awake.load(Ordering::Relaxed);
            let hidden = is_hidden.load(Ordering::Relaxed);
            let summary = state.summary();
            let state_label = if !awake {
                "Sleeping in Tray (Low RAM)"
            } else if hidden {
                "Hidden in Tray (Timer kept alive)"
            } else {
                "Awake (Window open)"
            };
            let rss = current_rss_mb()
                .map(|mb| format!("{mb:.1} MB"))
                .unwrap_or_else(|| "N/A".to_string());
            let tracking_line = match summary.current_task_title {
                Some(t) if summary.is_tracking => format!("▶ Tracking: {t}\n"),
                _ if summary.is_focus_active => "🎯 Focus Mode: Active\n".to_string(),
                _ => String::new(),
            };
            format!(
                "Desktop: {}\n{}Rust RSS: {}\nToday tasks: {} | Armed reminders: {} | Pending Inbox: {}",
                state_label,
                tracking_line,
                rss,
                summary.today_count,
                summary.armed_reminders,
                inbox.len()
            )
        }
        TelegramCommand::Wake => {
            on_wake();
            "Đã gửi lệnh mở cửa sổ Desktop.".to_string()
        }
    };

    if let Err(err) = client.send_message(&reply).await {
        eprintln!("[telegram] failed to send reply: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_commands_and_plain_text() {
        assert_eq!(parse_command("/start"), TelegramCommand::Help);
        assert_eq!(parse_command("/help@MyBot"), TelegramCommand::Help);
        assert_eq!(
            parse_command("Mua cà phê"),
            TelegramCommand::Add("Mua cà phê".to_string())
        );
        assert_eq!(
            parse_command("/add@MyBot Fix bug sync"),
            TelegramCommand::Add("Fix bug sync".to_string())
        );
        assert_eq!(parse_command("/today"), TelegramCommand::Today);
        assert_eq!(parse_command("/today@MyBot"), TelegramCommand::Today);
        assert_eq!(parse_command("/inbox"), TelegramCommand::Inbox);
        assert_eq!(parse_command("/status"), TelegramCommand::Status);
        assert_eq!(parse_command("/wake"), TelegramCommand::Wake);
        assert_eq!(
            parse_command("/remind 15 Uống nước"),
            TelegramCommand::Remind {
                minutes: 15,
                message: "Uống nước".to_string()
            }
        );
        assert_eq!(parse_command("/remind 9999 too long"), TelegramCommand::Help);
        assert_eq!(parse_command("/remind 5 "), TelegramCommand::Help);
    }
}
