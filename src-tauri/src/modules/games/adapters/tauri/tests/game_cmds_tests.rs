// use super::*;
use crate::modules::settings::api::config::ConfigService;

use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

async fn setup_pool() -> sqlx::SqlitePool {
    crate::test_utils::init_test_db().await.pool
}

// Minimal valid 3DMigoto folder requirement
fn create_valid_instance(dir: &Path) {
    fs::create_dir_all(dir.join("Mods")).unwrap();
    fs::write(dir.join("d3dx.ini"), "[Constants]").unwrap();
    fs::write(dir.join("d3d11.dll"), "fake-dll").unwrap();
    fs::write(dir.join("3DMigotoLoader.exe"), "fake-exe").unwrap();
}

fn create_xxmi_launcher(root: &Path) {
    let launcher = root.join("Resources").join("Bin").join("XXMI Launcher.exe");
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    fs::write(launcher, "fake-exe").unwrap();
}

#[test]
fn test_xxmi_launch_args_select_the_importer_without_a_direct_game_exe() {
    assert_eq!(
        super::xxmi_launch_args(crate::modules::games::domain::models::GameType::Wwmi),
        ["--nogui", "--xxmi", "WWMI"]
    );
}

#[test]
fn test_launch_rejects_directories_as_executables() {
    let temp = TempDir::new().unwrap();
    let error = super::ensure_executable_file(temp.path(), "Game", true).unwrap_err();

    assert!(error.to_string().contains("regular, non-symlink file"));
}

#[cfg(windows)]
#[test]
fn agl_launch_keeps_the_users_quoted_windows_command_line() {
    let mut command = std::process::Command::new("not-executed.exe");
    let arguments = r#"--profile "My Profile" --empty "" --directory "C:\Mods Folder\\""#;
    super::apply_launch_arguments(&mut command, arguments);
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [std::ffi::OsStr::new(arguments)]
    );
}

#[test]
fn agl_launch_rejects_control_characters_in_arguments() {
    assert!(super::validate_launch_arguments("--dx11 -popupwindow").is_ok());
    assert!(super::validate_launch_arguments("--bad\n--flag").is_err());
    assert!(super::validate_launch_arguments("--bad\r").is_err());
    assert!(super::validate_launch_arguments("--bad\0").is_err());
}

