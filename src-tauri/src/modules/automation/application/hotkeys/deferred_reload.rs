use super::{focus, reload};
use crate::modules::settings::api::config::{AppSettings, ConfigService};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const PENDING_RELOAD_CHANGED_EVENT: &str = "hotkeys:pending-reload-changed";

const MONITOR_POLL_INTERVAL: Duration = Duration::from_millis(350);
const FOCUS_SETTLE_DELAY: Duration = Duration::from_millis(250);
const PENDING_RELOAD_MAX_AGE: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DeferredReloadOutcome {
    Queued,
    Triggered,
    Cleared,
    ElevationBlockedManualRequired,
    Failed,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DeferredReloadEventDto {
    pub game_id: String,
    pub pending: bool,
    pub outcome: DeferredReloadOutcome,
    pub message: Option<String>,
}

/// Shared runtime queue tracking pending automatic F10 reloads per game.
///
/// The background monitor loop runs ONLY while at least one game is queued,
/// incurring zero CPU overhead when idle.
#[derive(Default)]
struct PendingReloadInner {
    pending_by_game: HashMap<String, Instant>,
    monitor_active: bool,
}

#[derive(Default)]
pub struct PendingReloadState {
    inner: Mutex<PendingReloadInner>,
}

impl PendingReloadState {
    fn retain_fresh(pending: &mut HashMap<String, Instant>) {
        let now = Instant::now();
        pending.retain(|_, ts| now.duration_since(*ts) <= PENDING_RELOAD_MAX_AGE);
    }

    pub fn is_pending(&self, game_id: &str) -> bool {
        let mut guard = crate::shared::sync::lock(&self.inner);
        Self::retain_fresh(&mut guard.pending_by_game);
        guard.pending_by_game.contains_key(game_id)
    }

    pub fn queue_game(&self, game_id: &str) -> bool {
        let mut guard = crate::shared::sync::lock(&self.inner);
        guard
            .pending_by_game
            .insert(game_id.to_string(), Instant::now());
        !guard.pending_by_game.is_empty()
    }

    pub fn clear_game(&self, game_id: &str) -> bool {
        let mut guard = crate::shared::sync::lock(&self.inner);
        guard.pending_by_game.remove(game_id).is_some()
    }

    pub fn snapshot_game_ids(&self) -> Vec<String> {
        let mut guard = crate::shared::sync::lock(&self.inner);
        Self::retain_fresh(&mut guard.pending_by_game);
        guard.pending_by_game.keys().cloned().collect()
    }

    fn try_start_monitor(&self) -> bool {
        let mut guard = crate::shared::sync::lock(&self.inner);
        if guard.monitor_active || guard.pending_by_game.is_empty() {
            return false;
        }
        guard.monitor_active = true;
        true
    }

    fn take_pending_or_stop_monitor(&self) -> Option<Vec<String>> {
        let mut guard = crate::shared::sync::lock(&self.inner);
        Self::retain_fresh(&mut guard.pending_by_game);
        if guard.pending_by_game.is_empty() {
            guard.monitor_active = false;
            return None;
        }
        Some(guard.pending_by_game.keys().cloned().collect())
    }

    fn stop_monitor_if_empty(&self) -> bool {
        let mut guard = crate::shared::sync::lock(&self.inner);
        Self::retain_fresh(&mut guard.pending_by_game);
        if guard.pending_by_game.is_empty() {
            guard.monitor_active = false;
            return true;
        }
        false
    }

    fn mark_monitor_stopped(&self) {
        let mut guard = crate::shared::sync::lock(&self.inner);
        guard.monitor_active = false;
    }
}

fn is_transient_reload_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("reload cooldown active") || lower.contains("keyboard keys are still held")
}

fn is_elevation_blocked_error(msg: &str) -> bool {
    msg.contains("ERROR_ACCESS_DENIED")
        || msg.to_ascii_lowercase().contains("elevat")
        || msg.contains("Access is denied")
}

