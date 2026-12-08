use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InboxItem {
    pub id: String,
    pub title: String,
    pub source: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct InboxStore {
    path: PathBuf,
    items: Arc<Mutex<Vec<InboxItem>>>,
    seq: Arc<AtomicU64>,
}

impl InboxStore {
    pub fn load(path: PathBuf) -> Self {
        let items = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<InboxItem>>(&raw).ok())
            .unwrap_or_default();
        Self {
            path,
            items: Arc::new(Mutex::new(items)),
            seq: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn add(&self, title: String, source: &str) -> InboxItem {
        let now = Utc::now();
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let item = InboxItem {
            id: format!("inb-{}-{}", now.timestamp_millis(), n),
            title: title.trim().to_string(),
            source: source.to_string(),
            created_at: now.to_rfc3339(),
        };
        let mut guard = self.items.lock().unwrap();
        guard.push(item.clone());
        self.persist_locked(&guard);
        item
    }

    pub fn list(&self) -> Vec<InboxItem> {
        self.items.lock().unwrap().clone()
    }

    pub fn len(&self) -> usize {
        self.items.lock().unwrap().len()
    }

    pub fn ack(&self, ids: &[String]) -> usize {
        if ids.is_empty() {
            return 0;
        }
        let id_set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut guard = self.items.lock().unwrap();
        let before = guard.len();
        guard.retain(|item| !id_set.contains(item.id.as_str()));
        let removed = before - guard.len();
        if removed > 0 {
            self.persist_locked(&guard);
        }
        removed
    }

    fn persist_locked(&self, items: &[InboxItem]) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(items) {
            let tmp = self.path.with_extension("json.tmp");
            if fs::write(&tmp, &json).is_ok() {
                if fs::rename(&tmp, &self.path).is_err() {
                    let _ = fs::write(&self.path, &json);
                    let _ = fs::remove_file(&tmp);
                }
            } else {
                let _ = fs::write(&self.path, &json);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_list_ack_and_reload_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "sp-lite-inbox-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let path = dir.join("inbox.json");
        let store = InboxStore::load(path.clone());
        let a = store.add("Buy milk".to_string(), "telegram");
        let b = store.add("Review PR".to_string(), "telegram");
        assert_eq!(store.len(), 2);

        let reloaded = InboxStore::load(path);
        assert_eq!(reloaded.list().len(), 2);
        assert_eq!(reloaded.ack(&[a.id.clone()]), 1);
        assert_eq!(reloaded.list(), vec![b]);

        let _ = fs::remove_dir_all(&dir);
    }
}
