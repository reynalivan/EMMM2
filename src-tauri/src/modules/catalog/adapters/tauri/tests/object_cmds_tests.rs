use super::*;
use crate::modules::catalog::domain::objects::{
    CreateObjectInput, ObjectFilter, UpdateObjectInput,
};
use crate::test_utils::{insert_test_mod, insert_test_object, TestModFixture, TestObjectFixture};
type CommandResult<T> = Result<T, crate::shared::errors::AppError>;
use sqlx::SqlitePool;
use std::fs;
use tempfile::TempDir;

async fn setup_test_db() -> (TempDir, SqlitePool, String) {
    let tmp = TempDir::new().unwrap();
    let pool = crate::test_utils::init_test_db().await.pool;

    let game_id = "test_game_1".to_string();
    let mods_path = tmp.path().join("Mods");
    fs::create_dir(&mods_path).unwrap();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: &game_id,
            name: "Test Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path.to_string_lossy()),
        },
    )
    .await
    .unwrap();

    (tmp, pool, game_id)
}

async fn reconcile_test_disk(pool: &SqlitePool, game_id: &str, mods_path: &std::path::Path) {
    crate::modules::reconciliation::api::disk_reconcile::reconcile::reconcile_disk_projection(
        crate::modules::reconciliation::api::disk_reconcile::reconcile::ReconcileDiskProjectionRequest {
            pool,
            game_id,
            mods_path,
            safe_mode_keywords: &[],
            reason: &crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::InternalMutation,
            changed_paths: &[],
            force_full: true,
            watcher_events: None,
            path_hints: &[],
            trusted_mutation_scope: false,
            progress_reporter: None,
            precomputed_discovery: None,
        },
    )
    .await
    .expect("disk projection");
}

#[tokio::test]
async fn missing_object_delete_fallback_never_adopts_late_folder() {
    let (tmp, pool, game_id) = setup_test_db().await;
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "missing-object",
            game_id: &game_id,
            name: "Late",
            folder_path: "Late",
            object_type: "Other",
        },
    )
    .await
    .unwrap();
    let prepared = crate::modules::catalog::application::objects::mutate::prepare_object_delete(
        &pool,
        "missing-object",
        true,
    )
    .await
    .unwrap();
    assert!(prepared.is_none());
    let late = tmp.path().join("Mods/Late");
    fs::create_dir(&late).unwrap();
    fs::write(late.join("user.txt"), "late user folder").unwrap();
    reconcile_test_disk(&pool, &game_id, &tmp.path().join("Mods")).await;

    assert_eq!(
        fs::read_to_string(late.join("user.txt")).unwrap(),
        "late user folder"
    );
}

#[tokio::test]
async fn test_get_objects_with_disabled_prefix() -> CommandResult<()> {
    let (tmp, pool, game_id) = setup_test_db().await;
    let mods_path = tmp.path().join("Mods");

    // Create a disabled folder in the mods directory
    let folder_name = "DISABLED MyFallbackMod";
    let mod_dir = mods_path.join(folder_name);
    fs::create_dir(&mod_dir).unwrap();

    // The physical folder exists; now also insert an object row in the DB
    // so that `get_objects_cmd_inner` (which queries the DB) can find it.
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "obj_disabled",
            game_id: &game_id,
            name: "MyFallbackMod",
            folder_path: folder_name,
            object_type: "Other",
        },
    )
    .await
    .unwrap();

    let filter = ObjectFilter {
        game_id: game_id.clone(),
        ..Default::default()
    };

    let objects = get_objects_cmd_inner(filter, &pool).await?.objects;

    // We expect the object to be indexed
    assert_eq!(objects.len(), 1, "Expected 1 object to be discovered");

    let obj = &objects[0];
    // The visual name should NOT contain the "DISABLED " prefix
    assert_eq!(
        obj.name, "MyFallbackMod",
        "Object name should have the prefix stripped"
    );
    assert_eq!(
        obj.folder_path, "DISABLED MyFallbackMod",
        "Folder path must reflect physical directory"
    );
    assert!(
        obj.is_object_disabled,
        "TC-10-xx: Object disabled state should be reflected correctly"
    );

    Ok(())
}

