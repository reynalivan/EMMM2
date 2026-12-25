use super::*;
use crate::modules::collections::application::collection::{
    relink_mod_references, replace_collection_mod_member, set_collection_locked,
};

#[tokio::test]
async fn locked_collection_rejects_rename_replace_member_replace_current_and_delete() {
    let ctx = init_test_db().await;
    let pool = ctx.pool;
    let mods_root = tempfile::tempdir().expect("tempdir");
    let root_str = mods_root.path().to_string_lossy().to_string();
    seed_game(&pool, "game-1", Some(&root_str)).await;
    seed_ainoz_object(&pool, "object-1", "game-1").await;
    create_flat_mod_folder(mods_root.path(), "AINOZ/Alpha");
    create_flat_mod_folder(mods_root.path(), "AINOZ/Beta");
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod-alpha",
            game_id: "game-1",
            object_id: Some("object-1"),
            actual_name: "Alpha",
            folder_path: "AINOZ/Alpha",
            status: ItemStatus::Enabled,
            is_safe: true,
            mods_path: Some(&root_str),
            object_type: Some("Character"),
        },
    )
    .await
    .expect("insert alpha");
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod-beta",
            game_id: "game-1",
            object_id: Some("object-1"),
            actual_name: "Beta",
            folder_path: "AINOZ/Beta",
            status: ItemStatus::Disabled,
            is_safe: true,
            mods_path: Some(&root_str),
            object_type: Some("Character"),
        },
    )
    .await
    .expect("insert beta");

    let created = create_collection(
        &pool,
        CreateCollectionInput {
            game_id: "game-1".to_string(),
            name: "Pinned Loadout".to_string(),
            save_mode: Some(CreateCollectionMode::SaveCurrentState),
            source_collection_id: None,
        },
    )
    .await
    .expect("create collection");
    assert!(!created.is_locked);

    let locked = set_collection_locked(&pool, "game-1", &created.id, true)
        .await
        .expect("lock collection");
    assert!(locked.is_locked);

    assert!(update_collection(
        &pool,
        UpdateCollectionInput {
            id: created.id.clone(),
            game_id: "game-1".to_string(),
            name: Some("Renamed".to_string()),
            sync_ini_preferences: None,
            swaplock_mode: None,
        },
    )
    .await
    .is_err());
    assert!(
        replace_collection_with_current_state(&pool, "game-1", &created.id)
            .await
            .is_err()
    );
    assert!(
        replace_collection_mod_member(&pool, "game-1", &created.id, "AINOZ/Alpha", "mod-beta",)
            .await
            .is_err()
    );
    assert!(delete_collection(&pool, "game-1", &created.id)
        .await
        .is_err());

    let unlocked = set_collection_locked(&pool, "game-1", &created.id, false)
        .await
        .expect("unlock collection");
    assert!(!unlocked.is_locked);
    update_collection(
        &pool,
        UpdateCollectionInput {
            id: created.id.clone(),
            game_id: "game-1".to_string(),
            name: Some("Renamed".to_string()),
            sync_ini_preferences: None,
            swaplock_mode: None,
        },
    )
    .await
    .expect("rename after unlock");
    replace_collection_mod_member(&pool, "game-1", &created.id, "AINOZ/Alpha", "mod-beta")
        .await
        .expect("replace member after unlock");
    let mods = collection::get_mods(&pool, &created.id)
        .await
        .expect("get mods");
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].mod_id.as_deref(), Some("mod-beta"));
    assert_eq!(mods[0].mod_path, "AINOZ/Beta");
}

