use std::fs;
use tempfile::TempDir;

#[tokio::test]
async fn test_detect_conflicts_in_folder_integration() {
    let dir = TempDir::new().unwrap();
    let mod_a = dir.path().join("ModA");
    let mod_b = dir.path().join("ModB");
    let mod_disabled = dir.path().join("DISABLED ModC");

    fs::create_dir(&mod_a).unwrap();
    fs::create_dir(&mod_b).unwrap();
    fs::create_dir(&mod_disabled).unwrap();

    // Conflict between ModA and ModB
    fs::write(
        mod_a.join("config.ini"),
        "[TextureOverrideBody]\nhash = abc12345\n",
    )
    .unwrap();
    fs::write(
        mod_b.join("config.ini"),
        "[TextureOverrideBody]\nhash = abc12345\n",
    )
    .unwrap();

    // ModC has same hash but is DISABLED, so should be ignored
    fs::write(
        mod_disabled.join("config.ini"),
        "[TextureOverrideBody]\nhash = abc12345\n",
    )
    .unwrap();

    let conflicts =
        crate::modules::workspace::application::scanner::conflict::detect::detect_conflicts_in_folder_service(dir.path())
            .unwrap();

    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].hash, "abc12345");
    assert_eq!(conflicts[0].mod_paths.len(), 2);
}

#[tokio::test]
async fn detect_conflicts_in_folder_rejects_unc_file_and_outside_root_paths() {
    let pool = crate::test_utils::init_test_db().await.pool;
    let config =
        crate::modules::settings::api::config::ConfigService::new_for_test_async(pool).await;

    assert!(
        crate::platform::fs::guard::validate_dir_in_configured_roots(
            &config,
            r"\\127.0.0.1\share\evil"
        )
        .is_err()
    );

    let dir = TempDir::new().unwrap();
    let txt_path = dir.path().join("notes.txt");
    fs::write(&txt_path, "abc").unwrap();
    assert!(
        crate::platform::fs::guard::validate_dir_in_configured_roots(
            &config,
            &txt_path.to_string_lossy()
        )
        .is_err()
    );
    assert!(
        crate::platform::fs::guard::validate_dir_in_configured_roots(
            &config,
            &dir.path().to_string_lossy()
        )
        .is_err()
    );
}