#[tokio::test]
async fn test_get_objects_returns_the_full_unfiltered_object_list() -> CommandResult<()> {
    let (_tmp, pool, game_id) = setup_test_db().await;

    // Insert an unsafe object manually into DB
    let obj_id = "test_unsafe_obj";
    let mods_path = _tmp.path().join("Mods");
    std::fs::create_dir_all(mods_path.join("NSFW_Mod_Folder")).unwrap();

    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: obj_id,
            game_id: &game_id,
            name: "NSFW_Mod",
            folder_path: "NSFW_Mod_Folder",
            object_type: "Character",
        },
    )
    .await
    .unwrap();

    let filter = ObjectFilter {
        game_id: game_id.clone(),
        ..Default::default()
    };
    let results_unfiltered = get_objects_cmd_inner(filter, &pool).await?.objects;
    assert_eq!(
        results_unfiltered.len(),
        1,
        "Safety classification is a frontend filter and must not hide objects"
    );

    Ok(())
}

#[tokio::test]
async fn test_create_object_cmd() -> CommandResult<()> {
    let (_tmp, pool, game_id) = setup_test_db().await;

    let payload = CreateObjectInput {
        status: None,
        game_id: game_id.clone(),
        name: "New Hero".to_string(),
        folder_path: Some("New Hero Folder".to_string()),
        object_type: "Weapon".to_string(),
        sub_category: None,
        metadata: Some(serde_json::json!({})),
        thumbnail: None,
        thumbnail_url: None,
        hash_db: None,
        custom_skins: None,
    };

    let obj_id_result =
        crate::modules::catalog::application::objects::mutate::create_object_cmd_inner(
            &pool, None, payload,
        )
        .await?;

    // Verify it exists in DB
    let filter = ObjectFilter {
        game_id: game_id.clone(),
        ..Default::default()
    };
    let objects = get_objects_cmd_inner(filter, &pool).await?.objects;
    assert_eq!(objects.len(), 1, "Created object must be retrievable");
    let result = &objects[0];

    assert_eq!(
        result.name, "New Hero",
        "TC-10-01: Object Name should match"
    );
    assert_eq!(
        result.object_type, "Weapon",
        "TC-10-01: Object type should match"
    );
    assert_eq!(
        result.id, obj_id_result,
        "TC-10-01: Returned ID must match the indexed ID"
    );

    Ok(())
}

#[tokio::test]
async fn test_update_object_cmd() -> CommandResult<()> {
    let (_tmp, pool, game_id) = setup_test_db().await;

    let obj_id = "test_obj_update";
    let mods_path = _tmp.path().join("Mods");
    std::fs::create_dir_all(mods_path.join("test_obj_folder")).unwrap();

    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: obj_id,
            game_id: &game_id,
            name: "OldName",
            folder_path: "test_obj_folder",
            object_type: "Other",
        },
    )
    .await
    .unwrap();

    let payload = UpdateObjectInput {
        name: Some("NewName".to_string()),
        object_type: Some("Character".to_string()),
        randomizer_mode: None,
        sub_category: None,
        metadata: Some(serde_json::json!({"test":true})),
        thumbnail_path: None,
        is_auto_sync: None,
        is_pinned: None,
        tags: Some(vec!["Pyro".to_string()]),
        hash_db: None,
        custom_skins: None,
    };

    crate::modules::catalog::application::objects::mutate::update_object(&pool, obj_id, &payload)
        .await?;

    let filter = ObjectFilter {
        game_id: game_id.clone(),
        ..Default::default()
    };
    let objects = get_objects_cmd_inner(filter, &pool).await?.objects;
    let updated = objects.into_iter().find(|o| o.id == obj_id).unwrap();

    assert_eq!(updated.name, "NewName", "TC-10-04: Name must be updated");
    assert_eq!(
        updated.object_type, "Character",
        "TC-10-04: Type must be updated"
    );

    Ok(())
}

