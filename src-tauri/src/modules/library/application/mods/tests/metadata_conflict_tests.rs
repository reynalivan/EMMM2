//! Conflict detection reads paths the way the database actually stores them.
//!
//! `mods.folder_path` is written relative to the mods root by disk reconcile,
//! which runs on startup and after every filesystem change. A reader that
//! treats the column as absolute finds nothing and reports no conflicts --
//! silently, because "no conflicts" is a perfectly ordinary answer.

use super::conflicts_for_enabled_paths;
use crate::modules::games::api::domain::models::ItemStatus;
use crate::modules::system::api::domain::mod_path::ModFolderPath;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// Two enabled mods overriding the same hash: a real conflict to find.
fn two_conflicting_mods(root: &Path) {
    for name in ["ModA", "ModB"] {
        let dir = root.join(name);
        fs::create_dir_all(&dir).expect("mod dir");
        fs::write(
            dir.join("mod.ini"),
            "[TextureOverrideShared]\nhash = abcdef12\nrun = CommandListShared\n",
        )
        .expect("mod ini");
    }
}

#[test]
fn conflicts_are_found_when_paths_are_stored_relative() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();
    two_conflicting_mods(mods_root);

    // Exactly what disk reconcile writes: a path relative to the mods root.
    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    let conflicts = conflicts_for_enabled_paths(mods_root, &stored);

    assert!(
        !conflicts.is_empty(),
        "relative folder_path values must still resolve to the mod folder"
    );
}

#[test]
fn conflicts_are_found_when_paths_are_stored_absolute() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();
    two_conflicting_mods(mods_root);

    // What the scanner commit writes today. Both conventions are in the table,
    // so the reader has to cope with either.
    let stored = vec![
        ModFolderPath::from_stored(mods_root.join("ModA").to_string_lossy().to_string()),
        ModFolderPath::from_stored(mods_root.join("ModB").to_string_lossy().to_string()),
    ];

    let conflicts = conflicts_for_enabled_paths(mods_root, &stored);

    assert!(
        !conflicts.is_empty(),
        "absolute folder_path values must keep working"
    );
}

#[test]
fn a_missing_folder_is_skipped_rather_than_guessed_at() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();
    two_conflicting_mods(mods_root);

    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("Deleted On Disk"),
        ModFolderPath::from_stored("ModB"),
    ];

    // The stale row contributes nothing; the two real mods still conflict.
    let conflicts = conflicts_for_enabled_paths(mods_root, &stored);
    assert!(!conflicts.is_empty());
}