/// Determine whether a passive deferred reload should be queued right now.
pub fn should_queue_deferred_reload(
    settings: &AppSettings,
    game_id: &str,
    game_running: bool,
    game_focused: bool,
) -> bool {
    if !settings.hotkeys.auto_reload_on_game_focus {
        return false;
    }
    if settings.active_game_id.as_deref() != Some(game_id) {
        return false;
    }
    game_running && !game_focused
}

/// Queue a deferred reload if opt-in auto-reload is enabled and the active game
/// is currently running in the background. Safe to call after any workspace/INI mutation.
pub fn mark_pending_reload_if_enabled(app: &AppHandle, game_id: &str) {
    let Some(config) = app.try_state::<ConfigService>() else {
        return;
    };
    let settings = config.get_settings();
    if !settings.hotkeys.auto_reload_on_game_focus
        || settings.active_game_id.as_deref() != Some(game_id)
    {
        return;
    }
    let Some(state) = app.try_state::<Arc<PendingReloadState>>() else {
        return;
    };

    let active_game_exe = settings.active_game().and_then(|g| {
        crate::modules::games::api::executable_profiles::resolve_process_executable(
            g.game_type,
            g.game_exe.as_deref(),
        )
    });
    let game_running =
        crate::modules::system::api::game_detector::is_game_running(active_game_exe.as_deref());
    let game_focused = focus::is_game_focused(&settings, game_id);

    if !should_queue_deferred_reload(&settings, game_id, game_running, game_focused) {
        return;
    }

    state.queue_game(game_id);
    emit_pending_event(app, game_id, true, DeferredReloadOutcome::Queued, None);
    ensure_focus_monitor_running(app.clone(), Arc::clone(state.inner()));
}

/// Clear any queued deferred reload for `game_id` (e.g., manual reload or dismiss).
pub fn clear_pending_reload(app: &AppHandle, game_id: &str) {
    let Some(state) = app.try_state::<Arc<PendingReloadState>>() else {
        return;
    };
    if state.clear_game(game_id) {
        emit_pending_event(app, game_id, false, DeferredReloadOutcome::Cleared, None);
    }
}

fn emit_pending_event(
    app: &AppHandle,
    game_id: &str,
    pending: bool,
    outcome: DeferredReloadOutcome,
    message: Option<String>,
) {
    if let Err(err) = app.emit(
        PENDING_RELOAD_CHANGED_EVENT,
        DeferredReloadEventDto {
            game_id: game_id.to_string(),
            pending,
            outcome,
            message,
        },
    ) {
        log::debug!("Could not emit {PENDING_RELOAD_CHANGED_EVENT}: {err}");
    }
}