#[tokio::test]
async fn relink_mod_references_updates_unlocked_collections_and_skips_locked() {
    let ctx = init_test_db().await;
    let pool = ctx.pool;
    let mods_root = tempfile::tempdir().expect("tempdir");
    let root_str = mods_root.path().to_string_lossy().to_string();
    seed_game(&pool, "game-1", Some(&root_str)).await;
    seed_ainoz_object(&pool, "object-1", "game-1").await;
    create_flat_mod_folder(mods_root.path(), "AINOZ/OldMod");
    create_flat_mod_folder(mods_root.path(), "AINOZ/NewMod");
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod-old",
            game_id: "game-1",
            object_id: Some("object-1"),
            actual_name: "OldMod",
            folder_path: "AINOZ/OldMod",
            status: ItemStatus::Enabled,
            is_safe: true,
            mods_path: Some(&root_str),
            object_type: Some("Character"),
        },
    )
    .await
    .expect("insert old");
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod-new",
            game_id: "game-1",
            object_id: Some("object-1"),
            actual_name: "NewMod",
            folder_path: "AINOZ/NewMod",
            status: ItemStatus::Disabled,
            is_safe: true,
            mods_path: Some(&root_str),
            object_type: Some("Character"),
        },
    )
    .await
    .expect("insert new");

    let unlocked = create_collection(
        &pool,
        CreateCollectionInput {
            game_id: "game-1".to_string(),
            name: "Unlocked".to_string(),
            save_mode: Some(CreateCollectionMode::SaveCurrentState),
            source_collection_id: None,
        },
    )
    .await
    .expect("create unlocked");
    let locked = create_collection(
        &pool,
        CreateCollectionInput {
            game_id: "game-1".to_string(),
            name: "Locked".to_string(),
            save_mode: Some(CreateCollectionMode::SaveCurrentState),
            source_collection_id: None,
        },
    )
    .await
    .expect("create locked");
    set_collection_locked(&pool, "game-1", &locked.id, true)
        .await
        .expect("lock");

    let impact = relink_mod_references(
        &pool,
        "game-1",
        "mod-old",
        "mod-new",
        "AINOZ/NewMod",
        Some("object-1"),
    )
    .await
    .expect("relink");
    assert_eq!(impact.affected_collection_count, 1);

    let unlocked_mods = collection::get_mods(&pool, &unlocked.id)
        .await
        .expect("unlocked mods");
    assert_eq!(unlocked_mods[0].mod_id.as_deref(), Some("mod-new"));
    assert_eq!(unlocked_mods[0].mod_path, "AINOZ/NewMod");

    let locked_mods = collection::get_mods(&pool, &locked.id)
        .await
        .expect("locked mods");
    assert_eq!(locked_mods[0].mod_id.as_deref(), Some("mod-old"));
    assert_eq!(locked_mods[0].mod_path, "AINOZ/OldMod");
}

#[tokio::test]
async fn cross_object_replace_inserts_object_resets_preview_and_lock_rejects_sync_ini() {
    let ctx = init_test_db().await;
    let pool = ctx.pool;
    let mods_root = tempfile::tempdir().expect("tempdir");
    let root_str = mods_root.path().to_string_lossy().to_string();
    seed_game(&pool, "game-1", Some(&root_str)).await;
    seed_ainoz_object(&pool, "object-1", "game-1").await;
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "object-2",
            game_id: "game-1",
            name: "OTHER",
            folder_path: "OTHER",
            object_type: "Character",
        },
    )
    .await
    .expect("insert object-2");
    create_flat_mod_folder(mods_root.path(), "AINOZ/OldMod");
    create_flat_mod_folder(mods_root.path(), "OTHER/NewMod");
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod-old",
            game_id: "game-1",
            object_id: Some("object-1"),
            actual_name: "OldMod",
            folder_path: "AINOZ/OldMod",
            status: ItemStatus::Enabled,
            is_safe: true,
            mods_path: Some(&root_str),
            object_type: Some("Character"),
        },
    )
    .await
    .expect("insert old");
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod-other",
            game_id: "game-1",
            object_id: Some("object-2"),
            actual_name: "NewMod",
            folder_path: "OTHER/NewMod",
            status: ItemStatus::Disabled,
            is_safe: true,
            mods_path: Some(&root_str),
            object_type: Some("Character"),
        },
    )
    .await
    .expect("insert other");

    let created = create_collection(
        &pool,
        CreateCollectionInput {
            game_id: "game-1".to_string(),
            name: "CrossObject".to_string(),
            save_mode: Some(CreateCollectionMode::SaveCurrentState),
            source_collection_id: None,
        },
    )
    .await
    .expect("create");

    replace_collection_mod_member(&pool, "game-1", &created.id, "AINOZ/OldMod", "mod-other")
        .await
        .expect("cross-object replace");

    let mods = collection::get_mods(&pool, &created.id)
        .await
        .expect("mods");
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].object_id, "object-2");
    assert_eq!(mods[0].preview_path, None);
    assert_eq!(mods[0].node_type.as_deref(), Some("FlatModRoot"));

    let obj_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM collection_objects WHERE collection_id = ? AND object_id = ?",
    )
    .bind(&created.id)
    .bind("object-2")
    .fetch_one(&pool)
    .await
    .expect("collection_objects count");
    assert_eq!(obj_count, 1);

    set_collection_locked(&pool, "game-1", &created.id, true)
        .await
        .expect("lock");
    assert!(update_collection(
        &pool,
        UpdateCollectionInput {
            id: created.id.clone(),
            game_id: "game-1".to_string(),
            name: None,
            sync_ini_preferences: Some(true),
            swaplock_mode: None,
        },
    )
    .await
    .is_err());
}
