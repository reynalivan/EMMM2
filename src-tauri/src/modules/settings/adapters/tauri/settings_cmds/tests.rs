use super::ai_cmds::{resolve_ai_models_url, validate_ai_api_key};
use super::config_cmds::{
    completed_settings_save, hotkey_runtime_inputs_changed, record_watcher_start_result,
};
use crate::modules::games::api::domain::models::{GameType, LaunchMode};
use crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile;
use crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind;
use crate::modules::settings::application::config::{
    ensure_existing_mod_paths_unchanged, AppSettings, GameConfig,
};

#[test]
fn preset_status_overlay_change_requires_runtime_sync() {
    let previous = AppSettings::default();
    let mut saved = previous.clone();
    saved.hotkeys.preset_status_overlay_enabled = true;

    assert!(hotkey_runtime_inputs_changed(&previous, &saved));
    assert!(!hotkey_runtime_inputs_changed(&previous, &previous));

    let mut layout_changed = previous.clone();
    layout_changed.keyviewer.compact_text = !previous.keyviewer.compact_text;
    assert!(hotkey_runtime_inputs_changed(&previous, &layout_changed));
}

#[test]
fn persisted_settings_remain_success_when_follow_up_reconcile_fails() {
    let mut settings = AppSettings::default();
    settings.safety.keywords = vec!["unsafe".to_string()];
    let settlement = settle_committed_reconcile(Err(crate::shared::errors::AppError::Io(
        "disk unavailable".to_string(),
    )));

    let result = completed_settings_save(settings, settlement.sync_warning);

    assert_eq!(result.settings.safety.keywords, ["unsafe"]);
    assert_eq!(
        result.sync_warning.expect("typed warning").kind,
        CommittedMutationSyncWarningKind::ReconcileFailed
    );
}

#[test]
fn watcher_start_failure_is_reported_without_blocking_runtime_queueing() {
    let mut warning = None;
    record_watcher_start_result(
        Err(crate::shared::errors::AppError::Io(
            "injected watcher startup failure".to_string(),
        )),
        &mut warning,
    );
    assert_eq!(
        warning.expect("watcher failure should be visible").kind,
        CommittedMutationSyncWarningKind::WatcherUnavailable
    );
}

#[test]
fn generic_settings_save_rejects_existing_game_mods_root_changes() {
    let game = GameConfig {
        id: "game-a".to_string(),
        name: "Game A".to_string(),
        game_type: GameType::Gimi,
        instance_path: "C:/Games/Importer".into(),
        mod_path: "C:/Games/Importer/Mods".into(),
        ready_to_move_path: None,
        launch_mode: LaunchMode::Standalone,
        game_exe: None,
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    };
    let mut previous = AppSettings::default();
    previous.games.push(game.clone());
    let mut requested = previous.clone();
    requested.games[0].mod_path = "D:/Other/Mods".into();

    assert!(ensure_existing_mod_paths_unchanged(&previous, &requested).is_err());
    requested.games[0].mod_path = "C:\\Games\\Importer\\Mods".into();
    assert!(ensure_existing_mod_paths_unchanged(&previous, &requested).is_ok());
}

#[test]
fn ai_key_and_endpoint_validation_enforces_security_boundaries() {
    assert!(validate_ai_api_key("   ").is_err());
    assert!(validate_ai_api_key("sk-\0bad").is_err());
    assert!(validate_ai_api_key(&"a".repeat(8_193)).is_err());
    assert_eq!(validate_ai_api_key(" sk-valid ").unwrap(), "sk-valid");

    assert!(resolve_ai_models_url(Some("ftp://example.com")).is_err());
    assert!(resolve_ai_models_url(Some("https://user:pass@example.com/v1")).is_err());
    assert!(resolve_ai_models_url(Some("http://example.com/v1")).is_err());
    assert!(resolve_ai_models_url(Some("http://localhost:11434/v1")).is_ok());
    assert!(resolve_ai_models_url(Some("http://127.0.0.1:11434/v1")).is_ok());
    assert!(resolve_ai_models_url(Some("http://[::1]:11434/v1")).is_ok());
    assert_eq!(
        resolve_ai_models_url(Some("https://api.example.com/v1/chat/completions"))
            .unwrap()
            .path(),
        "/v1/models"
    );
    assert_eq!(
        resolve_ai_models_url(Some("https://api.example.com/v1/responses"))
            .unwrap()
            .path(),
        "/v1/models"
    );
}
