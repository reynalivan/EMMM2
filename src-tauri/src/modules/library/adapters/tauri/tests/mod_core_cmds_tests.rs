use super::*;
use crate::modules::library::application::mods::core_ops::{
    rename_mod_folder_inner, toggle_mod_inner,
};
use crate::modules::library::application::mods::trash;
use std::fs;
use tempfile::TempDir;

#[cfg(windows)]
#[test]
fn regression_ini_editor_rejects_disabled_alias_junction_escape() {
    use std::os::windows::process::CommandExt;
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("Mods/Skin");
    let outside = tmp.path().join("DISABLED Mods/Skin");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("external.ini"), "[Constants]").unwrap();
    let link = folder.join("linked");
    let script = format!(
        "New-Item -ItemType Junction -Path '{}' -Target '{}' | Out-Null",
        link.display().to_string().replace('\'', "''"),
        outside.display().to_string().replace('\'', "''")
    );
    let result = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x08000000)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(resolve_ini_editor_path(&folder, "linked/external.ini").is_err());
}

#[test]
fn regression_create_folder_rejects_replaced_staging() {
    let tmp = TempDir::new().unwrap();
    let prepared = prepare_folder_create(tmp.path(), "Variants").unwrap();
    prepared.prepare().unwrap();
    let owned = tmp.path().join("OwnedStage");
    fs::rename(&prepared.stage, &owned).unwrap();
    fs::create_dir(&prepared.stage).unwrap();
    assert!(prepared.promote().is_err());
    assert!(prepared.stage.is_dir());
    assert!(owned.is_dir());
    assert!(!prepared.target.exists());
}

#[test]
fn regression_create_folder_rollback_preserves_replacement_target() {
    let tmp = TempDir::new().unwrap();
    let prepared = prepare_folder_create(tmp.path(), "Variants").unwrap();
    prepared.prepare().unwrap();
    prepared.promote().unwrap();
    let owned = tmp.path().join("OwnedTarget");
    fs::rename(&prepared.target, &owned).unwrap();
    fs::create_dir(&prepared.target).unwrap();
    assert!(prepared.rollback().is_err());
    assert!(prepared.target.is_dir());
    assert!(owned.is_dir());
    assert!(!prepared.stage.exists());
}

#[test]
fn create_folder_never_overwrites_a_raced_destination() {
    let tmp = TempDir::new().unwrap();
    let prepared = prepare_folder_create(tmp.path(), "Variants").unwrap();
    prepared.prepare().unwrap();
    fs::create_dir(&prepared.target).unwrap();
    let sentinel = prepared.target.join("foreign.txt");
    fs::write(&sentinel, b"foreign").unwrap();
    assert!(prepared.promote().is_err());
    prepared.rollback().unwrap();
    assert!(!prepared.stage.exists());
    assert_eq!(fs::read(sentinel).unwrap(), b"foreign");
}

#[test]
fn create_folder_preserves_foreign_staging_after_parent_replacement() {
    let tmp = TempDir::new().unwrap();
    let parent = tmp.path().join("Object");
    fs::create_dir(&parent).unwrap();
    let prepared = prepare_folder_create(&parent, "Variants").unwrap();
    prepared.prepare().unwrap();
    let owned = tmp.path().join("OwnedParent");
    fs::rename(&parent, &owned).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::create_dir(&prepared.stage).unwrap();
    let sentinel = prepared.stage.join("foreign.txt");
    fs::write(&sentinel, b"foreign").unwrap();
    assert!(prepared.promote().is_err());
    assert!(prepared.rollback().is_err());
    assert_eq!(fs::read(sentinel).unwrap(), b"foreign");
    assert!(owned.join(prepared.stage.file_name().unwrap()).is_dir());
    assert!(!prepared.target.exists());
}

#[test]
fn ini_editor_path_accepts_existing_ini_file() {
    let tmp = TempDir::new().unwrap();
    let ini = tmp.path().join("config.ini");
    fs::write(&ini, "[Constants]").unwrap();

    assert_eq!(
        resolve_ini_editor_path(tmp.path(), "config.ini").unwrap(),
        ini.canonicalize().unwrap()
    );
}

#[test]
fn ini_editor_path_accepts_nested_paths_but_rejects_traversal() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir(tmp.path().join("nested")).unwrap();
    let nested_ini = tmp.path().join("nested/config.ini");
    fs::write(&nested_ini, "[Constants]").unwrap();

    assert_eq!(
        resolve_ini_editor_path(tmp.path(), "nested/config.ini").unwrap(),
        nested_ini.canonicalize().unwrap()
    );
    assert!(resolve_ini_editor_path(tmp.path(), "..\\config.ini").is_err());
}

