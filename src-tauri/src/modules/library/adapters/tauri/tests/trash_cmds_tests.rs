use tempfile::tempdir;

#[tokio::test]
async fn trash_move_quarantine_and_rollback_restores_mod_folder() {
    let dir = tempdir().unwrap();
    let mods_root = dir.path().join("Mods");
    let mod_folder = mods_root.join("CharacterA").join("CoolMod");
    std::fs::create_dir_all(&mod_folder).unwrap();
    std::fs::write(mod_folder.join("mod.ini"), "[TextureOverride]\n").unwrap();

    let prepared = super::trash::prepare_trash_move(&mod_folder).unwrap();
    let watcher_state =
        crate::modules::workspace::application::scanner::watcher::WatcherState::new();

    prepared.execute(&watcher_state).unwrap();
    assert!(!mod_folder.exists());
    assert!(prepared.quarantine().exists());

    prepared.rollback_with_retry(&watcher_state).await.unwrap();
    assert!(mod_folder.exists());
    assert!(!prepared.quarantine().exists());
}
