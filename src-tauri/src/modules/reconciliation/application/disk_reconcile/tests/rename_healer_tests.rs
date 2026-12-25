use super::*;
use std::path::PathBuf;

use crate::modules::games::api::domain::models::{GameType, ItemStatus};
use crate::test_utils::{
    init_test_db, insert_test_game, insert_test_mod, insert_test_object, TestGameFixture,
    TestModFixture, TestObjectFixture,
};

async fn seed_game_object_mod(
    pool: &sqlx::SqlitePool,
    mods_path: &Path,
    mod_folder_path: &str,
) -> String {
    let mods_path_string = mods_path.to_string_lossy().to_string();
    insert_test_game(
        pool,
        &TestGameFixture {
            id: "game-1",
            name: "Game",
            game_type: GameType::Gimi,
            path: mods_path.parent().unwrap().to_string_lossy().as_ref(),
            mods_path: Some(&mods_path_string),
        },
    )
    .await
    .expect("game seed");
    insert_test_object(
        pool,
        &TestObjectFixture {
            id: "obj-alice",
            game_id: "game-1",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .expect("object seed");
    insert_test_mod(
        pool,
        &TestModFixture {
            id: "mod-old",
            game_id: "game-1",
            object_id: Some("obj-alice"),
            actual_name: "Old Mod",
            folder_path: mod_folder_path,
            status: ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_path_string),
        },
    )
    .await
    .expect("mod seed");
    let source = mods_path.join(mod_folder_path);
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("mod.ini"),
        "[TextureOverrideAlice]\nhash = abc\n",
    )
    .unwrap();
    sqlx::query("UPDATE mods SET filesystem_identity = ? WHERE id = 'mod-old'")
        .bind(crate::platform::fs::file_utils::filesystem_identity(
            &source,
        ))
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE objects SET filesystem_identity = ? WHERE id = 'obj-alice'")
        .bind(crate::platform::fs::file_utils::filesystem_identity(
            &mods_path.join("Alice"),
        ))
        .execute(pool)
        .await
        .unwrap();
    mods_path_string
}

struct HealerRun {
    path_updates: Vec<DiskReconcilePathUpdate>,
}

async fn run_healer(
    pool: &sqlx::SqlitePool,
    mods_path: &Path,
    events: &[ModWatchEvent],
) -> HealerRun {
    let mut path_updates = Vec::new();
    let mut impact = CollectionReferenceImpact::default();
    let mut change_summary = ChangeSummaryBuilder::default();

    let mut tx = pool.begin().await.expect("tx begin");
    let empty_protected = std::collections::HashSet::new();
    apply_watcher_rename_hints(WatcherRenameHintsApplyRequest {
        conn: &mut tx,
        game_id: "game-1",
        mods_path,
        safe_mode_keywords: &[],
        watcher_events: events,
        protected_object_keys: &empty_protected,
        protected_mod_keys: &empty_protected,
        path_updates: &mut path_updates,
        collection_reference_impact: &mut impact,
        change_summary: &mut change_summary,
    })
    .await
    .expect("healer should succeed");
    tx.commit().await.expect("tx commit");

    HealerRun { path_updates }
}

#[tokio::test]
async fn mod_rename_hint_rewrites_row_identity_and_path() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Old Mod").await;
    std::fs::rename(
        mods_path.join("Alice/Old Mod"),
        mods_path.join("Alice/New Mod"),
    )
    .unwrap();

    let events = vec![ModWatchEvent::Renamed {
        from: mods_path
            .join("Alice")
            .join("Old Mod")
            .to_string_lossy()
            .to_string(),
        to: mods_path
            .join("Alice")
            .join("New Mod")
            .to_string_lossy()
            .to_string(),
    }];
    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    let expected_rel = PathBuf::from("Alice")
        .join("New Mod")
        .to_string_lossy()
        .to_string();
    let mod_row: (String, String, String, Option<String>, i64) = sqlx::query_as(
        "SELECT id, folder_path, actual_name, object_id, status FROM mods WHERE game_id = ?",
    )
    .bind("game-1")
    .fetch_one(&ctx.pool)
    .await
    .expect("mod row");
    assert_eq!(mod_row.0, generate_stable_id("game-1", &expected_rel));
    assert_eq!(mod_row.1, expected_rel);
    assert_eq!(mod_row.2, "New Mod");
    assert_eq!(mod_row.3.as_deref(), Some("obj-alice"));
    assert_eq!(mod_row.4, ItemStatus::Enabled as i64);

    assert_eq!(run.path_updates.len(), 1);
    assert_eq!(run.path_updates[0].kind, DiskReconcilePathKind::Mod);
    assert_eq!(run.path_updates[0].to, expected_rel);
}

