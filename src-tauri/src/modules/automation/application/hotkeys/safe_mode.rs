use tauri::Manager;

use super::manager::HotkeyGameContext;
use super::notice::{HotkeyActionOutcome, HotkeyNoticeKind};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;

fn require<'a, T: Send + Sync + 'static>(
    app: &'a tauri::AppHandle,
    what: &str,
) -> Result<tauri::State<'a, T>, AppError> {
    app.try_state::<T>()
        .ok_or_else(|| AppError::Internal(format!("{what} not available")))
}

pub(super) async fn execute_toggle_safe_mode(
    app: &tauri::AppHandle,
    context: &HotkeyGameContext,
) -> Result<HotkeyActionOutcome, AppError> {
    execute_toggle_safe_mode_with_policy(app, context, true).await
}

pub async fn toggle_safe_mode_from_ui(
    app: &tauri::AppHandle,
    game_id: &str,
) -> Result<bool, AppError> {
    let config = require::<ConfigService>(app, "ConfigService")?;
    let hotkey_manager = require::<super::manager::HotkeyManager>(app, "HotkeyManager")?;
    let _ui_guard = hotkey_manager.try_acquire_ui_guard().ok_or_else(|| {
        AppError::Validation("A Safe Mode or preset switch is already in progress".to_string())
    })?;
    let settings = config.get_settings();
    let context = HotkeyGameContext::capture_for_game(&settings, game_id)?;
    let outcome = execute_toggle_safe_mode_with_policy(app, &context, false).await?;
    Ok(outcome.safe_mode)
}

async fn execute_toggle_safe_mode_with_policy(
    app: &tauri::AppHandle,
    context: &HotkeyGameContext,
    require_hotkeys_enabled: bool,
) -> Result<HotkeyActionOutcome, AppError> {
    let outcome = crate::modules::collections::api::execute_safe_mode_toggle_for_app(
        app,
        context.game_id().to_string(),
        context.mods_path().to_path_buf(),
        context.root_identity().to_string(),
        |settings| context.validate_with_hotkey_requirement(settings, require_hotkeys_enabled),
    )
    .await?;

    Ok(HotkeyActionOutcome {
        kind: HotkeyNoticeKind::SafeModeChanged,
        previous_collection: outcome.collection_name.clone(),
        collection: outcome.collection_name,
        safe_mode: outcome.safe_mode,
        message: None,
        runtime_generation: Some(outcome.runtime_generation),
        log_summary: format!(
            "Safe Mode {} (enabled: {}, disabled: {}; overlay queued as generation {})",
            if outcome.safe_mode { "on" } else { "off" },
            outcome.mods_enabled,
            outcome.mods_disabled,
            outcome.runtime_generation
        ),
    })
}