#[tokio::test]
async fn test_delete_object_fk_constraints() -> CommandResult<()> {
    let (_tmp, pool, game_id) = setup_test_db().await;
    let mods_path = _tmp.path().join("Mods");

    // Create an empty object
    let empty_obj_id = "empty_obj";
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: empty_obj_id,
            game_id: &game_id,
            name: "Empty",
            folder_path: "Empty",
            object_type: "Character",
        },
    )
    .await
    .unwrap();

    // Create an object with mods inside it
    let full_obj_id = "full_obj";
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: full_obj_id,
            game_id: &game_id,
            name: "Full",
            folder_path: "Full",
            object_type: "Weapon",
        },
    )
    .await
    .unwrap();

    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod1",
            game_id: &game_id,
            object_id: Some(full_obj_id),
            actual_name: "ModName",
            folder_path: "Path",
            status: crate::modules::games::api::domain::models::ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Weapon"),
            mods_path: Some("C:\\Mods"),
        },
    )
    .await
    .unwrap();

    // Delete empty object (should succeed)
    let res_empty = crate::modules::catalog::application::objects::mutate::prepare_object_delete(
        &pool,
        empty_obj_id,
        false,
    )
    .await;
    assert!(
        res_empty.is_ok(),
        "TC-10-07: Empty object should be deleted successfully"
    );

    assert!(matches!(
        crate::modules::catalog::application::objects::mutate::prepare_object_delete(
            &pool,
            full_obj_id,
            false
        )
        .await,
        Err(AppError::ObjectHasMods(1))
    ));

    // Force permits reconciliation to remove the missing object and child rows.
    let res_full = crate::modules::catalog::application::objects::mutate::prepare_object_delete(
        &pool,
        full_obj_id,
        true,
    )
    .await;
    assert!(
        res_full.is_ok(),
        "Deleting object with mods should succeed via cascade delete"
    );
    reconcile_test_disk(&pool, &game_id, &mods_path).await;

    // Verify the mod row was also removed
    let mod_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mods WHERE object_id = ?")
        .bind(full_obj_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(mod_count, 0, "Child mods should be cascade-deleted");

    Ok(())
}

#[tokio::test]
async fn committed_object_mutation_stages_runtime_effects_when_finalization_fails(
) -> CommandResult<()> {
    let (_tmp, pool, game_id) = setup_test_db().await;
    let state =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        );
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "object-runtime-effects",
            game_id: &game_id,
            name: "Alice",
            folder_path: "Alice",
            object_type: "Other",
        },
    )
    .await?;

    crate::modules::catalog::application::objects::mutate::set_object_and_mods_category(
        &pool,
        &game_id,
        "object-runtime-effects",
        "Character",
    )
    .await?;

    let settlement =
        crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects_with(
            &state,
            &game_id,
            crate::modules::reconciliation::api::disk_reconcile::types::PendingRuntimeEffects {
                collections_dirty: true,
                overlay_refresh: true,
            },
            || async {
                Err(crate::shared::errors::AppError::Io(
                    "injected effect failure".to_string(),
                ))
            },
        )
        .await;

    let category: String =
        sqlx::query_scalar("SELECT object_type FROM objects WHERE id = 'object-runtime-effects'")
            .fetch_one(&pool)
            .await?;
    assert_eq!(category, "Character");
    assert_eq!(
        settlement.pending_runtime_effects,
        crate::modules::reconciliation::api::disk_reconcile::types::PendingRuntimeEffects {
            collections_dirty: true,
            overlay_refresh: true,
        }
    );
    assert!(settlement.warning.is_some());
    assert_eq!(settlement.effect_attempts, 2);
    assert_eq!(
        state.stage_runtime_effects(
            &game_id,
            crate::modules::reconciliation::api::disk_reconcile::types::PendingRuntimeEffects::default(),
        ),
        settlement.pending_runtime_effects,
        "the existing reconcile state retains the failed post-commit intent"
    );

    Ok(())
}

#[test]
fn object_command_results_distinguish_committed_mutation_from_sync_warning() {
    let warning = crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
        kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::ReconcileFailed,
        message: "projection pending".to_string(),
    };
    let created = CreateObjectResult {
        id: "object-1".to_string(),
        sync_warning: Some(warning.clone()),
    };
    let deleted =
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationResult {
            sync_warning: Some(warning),
        };

    assert_eq!(created.id, "object-1");
    assert!(created.sync_warning.is_some());
    assert!(deleted.sync_warning.is_some());
}

