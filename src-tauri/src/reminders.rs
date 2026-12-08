use crate::runtime_state::RuntimeState;
use crate::telegram::TelegramClient;
use chrono::Utc;
use std::time::Duration;

pub async fn run_reminder_loop(state: RuntimeState, telegram: Option<TelegramClient>) {
    loop {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let now_ms = Utc::now().timestamp_millis();
        let due = state.due_reminders(now_ms);
        if due.is_empty() {
            continue;
        }
        if let Some(tg) = &telegram {
            for item in due {
                let text = format!("⏰ Nhắc việc: {}", item.title);
                if let Err(err) = tg.send_message(&text).await {
                    eprintln!("[reminders] telegram send failed: {err}");
                }
            }
        }
    }
}