#[test]
fn ini_editor_path_rejects_non_ini_files() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("notes.txt"), "notes").unwrap();

    assert!(resolve_ini_editor_path(tmp.path(), "notes.txt").is_err());
}

#[test]
fn create_folder_rejects_empty_or_duplicate_disk_names() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir(tmp.path().join("Variants")).unwrap();

    let empty = prepare_folder_create(tmp.path(), "").expect_err("empty name is invalid");
    assert!(empty.to_string().contains("cannot be empty"));

    let duplicate = prepare_folder_create(tmp.path(), "variants")
        .expect_err("case-insensitive duplicate must be rejected");
    assert!(duplicate.to_string().contains("already exists"));
}

#[test]
fn create_folder_stages_and_promotes_one_new_directory() {
    let tmp = TempDir::new().unwrap();
    let prepared = prepare_folder_create(tmp.path(), "Variants").unwrap();

    prepared.prepare().unwrap();
    assert!(prepared.stage.is_dir());
    assert!(!prepared.target.exists());
    assert_eq!(
        prepared.journal_step().unwrap().expected_identity,
        Some(prepared.owned_stage().unwrap().identity().to_string())
    );

    prepared.promote().unwrap();
    assert!(prepared.target.is_dir());
    assert!(!prepared.stage.exists());
}

#[test]
fn open_folder_preflight_uses_containment_and_conflict_validation_without_reconcile() {
    let source = include_str!("../mod_core_cmds.rs");
    let start = source
        .find("async fn ensure_path_can_be_opened(")
        .expect("open-folder preflight source");
    let remainder = &source[start..];
    let end = remainder
        .find("async fn resolve_and_heal_db_path")
        .expect("next helper boundary");
    let preflight = &remainder[..end];

    assert!(preflight.contains("ensure_open_path_preflight"));
    assert!(!preflight.contains("ensure_mutation_preflight_for_paths"));
}

#[test]
fn explorer_target_follows_disabled_folder_after_a_disk_toggle() {
    let tmp = TempDir::new().unwrap();
    let disabled = tmp.path().join("DISABLED Example");
    let enabled = tmp.path().join("Example");
    fs::create_dir(&disabled).unwrap();

    let resolved = resolve_open_explorer_target(tmp.path(), &disabled);
    assert_eq!(resolved, disabled);

    fs::rename(&disabled, &enabled).unwrap();
    let resolved = resolve_open_explorer_target(tmp.path(), &disabled);
    assert_eq!(resolved, enabled);

    fs::rename(&enabled, &disabled).unwrap();
    let resolved = resolve_open_explorer_target(tmp.path(), &enabled);
    assert_eq!(resolved, disabled);
}

#[test]
fn explorer_target_keeps_exact_folder_when_both_name_variants_exist() {
    let tmp = TempDir::new().unwrap();
    let disabled = tmp.path().join("DISABLED Example");
    let enabled = tmp.path().join("Example");
    fs::create_dir(&disabled).unwrap();
    fs::create_dir(&enabled).unwrap();

    assert_eq!(
        resolve_open_explorer_target(tmp.path(), &disabled),
        disabled
    );
    assert_eq!(resolve_open_explorer_target(tmp.path(), &enabled), enabled);
}

#[test]
fn rename_rejects_case_insensitive_duplicate() {
    let tmp = TempDir::new().unwrap();
    let raiden = tmp.path().join("Raiden");
    fs::create_dir(&raiden).unwrap();
    let other = tmp.path().join("Other");
    fs::create_dir(&other).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        other.to_string_lossy().to_string(),
        "raiden".to_string(),
    ));

    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("already exists"));
}

#[test]
fn rename_rejects_disabled_prefix_identity_collision() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("Blue");
    let existing = tmp.path().join("DISABLED Red");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&existing).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        source.to_string_lossy().to_string(),
        "Red".to_string(),
    ));

    assert!(result.is_err());
    assert!(
        source.exists(),
        "failed rename must leave the source untouched"
    );
    assert!(existing.exists());
}

#[test]
fn rename_rejects_disabled_prefix_in_user_base_name_without_writes() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("Blue");
    fs::create_dir(&source).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        source.to_string_lossy().to_string(),
        "DISABLED Red".to_string(),
    ));

    let error = result.expect_err("status prefixes are not valid user base names");
    assert!(error.to_string().contains("DISABLED prefix"));
    assert!(
        source.is_dir(),
        "validation must run before the disk rename"
    );
    assert!(!tmp.path().join("DISABLED Red").exists());
}

