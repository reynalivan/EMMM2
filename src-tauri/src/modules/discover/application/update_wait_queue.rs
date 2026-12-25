//! In-memory wait queue that defers auto-updates for active mods while their
//! game process is running, then releases them once the game exits.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PendingGameUpdateDto {
    pub queue_id: String,
    pub game_id: String,
    pub mod_id: String,
    pub mod_name: String,
    #[specta(type = f64)]
    pub file_id: u64,
    pub download_url: String,
    pub archive_path: Option<String>,
    pub queued_at: String,
}

#[derive(Clone, Default)]
pub struct UpdateWaitQueue {
    inner: Arc<Mutex<BTreeMap<String, PendingGameUpdateDto>>>,
}

/// Pure predicate deciding whether an automated update should wait for the game to close.
pub fn should_hold_update(mod_is_active: bool, game_is_running: bool) -> bool {
    mod_is_active && game_is_running
}

impl UpdateWaitQueue {
    pub fn enqueue(
        &self,
        game_id: String,
        mod_id: String,
        mod_name: String,
        file_id: u64,
        download_url: String,
        archive_path: Option<String>,
    ) -> PendingGameUpdateDto {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard
            .values()
            .find(|item| {
                item.game_id == game_id && item.mod_id == mod_id && item.file_id == file_id
            })
            .cloned()
        {
            return existing;
        }
        let item = PendingGameUpdateDto {
            queue_id: Uuid::new_v4().to_string(),
            game_id,
            mod_id,
            mod_name,
            file_id,
            download_url,
            archive_path,
            queued_at: Utc::now().to_rfc3339(),
        };
        guard.insert(item.queue_id.clone(), item.clone());
        item
    }

    pub fn list(&self, game_id: Option<&str>) -> Vec<PendingGameUpdateDto> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|item| game_id.is_none_or(|gid| item.game_id == gid))
            .cloned()
            .collect()
    }

    pub fn remove(&self, queue_id: &str) -> Option<PendingGameUpdateDto> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let removed = guard.remove(queue_id)?;
        if let Some(ref raw_path) = removed.archive_path {
            let p = std::path::Path::new(raw_path);
            if p.is_file() {
                let _ = std::fs::remove_file(p);
            }
        }
        Some(removed)
    }

    /// Pop all queued updates whose game is no longer running.
    pub fn take_ready(&self, running_game_ids: &HashSet<String>) -> Vec<PendingGameUpdateDto> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let ready_keys: Vec<String> = guard
            .iter()
            .filter(|(_, item)| !running_game_ids.contains(&item.game_id))
            .map(|(k, _)| k.clone())
            .collect();
        ready_keys
            .into_iter()
            .filter_map(|key| guard.remove(&key))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_dedups_and_releases_only_when_game_exits() {
        assert!(should_hold_update(true, true));
        assert!(!should_hold_update(false, true));
        assert!(!should_hold_update(true, false));

        let queue = UpdateWaitQueue::default();
        let a = queue.enqueue(
            "g1".into(),
            "m1".into(),
            "Hero".into(),
            42,
            "https://gamebanana.com/dl/42".into(),
            None,
        );
        let dup = queue.enqueue(
            "g1".into(),
            "m1".into(),
            "Hero".into(),
            42,
            "https://gamebanana.com/dl/42".into(),
            None,
        );
        assert_eq!(a.queue_id, dup.queue_id);
        let _b = queue.enqueue(
            "g2".into(),
            "m2".into(),
            "Other".into(),
            99,
            "https://gamebanana.com/dl/99".into(),
            None,
        );

        let running = HashSet::from(["g1".to_string()]);
        let ready = queue.take_ready(&running);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].game_id, "g2");
        assert_eq!(queue.list(None).len(), 1);
        assert!(queue.remove(&a.queue_id).is_some());
        assert!(queue.list(None).is_empty());
    }
}
