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
async fn detect_conflicts_cmd_rejects_unc_non_ini_and_out_of_root_paths() {
    use super::super::scanner_conflict_cmds::validate_conflict_ini_path;
    let pool = crate::test_utils::init_test_db().await.pool;
    let config =
        crate::modules::settings::application::config::ConfigService::new_for_test_async(pool)
            .await;

    let unc_err = validate_conflict_ini_path(&config, r"\\127.0.0.1\share\evil.ini").unwrap_err();
    assert!(unc_err.to_string().contains("Network and device paths"));

    let dir = TempDir::new().unwrap();
    let txt_path = dir.path().join("notes.txt");
    fs::write(&txt_path, "abc").unwrap();
    let ext_err = validate_conflict_ini_path(&config, &txt_path.to_string_lossy()).unwrap_err();
    assert!(ext_err.to_string().contains(".ini"));

    let outside_ini = dir.path().join("outside.ini");
    fs::write(&outside_ini, "[Section]\nhash = 123\n").unwrap();
    assert!(validate_conflict_ini_path(&config, &outside_ini.to_string_lossy()).is_err());
}
