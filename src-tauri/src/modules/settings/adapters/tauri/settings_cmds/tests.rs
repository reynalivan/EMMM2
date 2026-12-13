use super::ai_cmds::{resolve_ai_models_url, validate_ai_api_key};
use super::config_cmds::{
    completed_settings_save, hotkey_runtime_inputs_changed, record_watcher_start_result,
    validate_mods_roots_unchanged,
};
use super::mod_viewer_cmds::{
    build_mod_viewer_command, ensure_mod_viewer_supports, prepare_mod_viewer_launch,
    should_pass_disabled_ini, validate_mod_viewer_folder,
};
use crate::modules::games::domain::models::{GameType, LaunchMode};
use crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile;
use crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarningKind;
use crate::modules::settings::application::config::{AppSettings, ConfigService, GameConfig};

async fn viewer_fixture() -> (tempfile::TempDir, ConfigService, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let folder = root.join("Viewer Mod");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("mod.ini"), "[Constants]\n$active = 1\n").unwrap();
    let pool = crate::test_utils::init_test_db().await.pool;
    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "viewer-game".to_string(),
        name: "Viewer Game".to_string(),
        game_type: GameType::Gimi,
        instance_path: temp.path().to_path_buf(),
        mod_path: root,
        ready_to_move_path: None,
        launch_mode: LaunchMode::Standalone,
        game_exe: None,
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
    });
    config.save_settings(settings).unwrap();
    (temp, config, folder)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn viewer_receipt_retains_the_mutation_lease_until_launch_finishes() {
    use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
    let (_temp, config, folder) = viewer_fixture().await;
    let coordinator = MutationCoordinator::unconfigured();
    let prepared = prepare_mod_viewer_launch(
        &config,
        &coordinator,
        "viewer-game",
        folder.to_str().unwrap(),
        None,
    )
    .await
    .unwrap();
    assert!(!prepared.receipt.file_manifest.is_empty());
    assert!(coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await
        .is_err());
    drop(prepared);
    assert!(coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await
        .is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn confirmed_viewer_compatibility_is_backed_up_before_receipt_capture() {
    use crate::modules::mutation::coordinator::MutationCoordinator;
    let (_temp, config, folder) = viewer_fixture().await;
    let original = "[TextureOverridefoo]\n\
hash = 01234567\n\
vb0 = Resourcefoo\n\
\n\
[TextureOverridefooA]\n\
hash = 89abcdef\n\
match_first_index = 0\n\
ib = ResourcefooAIB\n\
\n\
[Resourcefoo]\n\
type = Buffer\n\
stride = 24\n\
filename = foo.buf\n\
\n\
[ResourcefooAIB]\n\
type = Buffer\n\
format = DXGI_FORMAT_R32_UINT\n\
filename = fooA.ib\n";
    std::fs::write(folder.join("foo.ini"), original).unwrap();
    std::fs::write(folder.join("foo.buf"), [0_u8; 24]).unwrap();
    std::fs::write(folder.join("fooA.ib"), [0_u8; 4]).unwrap();
    let plan = crate::modules::library::api::mod_health::viewer_compatibility::
            inspect_mod_viewer_compatibility(&folder)
            .unwrap()
            .unwrap();

    let prepared = prepare_mod_viewer_launch(
        &config,
        &MutationCoordinator::unconfigured(),
        "viewer-game",
        folder.to_str().unwrap(),
        Some(&plan),
    )
    .await
    .unwrap();

    let updated = std::fs::read(folder.join("foo.ini")).unwrap();
    assert!(String::from_utf8_lossy(&updated).contains("[TextureOverridefooPosition]"));
    assert_eq!(
        std::fs::read(folder.join("foo.ini.bak")).unwrap(),
        original.as_bytes()
    );
    let receipt_entry = prepared
        .receipt
        .file_manifest
        .iter()
        .find(|entry| entry.relative_path == "foo.ini")
        .expect("receipt includes prepared INI");
    assert_eq!(
        receipt_entry.blake3,
        blake3::hash(&updated).to_hex().to_string()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn viewer_receipt_refuses_a_folder_renamed_while_waiting_for_the_lease() {
    use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
    use std::future::Future;
    let (temp, config, folder) = viewer_fixture().await;
    let coordinator = MutationCoordinator::unconfigured();
    let mutation = coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await
        .unwrap();
    let requested = folder.to_string_lossy().into_owned();
    let preparing =
        prepare_mod_viewer_launch(&config, &coordinator, "viewer-game", &requested, None);
    tokio::pin!(preparing);
    let blocked =
        std::future::poll_fn(|cx| std::task::Poll::Ready(preparing.as_mut().poll(cx).is_pending()))
            .await;
    assert!(
        blocked,
        "receipt scanning must wait for the structural mutation"
    );
    std::fs::rename(&folder, temp.path().join("Moved")).unwrap();
    drop(mutation);
    assert!(preparing.await.is_err());
    assert!(!folder.exists());
}

#[test]
fn preset_status_overlay_change_requires_runtime_sync() {
    let previous = AppSettings::default();
    let mut saved = previous.clone();
    saved.hotkeys.preset_status_overlay_enabled = true;

    assert!(hotkey_runtime_inputs_changed(&previous, &saved));
    assert!(!hotkey_runtime_inputs_changed(&previous, &previous));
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
    };
    let mut previous = AppSettings::default();
    previous.games.push(game.clone());
    let mut requested = previous.clone();
    requested.games[0].mod_path = "D:/Other/Mods".into();

    assert!(validate_mods_roots_unchanged(&previous, &requested).is_err());
    requested.games[0].mod_path = "C:\\Games\\Importer\\Mods".into();
    assert!(validate_mods_roots_unchanged(&previous, &requested).is_ok());
}

#[test]
fn disabled_ini_flag_uses_only_direct_disabled_ini_files() {
    let folder = tempfile::tempdir().expect("temporary mod folder should create");
    std::fs::write(folder.path().join("DISABLED_mod.ini"), "[Constants]")
        .expect("disabled ini fixture should write");
    assert!(should_pass_disabled_ini(folder.path()).expect("direct disabled ini should inspect"));

    let nested = folder.path().join("nested");
    std::fs::create_dir(&nested).expect("nested folder should create");
    std::fs::write(nested.join("active.ini"), "[Constants]")
        .expect("nested active ini fixture should write");
    assert!(
        should_pass_disabled_ini(folder.path()).expect("nested ini should be ignored"),
        "nested files must not affect the direct-file launch argument"
    );
}

#[test]
fn active_ini_wins_over_disabled_ini_and_folder_name() {
    let folder = tempfile::Builder::new()
        .prefix("DISABLED ")
        .tempdir()
        .expect("temporary disabled-folder-named mod should create");
    std::fs::write(folder.path().join("DISABLED_mod.ini"), "[Constants]")
        .expect("disabled ini fixture should write");
    std::fs::write(folder.path().join("active.INI"), "[Constants]")
        .expect("active ini fixture should write");

    assert!(
        !should_pass_disabled_ini(folder.path()).expect("active and disabled ini should inspect"),
        "a folder name starting with DISABLED must not force --disabled-ini"
    );
}

#[test]
fn only_supported_mod_viewer_games_can_launch() {
    for game_type in [
        GameType::Gimi,
        GameType::Zzmi,
        GameType::Wwmi,
        GameType::Srmi,
    ] {
        assert!(ensure_mod_viewer_supports(game_type).is_ok());
    }
    assert!(ensure_mod_viewer_supports(GameType::Efmi).is_err());
}

#[test]
fn mod_viewer_command_passes_executable_and_folder_as_separate_arguments() {
    let executable = std::path::Path::new("C:/Tools/3DMigoto Mod Viewer.exe");
    let mod_folder = std::path::Path::new("C:/Mods/Character With Spaces");
    let command = build_mod_viewer_command(executable, mod_folder, true);

    assert_eq!(command.get_program(), executable.as_os_str());
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        vec![
            mod_folder.as_os_str(),
            std::ffi::OsStr::new("--disabled-ini")
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mod_viewer_folder_validation_rejects_paths_outside_the_game_mods_root() {
    let pool = crate::test_utils::init_test_db().await.pool;
    let service = ConfigService::new_for_test(pool);
    let temp = tempfile::tempdir().expect("temporary game directory should create");
    let mods_root = temp.path().join("Mods");
    let mod_folder = mods_root.join("Valid Mod");
    let outside_folder = temp.path().join("Outside Mod");
    std::fs::create_dir_all(&mod_folder).expect("mod folder should create");
    std::fs::create_dir(&outside_folder).expect("outside folder should create");

    let mut settings = AppSettings::default();
    settings.games.push(GameConfig {
        id: "game-a".to_string(),
        name: "Game A".to_string(),
        game_type: GameType::Gimi,
        instance_path: temp.path().to_path_buf(),
        mod_path: mods_root,
        ready_to_move_path: None,
        launch_mode: LaunchMode::Standalone,
        game_exe: None,
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
    });
    service
        .save_settings(settings)
        .expect("game settings should save");

    assert!(validate_mod_viewer_folder(&service, "game-a", &mod_folder.to_string_lossy(),).is_ok());
    assert!(
        validate_mod_viewer_folder(&service, "game-a", &outside_folder.to_string_lossy(),).is_err()
    );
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
