use crate::modules::automation::application::hotkeys::focus;
use crate::modules::automation::application::keyviewer::generator;
use crate::modules::settings::api::config::AppSettings;
use crate::shared::errors::AppError;

use super::trigger_binding_while_focused;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ReloadConfirmationOutcome {
    ConfirmedByUserIni {
        binding: String,
    },
    SentUnconfirmed {
        binding: String,
    },
    ElevationBlockedManualRequired {
        binding: Option<String>,
        message: String,
    },
    GameNotRunning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UserIniStamp {
    modified: Option<std::time::SystemTime>,
    len: u64,
}

fn read_user_ini_stamp(path: &std::path::Path) -> Option<UserIniStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(UserIniStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn user_ini_changed(before: Option<UserIniStamp>, after: Option<UserIniStamp>) -> bool {
    match (before, after) {
        (Some(prev), Some(curr)) => prev.modified != curr.modified || prev.len != curr.len,
        (None, Some(_)) => true,
        _ => false,
    }
}

fn wait_for_user_ini_change(
    path: &std::path::Path,
    before: Option<UserIniStamp>,
    timeout: std::time::Duration,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(150));
        if user_ini_changed(before, read_user_ini_stamp(path)) {
            return true;
        }
    }
    user_ini_changed(before, read_user_ini_stamp(path))
}

/// Explicitly sends the active game's reload binding and checks `<instance>/d3dx_user.ini`
/// for up to 3 seconds to report whether 3DMigoto flushed updated preferences.
/// Honors opt-in `auto_focus_on_manual_reload` (default OFF) and never launches an elevated sidecar.
pub async fn trigger_reload_config_confirmed(settings: &AppSettings) -> ReloadConfirmationOutcome {
    let Some(active_game) = settings.active_game() else {
        return ReloadConfirmationOutcome::GameNotRunning;
    };
    let process_exe = crate::modules::games::api::executable_profiles::resolve_process_executable(
        active_game.game_type,
        active_game.game_exe.as_deref(),
    );
    if !crate::modules::system::api::game_detector::is_game_running(process_exe.as_deref()) {
        return ReloadConfirmationOutcome::GameNotRunning;
    }

    let binding = match generator::discover_reload_key_for_game(active_game) {
        Ok(cfg) => cfg.reload_config_key,
        Err(err) => {
            return ReloadConfirmationOutcome::ElevationBlockedManualRequired {
                binding: None,
                message: err.to_string(),
            };
        }
    };

    if let Err(err) = super::check_and_stamp_reload_cooldown(&active_game.id) {
        return ReloadConfirmationOutcome::ElevationBlockedManualRequired {
            binding: Some(binding),
            message: err.to_string(),
        };
    }

    let user_ini_path = generator::resolve_d3dx_ini_path(active_game)
        .and_then(|d3dx| d3dx.parent().map(|parent| parent.join("d3dx_user.ini")));
    let before_stamp = user_ini_path.as_deref().and_then(read_user_ini_stamp);

    let settings_clone = settings.clone();
    let binding_clone = binding.clone();
    let send_result = tokio::task::spawn_blocking(move || {
        let mut previous_hwnd = None;
        if !focus::is_active_game_focused(&settings_clone) {
            if !settings_clone.hotkeys.auto_focus_on_manual_reload {
                return Err(AppError::Validation(
                    "Game window is not focused. Press the reload key in-game or enable Auto-focus in Hotkey settings.".to_string(),
                ));
            }
            let game = settings_clone.active_game();
            let exe = game.and_then(|g| {
                crate::modules::games::api::executable_profiles::resolve_process_executable(
                    g.game_type,
                    g.game_exe.as_deref(),
                )
            });
            previous_hwnd =
                crate::modules::system::api::game_detector::focus_game_window(
                    exe.as_deref(),
                );
            if !focus::is_active_game_focused(&settings_clone) {
                return Err(AppError::Validation(
                    "Could not focus the running game window (it may be running elevated). Press the reload key manually in-game.".to_string(),
                ));
            }
        }
        let outcome = trigger_binding_while_focused(&settings_clone, &binding_clone);
        if let Some(hwnd) = previous_hwnd {
            if settings_clone.hotkeys.restore_focus_after_reload {
                std::thread::sleep(std::time::Duration::from_millis(80));
                crate::modules::system::api::game_detector::restore_foreground_window(hwnd);
            }
        }
        outcome
    })
    .await;

    match send_result {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            return ReloadConfirmationOutcome::ElevationBlockedManualRequired {
                binding: Some(binding),
                message: err.to_string(),
            };
        }
        Err(join_err) => {
            return ReloadConfirmationOutcome::ElevationBlockedManualRequired {
                binding: Some(binding),
                message: format!("Reload worker interrupted: {join_err}"),
            };
        }
    }

    let Some(user_ini_path) = user_ini_path else {
        return ReloadConfirmationOutcome::SentUnconfirmed { binding };
    };
    let confirmed = match tokio::task::spawn_blocking(move || {
        wait_for_user_ini_change(
            &user_ini_path,
            before_stamp,
            std::time::Duration::from_secs(3),
        )
    })
    .await
    {
        Ok(changed) => changed,
        Err(join_err) => {
            log::warn!("Reload confirmation watcher task failed: {join_err}");
            false
        }
    };

    if confirmed {
        ReloadConfirmationOutcome::ConfirmedByUserIni { binding }
    } else {
        ReloadConfirmationOutcome::SentUnconfirmed { binding }
    }
}

#[cfg(test)]
mod confirmed_reload_tests {
    use super::{user_ini_changed, UserIniStamp};
    use crate::modules::automation::application::hotkeys::HotkeyConfig;
    use std::time::{Duration, SystemTime};

    #[test]
    fn auto_focus_manual_reload_defaults_off_and_restore_defaults_on() {
        let cfg = HotkeyConfig::default();
        assert!(!cfg.auto_focus_on_manual_reload);
        assert!(cfg.restore_focus_after_reload);
    }

    #[test]
    fn user_ini_stamp_detects_creation_mtime_and_size_changes() {
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let t1 = SystemTime::UNIX_EPOCH + Duration::from_secs(101);
        let s0 = UserIniStamp {
            modified: Some(t0),
            len: 42,
        };
        assert!(!user_ini_changed(Some(s0), Some(s0)));
        assert!(user_ini_changed(
            Some(s0),
            Some(UserIniStamp {
                modified: Some(t1),
                len: 42,
            })
        ));
        assert!(user_ini_changed(
            Some(s0),
            Some(UserIniStamp {
                modified: Some(t0),
                len: 43,
            })
        ));
        assert!(user_ini_changed(None, Some(s0)));
        assert!(!user_ini_changed(Some(s0), None));
    }
}