#[tokio::test]
async fn nested_mod_rename_hint_rewrites_row_identity_at_any_depth() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let new_path = mods_path.join("Alice").join("Variants").join("New Mod");
    let old_path = mods_path.join("Alice/Variants/Old Mod");
    std::fs::create_dir_all(&old_path).expect("nested source");
    std::fs::write(
        old_path.join("mod.ini"),
        "[TextureOverrideAlice]\nhash = abc\n",
    )
    .expect("nested ini");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Variants/Old Mod").await;
    std::fs::rename(&old_path, &new_path).unwrap();

    let events = vec![ModWatchEvent::Renamed {
        from: mods_path
            .join("Alice")
            .join("Variants")
            .join("Old Mod")
            .to_string_lossy()
            .to_string(),
        to: new_path.to_string_lossy().to_string(),
    }];
    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    let expected_rel = PathBuf::from("Alice")
        .join("Variants")
        .join("New Mod")
        .to_string_lossy()
        .to_string();
    let mod_row: (String, String, String) =
        sqlx::query_as("SELECT id, folder_path, actual_name FROM mods WHERE game_id = ?")
            .bind("game-1")
            .fetch_one(&ctx.pool)
            .await
            .expect("nested mod row");

    assert_eq!(mod_row.0, generate_stable_id("game-1", &expected_rel));
    assert_eq!(mod_row.1, expected_rel);
    assert_eq!(mod_row.2, "New Mod");
    assert_eq!(run.path_updates.len(), 1);
    assert_eq!(run.path_updates[0].kind, DiskReconcilePathKind::Mod);
    assert_eq!(run.path_updates[0].to, expected_rel);
}

#[tokio::test]
async fn container_rename_hint_rewrites_every_terminal_child_by_suffix() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let new_path = mods_path.join("Alice").join("Looks").join("Blue");
    let old_path = mods_path.join("Alice/Variants/Blue");
    std::fs::create_dir_all(&old_path).expect("container source");
    std::fs::write(
        old_path.join("mod.ini"),
        "[TextureOverrideAlice]\nhash = abc\n",
    )
    .expect("terminal ini");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Variants/Blue").await;
    std::fs::rename(mods_path.join("Alice/Variants"), new_path.parent().unwrap()).unwrap();

    let events = vec![ModWatchEvent::Renamed {
        from: mods_path
            .join("Alice")
            .join("Variants")
            .to_string_lossy()
            .to_string(),
        to: mods_path
            .join("Alice")
            .join("Looks")
            .to_string_lossy()
            .to_string(),
    }];
    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    let expected_rel = PathBuf::from("Alice")
        .join("Looks")
        .join("Blue")
        .to_string_lossy()
        .to_string();
    let mod_row: (String, String) =
        sqlx::query_as("SELECT id, folder_path FROM mods WHERE game_id = ?")
            .bind("game-1")
            .fetch_one(&ctx.pool)
            .await
            .expect("container child row");

    assert_eq!(mod_row.0, generate_stable_id("game-1", &expected_rel));
    assert_eq!(mod_row.1, expected_rel);
    assert_eq!(run.path_updates.len(), 1);
    assert_eq!(run.path_updates[0].from, "Alice/Variants/Blue");
    assert_eq!(run.path_updates[0].to, expected_rel);
}

#[tokio::test]
async fn object_rename_hint_updates_object_status_and_child_mod_paths() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Blue").await;

    std::fs::rename(mods_path.join("Alice"), mods_path.join("DISABLED Alice")).unwrap();

    let events = vec![ModWatchEvent::Renamed {
        from: mods_path.join("Alice").to_string_lossy().to_string(),
        to: mods_path
            .join("DISABLED Alice")
            .to_string_lossy()
            .to_string(),
    }];
    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    let object_row: (String, i64) =
        sqlx::query_as("SELECT folder_path, status FROM objects WHERE game_id = ?")
            .bind("game-1")
            .fetch_one(&ctx.pool)
            .await
            .expect("object row");
    assert_eq!(object_row.0, "DISABLED Alice");
    assert_eq!(object_row.1, ItemStatus::Disabled as i64);

    let mod_folder_path: String =
        sqlx::query_scalar("SELECT folder_path FROM mods WHERE game_id = ?")
            .bind("game-1")
            .fetch_one(&ctx.pool)
            .await
            .expect("mod row");
    assert_eq!(
        Path::new(&mod_folder_path),
        Path::new("DISABLED Alice/Blue")
    );

    assert_eq!(run.path_updates.len(), 1);
    assert_eq!(run.path_updates[0].kind, DiskReconcilePathKind::Object);
    assert_eq!(run.path_updates[0].from, "Alice");
    assert_eq!(run.path_updates[0].to, "DISABLED Alice");
}