#[test]
fn rename_rejects_windows_reserved_base_name_before_writing() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("Blue");
    fs::create_dir(&source).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        source.to_string_lossy().to_string(),
        "CON.txt".to_string(),
    ));

    let error = result.expect_err("Windows device names must be rejected on every platform");
    assert!(error.to_string().contains("reserved by Windows"));
    assert!(
        source.is_dir(),
        "validation must run before the disk rename"
    );
}

#[test]
fn standardize_prefix_lowercase_underscore() {
    assert_eq!(standardize_prefix("disabled_Ayaka", true), "Ayaka");
    assert_eq!(
        standardize_prefix("disabled_Ayaka", false),
        "DISABLED Ayaka"
    );
}

#[test]
fn standardize_prefix_dash_variant() {
    assert_eq!(standardize_prefix("DISABLED-Keqing", true), "Keqing");
    assert_eq!(
        standardize_prefix("DISABLED-Keqing", false),
        "DISABLED Keqing"
    );
}

#[test]
fn toggle_with_bad_prefix_filesystem() {
    let tmp = TempDir::new().unwrap();
    let bad_name = tmp.path().join("disabled_Ayaka");
    fs::create_dir(&bad_name).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(toggle_mod_inner(
        &state,
        bad_name.to_string_lossy().to_string(),
        true,
    ));

    assert!(result.is_ok());
    assert!(result.is_ok());
    assert!(!result.unwrap().contains("disabled_"));
}

#[test]
fn rename_rejects_invalid_chars() {
    let tmp = TempDir::new().unwrap();
    let old_dir = tmp.path().join("OldMod");
    fs::create_dir(&old_dir).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        old_dir.to_string_lossy().to_string(),
        "New*Mod".to_string(),
    ));

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Invalid folder name"));
}

#[test]
fn delete_mod_moves_to_trash() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("DeleteMe");
    fs::create_dir(&mod_dir).unwrap();
    fs::write(mod_dir.join("test.txt"), "hello").unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(trash::move_to_trash_guarded(
        &state,
        mod_dir.to_string_lossy().to_string(),
    ));

    assert!(result.is_ok());
    assert!(
        !mod_dir.exists(),
        "Original directory should be deleted/moved"
    );
}

#[test]
fn rename_enabled_mod_success() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("EnabledMod");
    fs::create_dir(&mod_dir).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        mod_dir.to_string_lossy().to_string(),
        "BetterName".to_string(),
    ));

    assert!(result.is_ok());
    let res = result.unwrap();
    assert_eq!(res.new_name, "BetterName");
    assert!(res.sync_warning.is_none());
    assert!(res.new_path.ends_with("BetterName"));
    assert!(Path::new(&res.new_path).exists());
    assert!(!mod_dir.exists());
}

#[test]
fn rename_disabled_mod_preserves_prefix() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("DISABLED OldName");
    fs::create_dir(&mod_dir).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        mod_dir.to_string_lossy().to_string(),
        "NewName".to_string(),
    ));

    assert!(result.is_ok());
    let res = result.unwrap();
    assert_eq!(res.new_name, "NewName");
    assert!(Path::new(&res.new_path).exists());
    assert!(res.new_path.ends_with("DISABLED NewName"));
}

#[test]
fn rename_path_collision() {
    let tmp = TempDir::new().unwrap();
    let mod_a = tmp.path().join("ModA");
    let mod_b = tmp.path().join("ModB");
    fs::create_dir(&mod_a).unwrap();
    fs::create_dir(&mod_b).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        mod_b.to_string_lossy().to_string(),
        "ModA".to_string(),
    ));

    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("already exists"));
}

// Covers: TC-20-05 (Collision detection on toggle)
#[test]
fn toggle_mod_collision() {
    let tmp = TempDir::new().unwrap();
    let disabled_mod = tmp.path().join("DISABLED MyMod");
    let enabled_mod = tmp.path().join("MyMod");

    fs::create_dir(&disabled_mod).unwrap();
    fs::create_dir(&enabled_mod).unwrap(); // The conflict existing

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();

    let result = rt.block_on(toggle_mod_inner(
        &state,
        disabled_mod.to_string_lossy().to_string(),
        true, // attempt to enable "DISABLED MyMod" -> "MyMod"
    ));

    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(err_msg.contains("Conflict") || err_msg.contains("exists"));
}

