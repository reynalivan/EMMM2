use tempfile::tempdir;

#[tokio::test]
async fn trash_move_quarantine_and_rollback_restores_mod_folder() {
    let dir = tempdir().unwrap();
    let mods_root = dir.path().join("Mods");
    let mod_folder = mods_root.join("CharacterA").join("CoolMod");
    std::fs::create_dir_all(&mod_folder).unwrap();
    std::fs::write(mod_folder.join("mod.ini"), "[TextureOverride]\n").unwrap();

    let prepared = super::trash::prepare_trash_move(&mod_folder).unwrap();
    let watcher_state = crate::modules::workspace::api::scanner::watcher::WatcherState::new();

    prepared.execute(&watcher_state).unwrap();
    assert!(!mod_folder.exists());
    assert!(prepared.quarantine().exists());

    prepared.rollback_with_retry(&watcher_state).await.unwrap();
    assert!(mod_folder.exists());
    assert!(!prepared.quarantine().exists());
}

#[test]
fn is_cleanable_empty_folder_detects_sidecar_only_and_rejects_ini_mod() {
    use crate::modules::library::application::mods::core_ops::is_cleanable_empty_folder;

    let dir = tempdir().unwrap();
    let mods_root = dir.path().join("Mods");
    let empty_dir = mods_root.join("CharA").join("SidecarOnly");
    let active_dir = mods_root.join("CharA").join("HasIni");
    std::fs::create_dir_all(&empty_dir).unwrap();
    std::fs::create_dir_all(&active_dir).unwrap();
    std::fs::write(empty_dir.join("info.json"), "{}").unwrap();
    std::fs::write(active_dir.join("mod.ini"), "[TextureOverride]\n").unwrap();

    assert!(is_cleanable_empty_folder(&empty_dir, &mods_root).unwrap());
    assert!(!is_cleanable_empty_folder(&active_dir, &mods_root).unwrap());
    assert!(!is_cleanable_empty_folder(&mods_root, &mods_root).unwrap());
}