#[tokio::test]
async fn parent_and_child_hints_apply_parent_once_without_duplicate_object() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let destination = mods_path.join("Alicia").join("Blue");
    let source = mods_path.join("Alice/Blue");
    std::fs::create_dir_all(&source).expect("source");
    std::fs::write(
        source.join("mod.ini"),
        "[TextureOverrideAlice]\nhash = abc\n",
    )
    .expect("ini");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Blue").await;
    std::fs::rename(mods_path.join("Alice"), mods_path.join("Alicia")).unwrap();
    let events = vec![
        ModWatchEvent::Renamed {
            from: mods_path.join("Alice").to_string_lossy().to_string(),
            to: mods_path.join("Alicia").to_string_lossy().to_string(),
        },
        ModWatchEvent::Renamed {
            from: mods_path
                .join("Alice")
                .join("Blue")
                .to_string_lossy()
                .to_string(),
            to: destination.to_string_lossy().to_string(),
        },
    ];

    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    let objects: Vec<String> =
        sqlx::query_scalar("SELECT folder_path FROM objects WHERE game_id = 'game-1'")
            .fetch_all(&ctx.pool)
            .await
            .expect("objects");
    let mods: Vec<String> =
        sqlx::query_scalar("SELECT folder_path FROM mods WHERE game_id = 'game-1'")
            .fetch_all(&ctx.pool)
            .await
            .expect("mods");
    assert_eq!(objects, vec!["Alicia"]);
    assert_eq!(
        mods.into_iter().map(PathBuf::from).collect::<Vec<_>>(),
        vec![PathBuf::from("Alicia/Blue")]
    );
    assert_eq!(run.path_updates.len(), 1);
    assert_eq!(run.path_updates[0].kind, DiskReconcilePathKind::Object);
}

#[tokio::test]
async fn events_without_rename_hints_are_a_no_op() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Blue").await;

    let outside_root = temp.path().join("Elsewhere");
    let events = vec![
        ModWatchEvent::Created(
            mods_path
                .join("Alice")
                .join("Fresh")
                .to_string_lossy()
                .to_string(),
        ),
        // Rename outside the mods root must be ignored.
        ModWatchEvent::Renamed {
            from: outside_root.join("Alice").to_string_lossy().to_string(),
            to: outside_root.join("Bob").to_string_lossy().to_string(),
        },
    ];
    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    assert!(run.path_updates.is_empty());
    let mod_folder_path: String =
        sqlx::query_scalar("SELECT folder_path FROM mods WHERE game_id = ?")
            .bind("game-1")
            .fetch_one(&ctx.pool)
            .await
            .expect("mod row");
    assert_eq!(mod_folder_path, "Alice/Blue");
}

#[tokio::test]
async fn explicit_rename_resolution_heals_missing_identity_and_backfills_identity() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Old Mod").await;
    sqlx::query(
        "UPDATE mods SET filesystem_identity = NULL, is_safe = 0, safety_source = 'manual' WHERE id = 'mod-old'",
    )
    .execute(&ctx.pool)
    .await
    .unwrap();

    std::fs::rename(
        mods_path.join("Alice/Old Mod"),
        mods_path.join("Alice/Confirmed Mod"),
    )
    .unwrap();

    let events = vec![ModWatchEvent::RenameResolution {
        group_id: "group-1".to_string(),
        from: Some(
            mods_path
                .join("Alice/Old Mod")
                .to_string_lossy()
                .to_string(),
        ),
        to: Some(
            mods_path
                .join("Alice/Confirmed Mod")
                .to_string_lossy()
                .to_string(),
        ),
        apply_as_rename: true,
    }];
    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    assert_eq!(run.path_updates.len(), 1);
    let row: (String, i64, Option<String>) = sqlx::query_as(
        "SELECT folder_path, is_safe, filesystem_identity FROM mods WHERE game_id = 'game-1'",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(PathBuf::from(row.0), PathBuf::from("Alice/Confirmed Mod"));
    assert_eq!(
        row.1, 0,
        "is_safe must be preserved on explicit rename heal"
    );
    assert!(row.2.is_some(), "filesystem_identity must be backfilled");
}

#[tokio::test]
async fn simultaneous_parent_object_and_child_mod_rename_heals_both() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_object_mod(&ctx.pool, &mods_path, "Alice/Old Mod").await;

    std::fs::rename(mods_path.join("Alice"), mods_path.join("Bob")).unwrap();
    std::fs::rename(mods_path.join("Bob/Old Mod"), mods_path.join("Bob/New Mod")).unwrap();

    let events = vec![
        ModWatchEvent::Renamed {
            from: mods_path.join("Alice").to_string_lossy().to_string(),
            to: mods_path.join("Bob").to_string_lossy().to_string(),
        },
        ModWatchEvent::Renamed {
            from: mods_path
                .join("Alice/Old Mod")
                .to_string_lossy()
                .to_string(),
            to: mods_path.join("Bob/New Mod").to_string_lossy().to_string(),
        },
    ];
    let run = run_healer(&ctx.pool, &mods_path, &events).await;

    assert!(!run.path_updates.is_empty());
    let mod_folder: String =
        sqlx::query_scalar("SELECT folder_path FROM mods WHERE game_id = 'game-1'")
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
    assert_eq!(PathBuf::from(mod_folder), PathBuf::from("Bob/New Mod"));
}