#[tokio::test]
async fn test_object_counts_use_terminal_preview_semantics() -> CommandResult<()> {
    let (tmp, pool, game_id) = setup_test_db().await;
    let mods_path = tmp.path().join("Mods");
    let object_folder = "Albedo";

    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "obj_terminal_counts",
            game_id: &game_id,
            name: "Albedo",
            folder_path: object_folder,
            object_type: "Character",
        },
    )
    .await
    .unwrap();

    let flat_dir = mods_path.join(object_folder).join("FlatSolo");
    fs::create_dir_all(&flat_dir).unwrap();
    fs::write(
        flat_dir.join("flat.ini"),
        "[TextureOverrideFlat]\nhash = 1234\n",
    )
    .unwrap();

    let modpack_dir = mods_path.join(object_folder).join("BigPack");
    fs::create_dir_all(&modpack_dir).unwrap();
    fs::write(
        modpack_dir.join("pack.ini"),
        "[TextureOverridePack]\nhash = 5678\n",
    )
    .unwrap();
    fs::write(modpack_dir.join("asset.dds"), "asset").unwrap();

    let variant_dir = mods_path.join(object_folder).join("SchoolVest");
    for child in ["1.school", "2.no_skirt", "3.no_shirt"] {
        let child_dir = variant_dir.join(child);
        fs::create_dir_all(&child_dir).unwrap();
        fs::write(
            child_dir.join("variant.ini"),
            format!("[TextureOverride{child}]\nhash = 9999\n"),
        )
        .unwrap();
    }
    fs::write(
        variant_dir.join("root.ini"),
        "[TextureOverrideRoot]\nhash = 4242\nfilename = 1.school/file.buf\n",
    )
    .unwrap();

    let disabled_container_dir = mods_path
        .join(object_folder)
        .join("DISABLED DisabledNest")
        .join("InnerLeaf");
    fs::create_dir_all(&disabled_container_dir).unwrap();
    fs::write(
        disabled_container_dir.join("inner.ini"),
        "[TextureOverrideInner]\nhash = 3131\n",
    )
    .unwrap();

    let container_only_dir = mods_path.join(object_folder).join("New folder");
    fs::create_dir_all(&container_only_dir).unwrap();

    let mods_root = mods_path.to_string_lossy().to_string();
    for fixture in [
        TestModFixture {
            id: "flat-row",
            game_id: &game_id,
            object_id: Some("obj_terminal_counts"),
            actual_name: "FlatSolo",
            folder_path: "Albedo/FlatSolo",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root),
        },
        TestModFixture {
            id: "pack-row",
            game_id: &game_id,
            object_id: Some("obj_terminal_counts"),
            actual_name: "BigPack",
            folder_path: "Albedo/BigPack",
            status: crate::modules::games::api::domain::models::ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root),
        },
        TestModFixture {
            id: "variant-root-row",
            game_id: &game_id,
            object_id: Some("obj_terminal_counts"),
            actual_name: "SchoolVest",
            folder_path: "Albedo/SchoolVest",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root),
        },
        TestModFixture {
            id: "variant-child-row",
            game_id: &game_id,
            object_id: Some("obj_terminal_counts"),
            actual_name: "1.school",
            folder_path: "Albedo/SchoolVest/1.school",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root),
        },
        TestModFixture {
            id: "disabled-container-row",
            game_id: &game_id,
            object_id: Some("obj_terminal_counts"),
            actual_name: "DISABLED DisabledNest",
            folder_path: "Albedo/DISABLED DisabledNest",
            status: crate::modules::games::api::domain::models::ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root),
        },
        TestModFixture {
            id: "disabled-child-row",
            game_id: &game_id,
            object_id: Some("obj_terminal_counts"),
            actual_name: "InnerLeaf",
            folder_path: "Albedo/DISABLED DisabledNest/InnerLeaf",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root),
        },
        TestModFixture {
            id: "container-only-row",
            game_id: &game_id,
            object_id: Some("obj_terminal_counts"),
            actual_name: "New folder",
            folder_path: "Albedo/New folder",
            status: crate::modules::games::api::domain::models::ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root),
        },
    ] {
        insert_test_mod(&pool, &fixture).await.unwrap();
    }

    let filter = ObjectFilter {
        game_id,
        ..Default::default()
    };
    let objects = get_objects_cmd_inner(filter, &pool).await?.objects;
    let object = objects
        .iter()
        .find(|entry| entry.id == "obj_terminal_counts")
        .expect("object to be present");

    assert_eq!(
        object.mod_count, 4,
        "Total count should collapse variant/modpack roots and ignore pure container rows"
    );
    assert_eq!(
        object.enabled_count, 2,
        "Enabled count should exclude disabled-container descendants from active impact"
    );

    Ok(())
}

