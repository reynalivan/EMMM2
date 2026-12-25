//! Ordered condvar-backed priority gate for parallel onboarding game preparation.
//!
//! Keeps one prepared game active at a time in queue order unless the UI promotes
//! a selected game ahead of its siblings.

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::DiskProjectionError;

#[derive(Default)]
pub(super) struct ScanPriority {
    pub(super) state: Mutex<ScanPriorityState>,
    wake: Condvar,
}

#[derive(Default)]
pub(super) struct ScanPriorityState {
    queue: Vec<String>,
    pending: HashSet<String>,
    preferred: Option<String>,
    pub(super) busy: bool,
    cancelled: bool,
}

pub(super) struct ScanPermit {
    priority: Arc<ScanPriority>,
}

impl Drop for ScanPermit {
    fn drop(&mut self) {
        let mut state = crate::shared::sync::lock(&self.priority.state);
        state.busy = false;
        self.priority.wake.notify_all();
    }
}

impl ScanPriority {
    pub(super) fn new(game_ids: impl IntoIterator<Item = String>) -> Arc<Self> {
        let queue = game_ids.into_iter().collect::<Vec<_>>();
        let pending = queue.iter().cloned().collect::<HashSet<_>>();
        let preferred = queue.first().cloned();
        Arc::new(Self {
            state: Mutex::new(ScanPriorityState {
                queue,
                pending,
                preferred,
                ..ScanPriorityState::default()
            }),
            wake: Condvar::new(),
        })
    }

    pub(super) fn prefer(&self, game_id: &str) {
        let mut state = crate::shared::sync::lock(&self.state);
        if state.pending.contains(game_id) {
            state.preferred = Some(game_id.to_string());
            self.wake.notify_all();
        }
    }

    pub(super) fn finish(&self, game_id: &str) {
        let mut state = crate::shared::sync::lock(&self.state);
        state.pending.remove(game_id);
        if state.preferred.as_deref() == Some(game_id) {
            state.preferred = state
                .queue
                .iter()
                .find(|candidate| state.pending.contains(*candidate))
                .cloned();
        }
        self.wake.notify_all();
    }

    pub(super) fn cancel(&self) {
        let mut state = crate::shared::sync::lock(&self.state);
        state.cancelled = true;
        self.wake.notify_all();
    }

    pub(super) fn acquire(
        self: &Arc<Self>,
        game_id: &str,
    ) -> Result<ScanPermit, DiskProjectionError> {
        let mut state = crate::shared::sync::lock(&self.state);
        loop {
            if state.cancelled {
                return Err(DiskProjectionError::Failed(
                    "Onboarding indexing was cancelled".to_string(),
                ));
            }
            if !state.busy
                && state
                    .preferred
                    .as_deref()
                    .is_none_or(|preferred| preferred == game_id)
            {
                state.busy = true;
                return Ok(ScanPermit {
                    priority: Arc::clone(self),
                });
            }
            state = self
                .wake
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}