#[test]
fn agl_loader_detection_requires_the_configured_executable_identity() {
    let root = TempDir::new().unwrap();
    fs::create_dir(root.path().join("a")).unwrap();
    fs::create_dir(root.path().join("b")).unwrap();
    let configured = root.path().join("a/Loader.exe");
    let other = root.path().join("b/Loader.exe");
    fs::write(&configured, "configured loader").unwrap();
    fs::write(&other, "another loader").unwrap();
    assert!(
        !super::configured_loader_is_running(&configured, [other.as_path()].into_iter()).unwrap()
    );
    assert!(
        super::configured_loader_is_running(&configured, [configured.as_path()].into_iter())
            .unwrap()
    );
    let alias = root.path().join("alias.exe");
    fs::hard_link(&configured, &alias).unwrap();
    assert!(
        super::configured_loader_is_running(&configured, [alias.as_path()].into_iter()).unwrap()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn test_auto_detect_games() {
    let pool = setup_pool().await;
    let service = ConfigService::new_for_test(pool);

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("XXMI");
    fs::create_dir_all(&root).unwrap();
    create_xxmi_launcher(&root);

    // Create valid GIMI
    create_valid_instance(&root.join("GIMI"));

    let results = super::auto_detect_games_inner(&service, &root.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].game_type,
        crate::modules::games::domain::models::GameType::Gimi
    );
    assert_eq!(
        results[0].launch_mode,
        crate::modules::games::domain::models::LaunchMode::XxmiManaged
    );
    assert_eq!(results[0].game_exe, None);
    assert_eq!(
        results[0].xxmi_launcher_exe,
        Some(root.join("Resources").join("Bin").join("XXMI Launcher.exe"))
    );

    // Persist to DB/Settings
    super::save_onboarding_games_inner(&service, results)
        .await
        .unwrap();

    // DB verification
    let settings = service.get_settings();
    assert_eq!(settings.games.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn test_add_game_manual_and_duplicate() {
    let pool = setup_pool().await;
    let service = ConfigService::new_for_test(pool);

    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("MyGimi");
    create_valid_instance(&game_dir);

    // Initial add
    let result = super::add_game_manual_inner(&service, "GIMI", &game_dir.to_string_lossy()).await;
    assert!(result.is_ok());
    let game = result.unwrap();

    // Persist
    super::save_onboarding_games_inner(&service, vec![game])
        .await
        .unwrap();

    // Duplicate add should fail
    let dup_result =
        super::add_game_manual_inner(&service, "GIMI", &game_dir.to_string_lossy()).await;
    assert!(dup_result.is_err());
    assert!(
        dup_result
            .unwrap_err()
            .to_string()
            .contains("already registered"),
        "Duplicate addition was not prevented."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn test_add_game_manual_persists_selected_mods_subfolder() {
    let pool = setup_pool().await;
    let service = ConfigService::new_for_test(pool.clone());
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("GIMI");
    create_valid_instance(&game_dir);
    let selected = game_dir.join("Mods").join("character");
    fs::create_dir_all(selected.join("Aether")).unwrap();

    let game = super::add_game_manual_inner(&service, "GIMI", &selected.to_string_lossy())
        .await
        .unwrap();

    assert_eq!(game.instance_path, game_dir);
    assert_eq!(game.game_exe, None);
    assert_eq!(game.mod_path, selected);
    super::save_onboarding_games_inner(&service, vec![game])
        .await
        .unwrap();

    let stored: (String, String) = sqlx::query_as("SELECT path, mods_path FROM games LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(PathBuf::from(stored.0), game_dir);
    assert_eq!(PathBuf::from(stored.1), selected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn test_add_game_manual_rejects_unicode_duplicate_with_ascii_case_and_slash_variants() {
    let pool = setup_pool().await;
    let service = ConfigService::new_for_test(pool);

    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("My日本語GIMI");
    create_valid_instance(&game_dir);

    let game = super::add_game_manual_inner(&service, "GIMI", &game_dir.to_string_lossy())
        .await
        .unwrap();

    super::save_onboarding_games_inner(&service, vec![game])
        .await
        .unwrap();

    let duplicate_variant = game_dir
        .to_string_lossy()
        .replace('\\', "/")
        .replace("My", "my")
        .replace("GIMI", "gimi");

    let dup_result = super::add_game_manual_inner(&service, "GIMI", &duplicate_variant).await;

    assert!(dup_result.is_err());
    assert!(dup_result
        .unwrap_err()
        .to_string()
        .contains("already registered"));
}

#[test]
fn test_ensure_executable_file_accepts_shortcuts_and_scripts() {
    let tmp = TempDir::new().unwrap();
    for ext in ["exe", "lnk", "bat", "cmd"] {
        let candidate = tmp.path().join(format!("launcher.{ext}"));
        fs::write(&candidate, "payload").unwrap();
        assert!(
            super::ensure_executable_file(&candidate, "Launcher", true).is_ok(),
            "expected .{ext} to be accepted when scripts allowed"
        );
        let expected_elevated = ext == "exe";
        assert_eq!(
            super::ensure_executable_file(&candidate, "Launcher", false).is_ok(),
            expected_elevated,
            "unexpected elevated launch decision for .{ext}"
        );
    }

    let text_file = tmp.path().join("notes.txt");
    fs::write(&text_file, "not runnable").unwrap();
    let rejected = super::ensure_executable_file(&text_file, "Launcher", true);
    assert!(rejected.is_err());
}

#[test]
fn test_validate_launch_arguments_rejects_control_newlines_and_nul() {
    assert!(super::validate_launch_arguments("--nogui --xxmi GIMI").is_ok());
    assert!(super::validate_launch_arguments("--nogui\nwhoami").is_err());
    assert!(super::validate_launch_arguments("--nogui\0").is_err());
    assert!(super::validate_launch_arguments_for_target("--flag", true).is_ok());
    assert!(super::validate_launch_arguments_for_target("--flag & calc", true).is_err());
    assert!(super::validate_launch_arguments_for_target("--flag | whoami", true).is_err());
    assert!(super::validate_launch_arguments_for_target("%COMSPEC%", true).is_err());
}

#[test]
fn test_validate_pre_launch_executable_rejects_shells_scripts_and_unc() {
    let tmp = TempDir::new().unwrap();
    let bat = tmp.path().join("setup.bat");
    fs::write(&bat, "echo hi").unwrap();
    assert!(super::validate_pre_launch_executable(&bat).is_err());

    let cmd_exe = tmp.path().join("cmd.exe");
    fs::write(&cmd_exe, "mz").unwrap();
    assert!(super::validate_pre_launch_executable(&cmd_exe).is_err());

    assert!(
        super::validate_pre_launch_executable(&PathBuf::from(r"\\server\share\tool.exe")).is_err()
    );

    let valid_exe = tmp.path().join("ReshadeHelper.exe");
    fs::write(&valid_exe, "mz").unwrap();
    assert!(super::validate_pre_launch_executable(&valid_exe).is_ok());
}

#[test]
fn test_ensure_official_launcher_file_accepts_exe_and_lnk_and_rejects_scripts() {
    let tmp = TempDir::new().unwrap();
    for ext in ["exe", "lnk"] {
        let candidate = tmp.path().join(format!("HoYoPlay.{ext}"));
        fs::write(&candidate, "mz").unwrap();
        assert!(
            super::ensure_official_launcher_file(&candidate).is_ok(),
            "expected .{ext} to be accepted as official launcher"
        );
    }

    for ext in ["bat", "cmd", "ps1"] {
        let script = tmp.path().join(format!("Start.{ext}"));
        fs::write(&script, "echo hi").unwrap();
        assert!(
            super::ensure_official_launcher_file(&script).is_err(),
            "expected .{ext} to be rejected as official launcher"
        );
    }

    let cmd_exe = tmp.path().join("cmd.exe");
    fs::write(&cmd_exe, "mz").unwrap();
    assert!(super::ensure_official_launcher_file(&cmd_exe).is_err());

    assert!(
        super::ensure_official_launcher_file(&PathBuf::from(r"\\server\share\launcher.exe"))
            .is_err()
    );
}

#[test]
fn test_standalone_launch_target_roundtrip() {
    use crate::modules::games::domain::models::StandaloneLaunchTarget;

    assert_eq!(
        StandaloneLaunchTarget::from_persisted("direct_exe"),
        StandaloneLaunchTarget::DirectExe
    );
    assert_eq!(
        StandaloneLaunchTarget::from_persisted("official_launcher"),
        StandaloneLaunchTarget::OfficialLauncher
    );
    assert_eq!(
        StandaloneLaunchTarget::from_persisted("loader_only"),
        StandaloneLaunchTarget::LoaderOnly
    );
    assert_eq!(
        StandaloneLaunchTarget::from_persisted("unknown_value"),
        StandaloneLaunchTarget::DirectExe
    );
    assert_eq!(
        StandaloneLaunchTarget::DirectExe.as_persisted(),
        "direct_exe"
    );
    assert_eq!(
        StandaloneLaunchTarget::OfficialLauncher.as_persisted(),
        "official_launcher"
    );
    assert_eq!(
        StandaloneLaunchTarget::LoaderOnly.as_persisted(),
        "loader_only"
    );
}

#[tokio::test]
async fn test_launch_standalone_validates_loader_only_and_official_launcher_targets() {
    use crate::modules::games::domain::models::{GameType, LaunchMode, StandaloneLaunchTarget};
    use crate::modules::settings::api::config::GameConfig;

    let base_game = GameConfig {
        id: "g1".to_string(),
        name: "Genshin".to_string(),
        game_type: GameType::Gimi,
        instance_path: PathBuf::from("C:/Games/GIMI"),
        mod_path: PathBuf::from("C:/Games/GIMI/Mods"),
        ready_to_move_path: None,
        launch_mode: LaunchMode::Standalone,
        game_exe: None,
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        pre_launch: None,
        standalone_launch_target: StandaloneLaunchTarget::LoaderOnly,
        official_launcher_exe: None,
        warnings: vec![],
    };

    let err = super::launch_standalone_game(&base_game, true, false)
        .await
        .expect_err("loader_only without loader_exe must fail");
    assert!(err
        .to_string()
        .contains("Loader executable is not configured"));

    let official_game = GameConfig {
        standalone_launch_target: StandaloneLaunchTarget::OfficialLauncher,
        ..base_game.clone()
    };
    let err = super::launch_standalone_game(&official_game, true, false)
        .await
        .expect_err("official_launcher without official_launcher_exe must fail");
    assert!(err
        .to_string()
        .contains("Official launcher executable is not configured"));

    let direct_override_missing_loader = GameConfig {
        standalone_launch_target: StandaloneLaunchTarget::DirectExe,
        game_exe: Some(PathBuf::from("D:/Games/GenshinImpact.exe")),
        loader_exe: None,
        ..base_game.clone()
    };
    let err = super::launch_standalone_game(&direct_override_missing_loader, false, true)
        .await
        .expect_err("direct loader override must require loader_exe even if game_exe is set");
    assert!(err
        .to_string()
        .contains("Loader executable is not configured"));

    let err = super::validate_mode_requirements(&base_game, LaunchMode::XxmiManaged, false)
        .expect_err("xxmi_managed must require xxmi_launcher_exe");
    assert!(err.to_string().contains("XXMI launcher is not configured"));
}
