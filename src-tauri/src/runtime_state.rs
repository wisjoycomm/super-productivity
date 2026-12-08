use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

const MAX_STALE_REMINDER_AGE_MS: i64 = 15 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TodayTaskSummary {
    pub id: String,
    pub title: String,
    pub is_done: bool,
    #[serde(default)]
    pub estimate_min: u32,
    #[serde(default)]
    pub spent_min: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledReminder {
    pub id: String,
    pub title: String,
    pub remind_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UiCommand {
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotPayload {
    #[serde(default)]
    pub is_tracking: bool,
    #[serde(default)]
    pub current_task_title: Option<String>,
    #[serde(default)]
    pub current_task_time_spent_ms: u64,
    #[serde(default)]
    pub is_focus_active: bool,
    #[serde(default)]
    pub today_tasks: Vec<TodayTaskSummary>,
    #[serde(default)]
    pub reminders: Vec<ScheduledReminder>,
}

#[derive(Debug, Default)]
struct InnerState {
    is_tracking: bool,
    current_task_title: Option<String>,
    current_task_time_spent_ms: u64,
    is_focus_active: bool,
    today_tasks: Vec<TodayTaskSummary>,
    reminders: Vec<ScheduledReminder>,
    fired_reminders: HashSet<String>,
    last_snapshot_at: Option<i64>,
    pending_commands: Vec<UiCommand>,
}

#[derive(Debug, Clone, Default)]
pub struct RuntimeState {
    inner: Arc<Mutex<InnerState>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSummary {
    pub is_tracking: bool,
    pub current_task_title: Option<String>,
    pub current_task_time_spent_ms: u64,
    pub is_focus_active: bool,
    pub today_count: usize,
    pub armed_reminders: usize,
    pub connected: bool,
    pub snapshot_at_ms: Option<i64>,
}

impl RuntimeState {
    pub fn apply_snapshot(&self, snap: SnapshotPayload, now_ms: i64) -> bool {
        let mut guard = self.inner.lock().unwrap();
        let was_tracking = guard.is_tracking;
        let active_keys: HashSet<String> = snap
            .reminders
            .iter()
            .map(|r| format!("{}:{}", r.id, r.remind_at_ms))
            .collect();
        guard.fired_reminders.retain(|k| active_keys.contains(k));
        guard.is_tracking = snap.is_tracking;
        guard.current_task_title = snap.current_task_title;
        guard.current_task_time_spent_ms = snap.current_task_time_spent_ms;
        guard.is_focus_active = snap.is_focus_active;
        guard.today_tasks = snap.today_tasks;
        guard.reminders = snap.reminders;
        guard.last_snapshot_at = Some(now_ms);
        !was_tracking && snap.is_tracking
    }

    pub fn push_command(&self, action: String) {
        let mut guard = self.inner.lock().unwrap();
        if guard.pending_commands.len() < 32 {
            guard.pending_commands.push(UiCommand { action });
        }
    }

    pub fn drain_commands(&self) -> Vec<UiCommand> {
        let mut guard = self.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_commands)
    }

    pub fn should_keep_alive_on_close(&self) -> bool {
        let guard = self.inner.lock().unwrap();
        guard.is_tracking || guard.is_focus_active
    }

    pub fn tray_tooltip(&self, awake: bool, hidden: bool) -> String {
        let guard = self.inner.lock().unwrap();
        if guard.is_tracking {
            if let Some(title) = guard.current_task_title.as_deref() {
                let short: String = title.chars().take(48).collect();
                return if hidden {
                    format!("▶ Tracking: {short} (Hidden)")
                } else {
                    format!("▶ Tracking: {short}")
                };
            }
        }
        if guard.is_focus_active {
            return if hidden {
                "🎯 Focus Mode Active (Hidden)".to_string()
            } else {
                "🎯 Focus Mode Active".to_string()
            };
        }
        if !awake {
            "Super Productivity Lite (Sleeping — Low RAM)".to_string()
        } else if hidden {
            "Super Productivity Lite (Hidden in Tray)".to_string()
        } else {
            "Super Productivity Lite".to_string()
        }
    }

    pub fn due_reminders(&self, now_ms: i64) -> Vec<ScheduledReminder> {
        let mut guard = self.inner.lock().unwrap();
        let mut due = Vec::new();
        let snapshot_reminders = guard.reminders.clone();
        for r in snapshot_reminders {
            let key = format!("{}:{}", r.id, r.remind_at_ms);
            if r.remind_at_ms <= now_ms && !guard.fired_reminders.contains(&key) {
                guard.fired_reminders.insert(key);
                if now_ms - r.remind_at_ms <= MAX_STALE_REMINDER_AGE_MS {
                    due.push(r);
                }
            }
        }
        due
    }

    pub fn today_tasks(&self) -> Vec<TodayTaskSummary> {
        self.inner.lock().unwrap().today_tasks.clone()
    }

    pub fn summary(&self) -> RuntimeSummary {
        let guard = self.inner.lock().unwrap();
        let armed_reminders = guard
            .reminders
            .iter()
            .filter(|r| !guard.fired_reminders.contains(&format!("{}:{}", r.id, r.remind_at_ms)))
            .count();
        RuntimeSummary {
            is_tracking: guard.is_tracking,
            current_task_title: guard.current_task_title.clone(),
            current_task_time_spent_ms: guard.current_task_time_spent_ms,
            is_focus_active: guard.is_focus_active,
            today_count: guard.today_tasks.len(),
            armed_reminders,
            connected: guard.last_snapshot_at.is_some(),
            snapshot_at_ms: guard.last_snapshot_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_alive_when_tracking_or_focus_active() {
        let state = RuntimeState::default();
        assert!(!state.should_keep_alive_on_close());

        let started = state.apply_snapshot(
            SnapshotPayload {
                is_tracking: true,
                current_task_title: Some("Write Rust bridge".to_string()),
                current_task_time_spent_ms: 42_000,
                ..Default::default()
            },
            1000,
        );
        assert!(started);
        assert!(state.should_keep_alive_on_close());
        assert_eq!(
            state.tray_tooltip(true, true),
            "▶ Tracking: Write Rust bridge (Hidden)"
        );

        state.apply_snapshot(
            SnapshotPayload {
                is_tracking: false,
                is_focus_active: true,
                ..Default::default()
            },
            2000,
        );
        assert!(state.should_keep_alive_on_close());
        assert_eq!(state.tray_tooltip(true, false), "🎯 Focus Mode Active");

        state.apply_snapshot(SnapshotPayload::default(), 3000);
        assert!(!state.should_keep_alive_on_close());
        assert_eq!(
            state.tray_tooltip(false, false),
            "Super Productivity Lite (Sleeping — Low RAM)"
        );
    }

    #[test]
    fn fires_due_reminders_once_and_rearms_when_rescheduled() {
        let state = RuntimeState::default();
        let now = 1_700_000_000_000i64;
        state.apply_snapshot(
            SnapshotPayload {
                reminders: vec![
                    ScheduledReminder {
                        id: "t1".to_string(),
                        title: "Standup".to_string(),
                        remind_at_ms: now - 5_000,
                    },
                    ScheduledReminder {
                        id: "t_old".to_string(),
                        title: "Very stale".to_string(),
                        remind_at_ms: now - (30 * 60 * 1000),
                    },
                    ScheduledReminder {
                        id: "t_future".to_string(),
                        title: "Later".to_string(),
                        remind_at_ms: now + 60_000,
                    },
                ],
                ..Default::default()
            },
            now,
        );

        let due1 = state.due_reminders(now);
        assert_eq!(due1.len(), 1);
        assert_eq!(due1[0].id, "t1");
        assert!(state.due_reminders(now + 1000).is_empty());

        state.apply_snapshot(
            SnapshotPayload {
                reminders: vec![ScheduledReminder {
                    id: "t1".to_string(),
                    title: "Standup".to_string(),
                    remind_at_ms: now + 10_000,
                }],
                ..Default::default()
            },
            now + 2000,
        );
        let due2 = state.due_reminders(now + 11_000);
        assert_eq!(due2.len(), 1);
        assert_eq!(due2[0].id, "t1");
    }

    #[test]
    fn queues_and_drains_ui_commands() {
        let state = RuntimeState::default();
        state.push_command("togglePlay".to_string());
        state.push_command("markCurrentDone".to_string());
        let cmds = state.drain_commands();
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[0].action, "togglePlay");
        assert!(state.drain_commands().is_empty());
    }
}