#[tokio::test]
async fn available_update_count_and_has_updates_only_honor_safe_mode() -> Result<(), AppError> {
    let (_tmp, pool, game_id) = setup_test_db().await;
    let mods_path_str = crate::modules::games::api::sqlite::game::get_mod_path(&pool, &game_id)
        .await?
        .expect("seeded game mods_path");
    let mods_path = std::path::PathBuf::from(&mods_path_str);

    for (id, name, folder) in [
        ("obj_safe_upd", "SafeChar", "SafeChar"),
        ("obj_unsafe_upd", "UnsafeChar", "UnsafeChar"),
        ("obj_no_upd", "NoUpdateChar", "NoUpdateChar"),
    ] {
        fs::create_dir_all(mods_path.join(folder)).unwrap();
        insert_test_object(
            &pool,
            &TestObjectFixture {
                id,
                game_id: &game_id,
                name,
                folder_path: folder,
                object_type: "Character",
            },
        )
        .await
        .unwrap();
    }

    for (mod_id, obj_id, folder, is_safe) in [
        ("m_safe_avail", "obj_safe_upd", "SafeChar/ModA", true),
        ("m_unsafe_avail", "obj_unsafe_upd", "UnsafeChar/ModB", false),
        ("m_dismissed", "obj_no_upd", "NoUpdateChar/ModC", true),
    ] {
        fs::create_dir_all(mods_path.join(folder)).unwrap();
        insert_test_mod(
            &pool,
            &TestModFixture {
                id: mod_id,
                game_id: &game_id,
                object_id: Some(obj_id),
                actual_name: mod_id,
                folder_path: folder,
                status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                is_safe,
                object_type: Some("Character"),
                mods_path: Some(mods_path.to_str().unwrap()),
            },
        )
        .await
        .unwrap();
    }

    // Mark explicit safety_source so Safe Mode recognizes verified safe mod vs unsafe mod
    sqlx::query("UPDATE mods SET safety_source = 'manual' WHERE id IN ('m_safe_avail', 'm_unsafe_avail', 'm_dismissed')")
        .execute(&pool)
        .await
        .unwrap();

    for (mod_id, status) in [
        ("m_safe_avail", "available"),
        ("m_unsafe_avail", "available"),
        ("m_dismissed", "dismissed"),
    ] {
        sqlx::query(
            "INSERT INTO mod_update_checks (mod_id, game_id, gb_item_id, status, last_checked_at) VALUES (?, ?, 100, ?, '2026-12-18T00:00:00Z')",
        )
        .bind(mod_id)
        .bind(&game_id)
        .bind(status)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Unfiltered in normal mode shows update counts on both obj_safe_upd and obj_unsafe_upd.
    let all_normal = get_objects_cmd_inner_for_mode(
        ObjectFilter {
            game_id: game_id.clone(),
            ..Default::default()
        },
        &pool,
        false,
    )
    .await?
    .objects;
    assert_eq!(
        all_normal
            .iter()
            .find(|o| o.id == "obj_safe_upd")
            .unwrap()
            .available_update_count,
        1
    );
    assert_eq!(
        all_normal
            .iter()
            .find(|o| o.id == "obj_unsafe_upd")
            .unwrap()
            .available_update_count,
        1
    );
    assert_eq!(
        all_normal
            .iter()
            .find(|o| o.id == "obj_no_upd")
            .unwrap()
            .available_update_count,
        0
    );

    // has_updates_only in normal mode keeps both available update objects.
    let updates_normal = get_objects_cmd_inner_for_mode(
        ObjectFilter {
            game_id: game_id.clone(),
            has_updates_only: Some(true),
            ..Default::default()
        },
        &pool,
        false,
    )
    .await?
    .objects;
    let normal_ids: Vec<&str> = updates_normal.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(normal_ids, vec!["obj_safe_upd", "obj_unsafe_upd"]);

    // has_updates_only in Safe Mode masks unsafe update counts and returns only safe-verified updates.
    let updates_safe = get_objects_cmd_inner_for_mode(
        ObjectFilter {
            game_id,
            has_updates_only: Some(true),
            ..Default::default()
        },
        &pool,
        true,
    )
    .await?
    .objects;
    assert_eq!(updates_safe.len(), 1);
    assert_eq!(updates_safe[0].id, "obj_safe_upd");
    assert_eq!(updates_safe[0].available_update_count, 1);

    Ok(())
}