fn ensure_focus_monitor_running(app: AppHandle, state: Arc<PendingReloadState>) {
    if !state.try_start_monitor() {
        return;
    }

    tauri::async_runtime::spawn(async move {
        struct MonitorGuard {
            state: Arc<PendingReloadState>,
            active: bool,
        }
        impl MonitorGuard {
            fn disarm(&mut self) {
                self.active = false;
            }
        }
        impl Drop for MonitorGuard {
            fn drop(&mut self) {
                if self.active {
                    self.state.mark_monitor_stopped();
                }
            }
        }
        let mut guard = MonitorGuard {
            state: Arc::clone(&state),
            active: true,
        };

        loop {
            tokio::time::sleep(MONITOR_POLL_INTERVAL).await;
            let Some(pending_ids) = state.take_pending_or_stop_monitor() else {
                guard.disarm();
                break;
            };

            let Some(config) = app.try_state::<ConfigService>() else {
                break;
            };
            let settings = config.get_settings();
            if !settings.hotkeys.auto_reload_on_game_focus {
                for id in pending_ids {
                    state.clear_game(&id);
                    emit_pending_event(&app, &id, false, DeferredReloadOutcome::Cleared, None);
                }
                if state.stop_monitor_if_empty() {
                    guard.disarm();
                    break;
                }
                continue;
            }

            let Some(active_id) = settings.active_game_id.clone() else {
                for id in pending_ids {
                    state.clear_game(&id);
                }
                if state.stop_monitor_if_empty() {
                    guard.disarm();
                    break;
                }
                continue;
            };

            if !pending_ids.contains(&active_id) {
                // Prune games no longer active.
                for id in pending_ids {
                    state.clear_game(&id);
                    emit_pending_event(&app, &id, false, DeferredReloadOutcome::Cleared, None);
                }
                if state.stop_monitor_if_empty() {
                    guard.disarm();
                    break;
                }
                continue;
            }

            if !focus::is_game_focused(&settings, &active_id) {
                continue;
            }

            // Wait short settle period so DirectX/3DMigoto finishes receiving foreground focus.
            tokio::time::sleep(FOCUS_SETTLE_DELAY).await;
            let latest_settings = config.get_settings();
            if !latest_settings.hotkeys.auto_reload_on_game_focus
                || latest_settings.active_game_id.as_deref() != Some(active_id.as_str())
                || !focus::is_game_focused(&latest_settings, &active_id)
            {
                continue;
            }

            if !state.is_pending(&active_id) {
                continue;
            }

            match reload::trigger_reload_config(&latest_settings) {
                Ok(key) => {
                    state.clear_game(&active_id);
                    log::info!(
                        "Deferred auto-reload dispatched ({key}) on game focus for '{active_id}'"
                    );
                    emit_pending_event(
                        &app,
                        &active_id,
                        false,
                        DeferredReloadOutcome::Triggered,
                        Some(key),
                    );
                }
                Err(error) => {
                    let msg = error.to_string();
                    if is_transient_reload_error(&msg) {
                        log::debug!(
                            "Deferred auto-reload on focus for '{active_id}' hit transient condition, will retry: {msg}"
                        );
                        continue;
                    }
                    state.clear_game(&active_id);
                    let outcome = if is_elevation_blocked_error(&msg) {
                        DeferredReloadOutcome::ElevationBlockedManualRequired
                    } else {
                        DeferredReloadOutcome::Failed
                    };
                    log::warn!(
                        "Deferred auto-reload on focus for '{active_id}' did not succeed: {msg}"
                    );
                    emit_pending_event(&app, &active_id, false, outcome, Some(msg));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{should_queue_deferred_reload, PendingReloadState};
    use crate::modules::settings::api::config::AppSettings;

    #[test]
    fn default_opt_off_never_queues_reload() {
        let settings = AppSettings {
            active_game_id: Some("gimi".to_string()),
            ..Default::default()
        };
        assert!(!should_queue_deferred_reload(
            &settings, "gimi", true, false
        ));
    }

    #[test]
    fn queues_only_when_opt_in_running_and_unfocused() {
        let mut settings = AppSettings {
            active_game_id: Some("gimi".to_string()),
            ..Default::default()
        };
        settings.hotkeys.auto_reload_on_game_focus = true;

        assert!(should_queue_deferred_reload(&settings, "gimi", true, false));
        assert!(!should_queue_deferred_reload(&settings, "gimi", true, true));
        assert!(!should_queue_deferred_reload(
            &settings, "gimi", false, false
        ));
        assert!(!should_queue_deferred_reload(
            &settings, "srmi", true, false
        ));
    }

    #[test]
    fn state_queue_and_clear_transitions_cleanly() {
        let state = PendingReloadState::default();
        assert!(!state.is_pending("gimi"));
        assert!(state.queue_game("gimi"));
        assert!(state.is_pending("gimi"));
        assert!(state.clear_game("gimi"));
        assert!(!state.is_pending("gimi"));
        assert!(!state.clear_game("gimi"));
    }

    #[test]
    fn queue_and_monitor_lifecycle_is_synchronized() {
        let state = PendingReloadState::default();
        assert!(!state.try_start_monitor());
        assert!(state.queue_game("gimi"));
        assert!(state.try_start_monitor());
        assert!(!state.try_start_monitor());
        assert_eq!(
            state.take_pending_or_stop_monitor(),
            Some(vec!["gimi".to_string()])
        );
        assert!(state.clear_game("gimi"));
        assert_eq!(state.take_pending_or_stop_monitor(), None);
        assert!(state.queue_game("srmi"));
        assert!(state.try_start_monitor());
    }
}