#[test]
fn rename_updates_info_json_preserves_other_keys() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("InfoMod");
    fs::create_dir(&mod_dir).unwrap();

    // Create an initial info.json with some extra fields
    let initial_info = r#"{
        "actual_name": "OldName",
        "author": "TestAuthor",
        "description": "Don't touch this",
        "version": "1.0",
        "tags": ["tag1"],
        "is_safe": true,
        "is_favorite": true,
        "is_auto_sync": false,
        "preset_name": [],
        "metadata": {}
    }"#;
    fs::write(mod_dir.join("info.json"), initial_info).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let state = WatcherState::new();
    let result = rt.block_on(rename_mod_folder_inner(
        &state,
        mod_dir.to_string_lossy().to_string(),
        "NewName".to_string(),
    ));

    assert!(result.is_ok());
    let res = result.unwrap();
    let new_path = Path::new(&res.new_path);
    assert!(new_path.exists());

    // Read the updated info.json
    let info_content = fs::read_to_string(new_path.join("info.json")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&info_content).unwrap();

    // Verify name changed but others preserved
    assert_eq!(parsed["actual_name"], "NewName");
    assert_eq!(parsed["author"], "TestAuthor");
    assert_eq!(parsed["description"], "Don't touch this");
    assert_eq!(parsed["is_favorite"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn open_in_explorer_rejects_file_targets_inside_mods_root() {
    let tmp = TempDir::new().unwrap();
    let mods_root = tmp.path().join("Mods");
    let mod_dir = mods_root.join("ModA");
    fs::create_dir_all(&mod_dir).unwrap();
    let script_file = mod_dir.join("payload.bat");
    fs::write(&script_file, "@echo off\n").unwrap();

    let pool = crate::test_utils::init_test_db().await.pool;
    let config =
        crate::modules::settings::api::config::ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings
        .games
        .push(crate::modules::settings::api::config::GameConfig {
            id: "game-1".to_string(),
            name: "Test Game".to_string(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: tmp.path().to_path_buf(),
            mod_path: mods_root,
            ready_to_move_path: None,
            launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
            game_exe: Some(tmp.path().join("game.exe")),
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        });
    config.save_settings(settings).unwrap();

    assert!(validate_explorer_dir_target(&config, "game-1", &mod_dir.to_string_lossy()).is_ok());
    let err = validate_explorer_dir_target(&config, "game-1", &script_file.to_string_lossy())
        .expect_err("file targets must not be passed to explorer");
    assert!(err.to_string().contains("directory"));
}

#[test]
fn plan_rename_target_name_preserves_lowercase_disabled_prefix() {
    assert_eq!(
        plan_rename_target_name("disabled OldMod", "NewMod"),
        "DISABLED NewMod"
    );
    assert_eq!(plan_rename_target_name("OldMod", "NewMod"), "NewMod");
}

#[cfg(target_os = "windows")]
#[test]
fn rename_windows_path_limit_accounts_for_disabled_prefix() {
    let tmp = TempDir::new().unwrap();
    let base_len = tmp.path().to_string_lossy().len();
    let max_enabled_name_len = 260usize.saturating_sub(base_len + 1);
    // Fits without "DISABLED " prefix, exceeds 260 chars once "DISABLED " (9 chars) is prepended
    let borderline_name = "a".repeat(max_enabled_name_len.saturating_sub(2));

    assert!(
        crate::modules::library::application::mods::core_ops::validate_rename_path_length(
            tmp.path(),
            "Short",
            &borderline_name,
        )
        .is_ok()
    );
    let err = crate::modules::library::application::mods::core_ops::validate_rename_path_length(
        tmp.path(),
        "disabled Short",
        &borderline_name,
    )
    .expect_err("DISABLED prefix pushing total path >= 260 must be rejected");
    assert!(err.to_string().contains("Windows path limit exceeded"));
}

#[tokio::test]
async fn rollback_renamed_mod_folder_rejects_externally_replaced_target() {
    let tmp = TempDir::new().unwrap();
    let mods_root = tmp.path().join("Mods");
    let old_path = mods_root.join("Char/OldMod");
    let new_path = mods_root.join("Char/NewMod");
    fs::create_dir_all(&old_path).unwrap();
    let source_proof =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&old_path).unwrap();
    let root_proof =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&mods_root).unwrap();

    // Simulate rename succeeded, then an external actor replaced `new_path`.
    fs::rename(&old_path, &new_path).unwrap();
    let stolen = mods_root.join("Char/Stolen");
    fs::rename(&new_path, &stolen).unwrap();
    fs::create_dir(&new_path).unwrap();
    fs::write(new_path.join("foreign.txt"), b"foreign").unwrap();

    let err = rollback_renamed_mod_folder(
        new_path.clone(),
        old_path.clone(),
        mods_root,
        source_proof,
        root_proof,
        None,
    )
    .await
    .expect_err("rollback must refuse to move an externally replaced directory");
    assert!(!old_path.exists());
    assert!(new_path.join("foreign.txt").is_file());
    let _ = err;
}