#[test]
fn a_nested_ini_still_counts_as_a_conflict() {
    // Deliberate asymmetry: the conflict scan recurses, the KeyViewer harvest
    // reads top-level INIs only. 3DMigoto loads nested INIs, so they can
    // genuinely collide -- but the overlay stays conservative about which
    // keybinds it claims are live. Pinned so the two do not get "unified" by
    // someone who reads it as an oversight.
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();

    let top = mods_root.join("ModA");
    fs::create_dir_all(&top).expect("mod dir");
    fs::write(
        top.join("mod.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("mod ini");

    let nested = mods_root.join("ModB").join("variants").join("blue");
    fs::create_dir_all(&nested).expect("nested dir");
    fs::write(
        nested.join("blue.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("nested ini");

    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    assert!(
        !conflicts_for_enabled_paths(mods_root, &stored).is_empty(),
        "an INI nested inside an enabled mod still collides"
    );
}

#[test]
fn an_ini_beyond_the_old_depth_limit_still_counts_as_a_conflict() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();

    let mod_a = mods_root.join("ModA");
    fs::create_dir_all(&mod_a).expect("mod dir");
    fs::write(
        mod_a.join("mod.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("mod ini");

    let deep = mods_root
        .join("ModB")
        .join("variants")
        .join("seasonal")
        .join("blue")
        .join("files");
    fs::create_dir_all(&deep).expect("deep dir");
    fs::write(
        deep.join("deep.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("deep ini");

    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    assert!(
        !conflicts_for_enabled_paths(mods_root, &stored).is_empty(),
        "GIMI recursively includes INIs below the previous depth-three limit"
    );
}

#[test]
fn an_ini_inside_a_nested_disabled_folder_does_not_conflict() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();

    let mod_a = mods_root.join("ModA");
    fs::create_dir_all(&mod_a).expect("mod dir");
    fs::write(
        mod_a.join("mod.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("mod ini");

    let disabled = mods_root.join("ModB").join("DISABLED Old Variant");
    fs::create_dir_all(&disabled).expect("disabled variant");
    fs::write(
        disabled.join("old.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("disabled ini");

    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    assert!(
        conflicts_for_enabled_paths(mods_root, &stored).is_empty(),
        "GIMI exclude_recursive = DISABLED* must prune nested disabled variants"
    );
}

#[test]
fn a_disabled_ini_filename_does_not_conflict() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();

    let mod_a = mods_root.join("ModA");
    fs::create_dir_all(&mod_a).expect("mod dir");
    fs::write(
        mod_a.join("mod.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("mod ini");

    let mod_b = mods_root.join("ModB");
    fs::create_dir_all(&mod_b).expect("mod dir");
    fs::write(
        mod_b.join("DISABLEDStelle.ini"),
        "[TextureOverrideShared]\nhash = abcdef12\n",
    )
    .expect("disabled mod ini");

    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    assert!(
        conflicts_for_enabled_paths(mods_root, &stored).is_empty(),
        "INI files whose name starts with DISABLED are not loaded at runtime"
    );
}

#[test]
fn unrelated_mods_do_not_conflict() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();
    for (name, hash) in [("ModA", "aaaa1111"), ("ModB", "bbbb2222")] {
        let dir = mods_root.join(name);
        fs::create_dir_all(&dir).expect("mod dir");
        fs::write(
            dir.join("mod.ini"),
            format!("[TextureOverride{name}]\nhash = {hash}\n"),
        )
        .expect("mod ini");
    }

    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    assert!(
        conflicts_for_enabled_paths(mods_root, &stored).is_empty(),
        "different hashes are not a conflict"
    );
}

#[test]
fn shaderfixes_only_mods_are_included() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();
    let filename = "0123456789abcdef-ps_replace.txt";
    for name in ["ModA", "ModB"] {
        let shader_fixes = mods_root.join(name).join("ShaderFixes");
        fs::create_dir_all(&shader_fixes).expect("shader fixes");
        fs::write(shader_fixes.join(filename), name).expect("replacement");
    }
    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    let conflicts = conflicts_for_enabled_paths(mods_root, &stored);

    assert_eq!(conflicts.len(), 1);
    assert_eq!(
        conflicts[0].kind,
        crate::modules::workspace::api::scanner::conflict::ConflictKind::ShaderReplacement
    );
}

#[test]
fn shader_replacement_inside_a_nested_disabled_folder_does_not_conflict() {
    let temp = TempDir::new().expect("tempdir");
    let mods_root = temp.path();
    let filename = "0123456789abcdef-ps_replace.txt";

    let active = mods_root.join("ModA").join("ShaderFixes");
    fs::create_dir_all(&active).expect("active shader fixes");
    fs::write(active.join(filename), "active").expect("active replacement");

    let disabled = mods_root
        .join("ModB")
        .join("disabled legacy")
        .join("ShaderFixes");
    fs::create_dir_all(&disabled).expect("disabled shader fixes");
    fs::write(disabled.join(filename), "disabled").expect("disabled replacement");

    let stored = vec![
        ModFolderPath::from_stored("ModA"),
        ModFolderPath::from_stored("ModB"),
    ];

    assert!(
        conflicts_for_enabled_paths(mods_root, &stored).is_empty(),
        "disabled descendants must not contribute ShaderFixes replacements"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn update_thumbnail_rejects_non_image_source_without_creating_a_file() {
    use crate::modules::settings::api::config::{ConfigService, GameConfig};
    use crate::platform::fs::guard::validate_path;

    let temp = TempDir::new().unwrap();
    let mods_root = temp.path().join("Mods");
    let mod_dir = mods_root.join("ModA");
    fs::create_dir_all(&mod_dir).unwrap();
    let source = temp.path().join("not-an-image.png");
    fs::write(&source, b"plain text").unwrap();

    let pool = crate::test_utils::init_test_db().await.pool;
    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "game-1".to_string(),
        name: "Test Game".to_string(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        instance_path: temp.path().to_path_buf(),
        mod_path: mods_root,
        ready_to_move_path: None,
        launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
        game_exe: Some(temp.path().join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    });
    config.save_settings(settings).unwrap();
    let validated = validate_path(&config, "game-1", &mod_dir.to_string_lossy()).unwrap();

    assert!(super::update_mod_thumbnail(&validated, &source.to_string_lossy()).is_err());
    assert!(!mod_dir.join("not-an-image.png").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn update_thumbnail_preserves_existing_mod_assets_and_uses_the_reserved_preview_name() {
    use crate::modules::settings::api::config::{ConfigService, GameConfig};
    use crate::platform::fs::guard::validate_path;

    let temp = TempDir::new().unwrap();
    let mods_root = temp.path().join("Mods");
    let mod_dir = mods_root.join("ModA");
    fs::create_dir_all(&mod_dir).unwrap();
    let source_dir = temp.path().join("Source");
    fs::create_dir(&source_dir).unwrap();
    let source = source_dir.join("texture.png");
    image::DynamicImage::new_rgba8(1, 1).save(&source).unwrap();
    let existing_asset = mod_dir.join("texture.png");
    fs::write(&existing_asset, b"original mod asset").unwrap();

    let pool = crate::test_utils::init_test_db().await.pool;
    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "game-1".to_string(),
        name: "Test Game".to_string(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        instance_path: temp.path().to_path_buf(),
        mod_path: mods_root,
        ready_to_move_path: None,
        launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
        game_exe: Some(temp.path().join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    });
    config.save_settings(settings).unwrap();
    let target = validate_path(&config, "game-1", &mod_dir.to_string_lossy()).unwrap();

    let saved = super::update_mod_thumbnail(&target, &source.to_string_lossy()).unwrap();

    assert_eq!(fs::read(&existing_asset).unwrap(), b"original mod asset");
    assert_eq!(
        std::path::Path::new(&saved),
        mod_dir.join("preview_custom.png").canonicalize().unwrap()
    );
    assert!(mod_dir.join("preview_custom.png").is_file());

    crate::platform::images::preview_visibility::set_hidden(
        &mod_dir,
        &[mod_dir.join("preview_custom.png")],
        true,
    )
    .unwrap();
    assert!(
        crate::modules::workspace::api::scanner::core::thumbnail::find_thumbnail(&mod_dir)
            .is_none()
    );
    super::update_mod_thumbnail(&target, &source.to_string_lossy()).unwrap();
    assert_eq!(
        crate::modules::workspace::api::scanner::core::thumbnail::find_thumbnail(&mod_dir),
        Some(mod_dir.join("preview_custom.png"))
    );
    assert_eq!(fs::read(&existing_asset).unwrap(), b"original mod asset");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn update_thumbnail_rejects_an_oversized_source_before_decode() {
    use crate::modules::settings::api::config::{ConfigService, GameConfig};
    use crate::platform::fs::guard::validate_path;

    let temp = TempDir::new().unwrap();
    let mods_root = temp.path().join("Mods");
    let mod_dir = mods_root.join("ModA");
    fs::create_dir_all(&mod_dir).unwrap();
    let source = temp.path().join("large.png");
    fs::write(&source, vec![0_u8; 10 * 1024 * 1024 + 1]).unwrap();

    let pool = crate::test_utils::init_test_db().await.pool;
    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "game-1".to_string(),
        name: "Test Game".to_string(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        instance_path: temp.path().to_path_buf(),
        mod_path: mods_root,
        ready_to_move_path: None,
        launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
        game_exe: Some(temp.path().join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    });
    config.save_settings(settings).unwrap();
    let target = validate_path(&config, "game-1", &mod_dir.to_string_lossy()).unwrap();

    let error = super::update_mod_thumbnail(&target, &source.to_string_lossy()).unwrap_err();
    assert!(error.to_string().contains("Image too large"));
}

#[test]
fn randomizer_includes_effectively_disabled_children() {
    assert!(super::is_randomizer_candidate(
        ItemStatus::Disabled,
        "DISABLED Hu Tao Galaxy"
    ));
    assert!(super::is_randomizer_candidate(
        ItemStatus::Disabled,
        "Hu Tao/DISABLED Galaxy"
    ));
    assert!(super::is_randomizer_candidate(
        ItemStatus::Disabled,
        "DISABLED Hu Tao/Galaxy"
    ));
    assert!(super::is_randomizer_candidate(
        ItemStatus::Enabled,
        "Hu Tao/DISABLED Galaxy"
    ));
}
