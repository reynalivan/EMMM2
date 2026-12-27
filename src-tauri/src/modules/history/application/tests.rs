use std::fs;

use tempfile::tempdir;

use crate::modules::games::api::domain::models::GameType;
use crate::modules::games::api::sqlite::game::{upsert_game, GameRow};
use crate::modules::history::adapters::sqlite as repo;
use crate::modules::history::application::{checkpoints, hardlink_undo, ini_diff};
use crate::modules::history::domain::{
    ActionHistoryFilter, HistoryCategory, HistoryStatus, NewHistoryRecord, NewHistoryStep,
};
use crate::test_utils::init_test_db;

async fn seed_game(pool: &sqlx::SqlitePool, id: &str, mods_path: &str) {
    upsert_game(
        pool,
        &GameRow {
            id: id.to_string(),
            game_type: GameType::Gimi,
            name: "Genshin".to_string(),
            path: mods_path.to_string(),
            mods_path: Some(mods_path.to_string()),
            ready_to_move_path: None,
            game_exe: None,
            launcher_path: None,
            loader_exe: None,
            launch_mode: "direct".to_string(),
            xxmi_launcher_exe: None,
            launch_args: None,
            pre_launch_json: None,
            standalone_launch_target: "direct_exe".to_string(),
            official_launcher_exe: None,
        },
    )
    .await
    .expect("seed game");
}

#[tokio::test]
async fn coalesces_rapid_toggle_round_trip_to_superseded() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;

    let first_id = repo::insert_history_record(
        &db.pool,
        NewHistoryRecord {
            game_id: "g1".to_string(),
            category: HistoryCategory::Toggle,
            action_kind: "workspace-switch".to_string(),
            summary_text: "Disabled ModA".to_string(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::Undoable,
            can_undo: true,
            checkpoint_id: None,
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: "{}".to_string(),
            steps: vec![NewHistoryStep {
                sequence: 0,
                step_kind: "toggle_prefix".to_string(),
                target_scope: "mod".to_string(),
                old_path: Some("E:/Mods/Char/ModA".to_string()),
                new_path: Some("E:/Mods/Char/DISABLED ModA".to_string()),
                quarantine_path: None,
                expected_identity: Some("vol:1".to_string()),
                before_json: None,
                after_json: None,
            }],
        },
    )
    .await
    .expect("insert first toggle");

    let second_id = repo::insert_history_record(
        &db.pool,
        NewHistoryRecord {
            game_id: "g1".to_string(),
            category: HistoryCategory::Toggle,
            action_kind: "workspace-switch".to_string(),
            summary_text: "Enabled ModA".to_string(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::Undoable,
            can_undo: true,
            checkpoint_id: None,
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: "{}".to_string(),
            steps: vec![NewHistoryStep {
                sequence: 0,
                step_kind: "toggle_prefix".to_string(),
                target_scope: "mod".to_string(),
                old_path: Some("E:/Mods/Char/DISABLED ModA".to_string()),
                new_path: Some("E:/Mods/Char/ModA".to_string()),
                quarantine_path: None,
                expected_identity: Some("vol:1".to_string()),
                before_json: None,
                after_json: None,
            }],
        },
    )
    .await
    .expect("insert second toggle");

    assert_eq!(first_id, second_id);
    let detail = repo::get_history_detail(&db.pool, &first_id)
        .await
        .expect("detail")
        .expect("row exists");
    assert_eq!(detail.entry.status, HistoryStatus::Superseded);
    assert!(!detail.entry.can_undo);
}

#[tokio::test]
async fn tiered_retention_prunes_toggles_without_evicting_structural_entries() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;

    repo::insert_history_record(
        &db.pool,
        NewHistoryRecord {
            game_id: "g1".to_string(),
            category: HistoryCategory::Move,
            action_kind: "organizer-move".to_string(),
            summary_text: "Moved 10 mods".to_string(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::Undoable,
            can_undo: true,
            checkpoint_id: None,
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: "{}".to_string(),
            steps: vec![NewHistoryStep {
                sequence: 0,
                step_kind: "rename_path".to_string(),
                target_scope: "mod".to_string(),
                old_path: Some("E:/Mods/A".to_string()),
                new_path: Some("E:/Mods/Obj/A".to_string()),
                quarantine_path: None,
                expected_identity: None,
                before_json: None,
                after_json: None,
            }],
        },
    )
    .await
    .expect("insert move");

    for idx in 0..25 {
        repo::insert_history_record(
            &db.pool,
            NewHistoryRecord {
                game_id: "g1".to_string(),
                category: HistoryCategory::Toggle,
                action_kind: "workspace-switch".to_string(),
                summary_text: format!("Toggled Mod{idx}"),
                summary_params_json: "{}".to_string(),
                status: HistoryStatus::Undoable,
                can_undo: true,
                checkpoint_id: None,
                undo_parent_id: None,
                delegated_rollback_ref: None,
                source_epoch: None,
                metadata_json: "{}".to_string(),
                steps: vec![NewHistoryStep {
                    sequence: 0,
                    step_kind: "toggle_prefix".to_string(),
                    target_scope: "mod".to_string(),
                    old_path: Some(format!("E:/Mods/Mod{idx}")),
                    new_path: Some(format!("E:/Mods/DISABLED Mod{idx}")),
                    quarantine_path: None,
                    expected_identity: Some(format!("id:{idx}")),
                    before_json: None,
                    after_json: None,
                }],
            },
        )
        .await
        .expect("insert toggle");
    }

    let pruned =
        repo::prune_history_for_game(&db.pool, "g1", Some(20), Some(50), Some(90), Some(5))
            .await
            .expect("prune");
    assert_eq!(pruned, 5);

    let moves = repo::list_history(
        &db.pool,
        &ActionHistoryFilter {
            game_id: "g1".to_string(),
            category: Some(HistoryCategory::Move),
            search: None,
            only_undoable: None,
            only_redoable: None,
            limit: 50,
            offset: 0,
        },
    )
    .await
    .expect("list moves");
    assert_eq!(moves.total, 1);
}

#[tokio::test]
async fn checkpoint_round_trip_verifies_blake3_and_collection_revision_round_trips() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;

    sqlx::query(
        "INSERT INTO collections (id, game_id, name, is_safe, is_locked, sync_ini_preferences, display_mod_count) VALUES ('c1', 'g1', 'Main', 1, 0, 1, 0)",
    )
    .execute(&db.pool)
    .await
    .expect("seed collection");

    let cp = checkpoints::create_checkpoint_for_trigger(
        &db.pool,
        "g1",
        "manual",
        "Before Big Organize",
        false,
        true,
    )
    .await
    .expect("create checkpoint");
    assert_eq!(cp.collection_count, 1);
    let (_, label, payload) = repo::load_checkpoint_payload(&db.pool, &cp.id)
        .await
        .expect("load checkpoint");
    assert_eq!(label, "Before Big Organize");
    assert_eq!(payload.collections.len(), 1);

    let rev_id = repo::record_collection_revision_from_db(&db.pool, "g1", "c1", "pre_update", None)
        .await
        .expect("record revision")
        .expect("revision id");
    let revs = repo::list_collection_revisions(&db.pool, "g1", Some("c1"))
        .await
        .expect("list revisions");
    assert_eq!(revs.len(), 1);
    assert_eq!(revs[0].id, rev_id);
}

#[test]
fn hardlink_unlink_by_copy_breaks_shared_identity_and_preserves_content() {
    let dir = tempdir().expect("tempdir");
    let keeper = dir.path().join("keeper.dds");
    let target = dir.path().join("target.dds");
    let bytes = b"identical-texture-payload-123456";
    fs::write(&keeper, bytes).expect("write keeper");
    fs::hard_link(&keeper, &target).expect("hardlink");

    let hash = blake3::hash(bytes).to_hex().to_string();
    let id_before_k = crate::platform::fs::file_utils::filesystem_identity(&keeper);
    let id_before_t = crate::platform::fs::file_utils::filesystem_identity(&target);
    assert_eq!(id_before_k, id_before_t);

    hardlink_undo::unlink_hardlink_by_copy(&keeper, &target, &hash).expect("unlink");

    let id_after_k = crate::platform::fs::file_utils::filesystem_identity(&keeper);
    let id_after_t = crate::platform::fs::file_utils::filesystem_identity(&target);
    assert_ne!(id_after_k, id_after_t);
    assert_eq!(fs::read(&target).expect("read target"), bytes);
    assert_eq!(fs::read(&keeper).expect("read keeper"), bytes);
}

#[test]
fn ini_backup_diff_reports_added_and_removed_lines() {
    let dir = tempdir().expect("tempdir");
    let ini = dir.path().join("mod.ini");
    let bak = dir.path().join("mod.ini.bak");
    fs::write(&ini, "[KeySwap]\nkey = k\n").expect("write live ini");
    fs::write(&bak, "[KeySwap]\nkey = j\n").expect("write bak ini");

    let diff = ini_diff::diff_ini_backup_file(&ini, "mod.ini", 0).expect("diff");
    assert_eq!(diff.backup_name, "mod.ini.bak");
    assert!(diff
        .lines
        .iter()
        .any(|l| l.kind == "removed" && l.content == "key = k"));
    assert!(diff
        .lines
        .iter()
        .any(|l| l.kind == "added" && l.content == "key = j"));
}

#[test]
fn ini_backup_diff_lcs_tracks_inserted_leading_line_without_shifting_body() {
    let dir = tempdir().expect("tempdir");
    let ini = dir.path().join("mod.ini");
    let bak = dir.path().join("mod.ini.bak");
    fs::write(&ini, "[KeySwap]\nkey = k\ncondition = $active == 1\n").expect("write live");
    fs::write(
        &bak,
        "; header\n[KeySwap]\nkey = k\ncondition = $active == 1\n",
    )
    .expect("write bak");

    let diff = ini_diff::diff_ini_backup_file(&ini, "mod.ini", 0).expect("diff");
    let added: Vec<_> = diff.lines.iter().filter(|l| l.kind == "added").collect();
    let removed: Vec<_> = diff.lines.iter().filter(|l| l.kind == "removed").collect();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].content, "; header");
    assert!(removed.is_empty());
}

#[tokio::test]
async fn history_auto_marks_contains_unsafe_and_lists_denormalized_checkpoint_counts() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;
    let id = repo::insert_history_record(
        &db.pool,
        NewHistoryRecord {
            game_id: "g1".to_string(),
            category: HistoryCategory::Toggle,
            action_kind: "workspace-switch".to_string(),
            summary_text: "Toggled SecretMod".to_string(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::Undoable,
            can_undo: true,
            checkpoint_id: None,
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: "{}".to_string(),
            steps: vec![NewHistoryStep {
                sequence: 0,
                step_kind: "toggle_prefix".to_string(),
                target_scope: "mod".to_string(),
                old_path: Some("E:/Mods/A/DISABLED SecretMod".to_string()),
                new_path: Some("E:/Mods/A/SecretMod".to_string()),
                quarantine_path: None,
                expected_identity: None,
                before_json: Some(
                    serde_json::json!({ "is_safe": false, "safety_source": "manual" }).to_string(),
                ),
                after_json: None,
            }],
        },
    )
    .await
    .expect("insert");
    let detail = repo::get_history_detail(&db.pool, &id)
        .await
        .expect("detail")
        .expect("present");
    assert!(detail.entry.contains_unsafe);

    sqlx::query(
        "INSERT INTO collections (id, game_id, name, is_safe, is_locked, sync_ini_preferences, display_mod_count) VALUES ('c1', 'g1', 'Main', 1, 0, 1, 0)",
    )
    .execute(&db.pool)
    .await
    .expect("seed collection");
    let cp = checkpoints::create_checkpoint_for_trigger(
        &db.pool,
        "g1",
        "manual",
        "Counts check",
        false,
        true,
    )
    .await
    .expect("create cp");
    assert_eq!(cp.collection_count, 1);

    let listed = repo::list_checkpoints(&db.pool, "g1")
        .await
        .expect("list cps");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].collection_count, 1);
}

#[tokio::test]
async fn safe_mode_search_excludes_unsafe_entries_from_results_and_total() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;

    repo::insert_history_record(
        &db.pool,
        NewHistoryRecord {
            game_id: "g1".to_string(),
            category: HistoryCategory::Rename,
            action_kind: "rename-mod".to_string(),
            summary_text: "Renamed SafeAlpha".to_string(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::Undoable,
            can_undo: true,
            checkpoint_id: None,
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: serde_json::json!({ "contains_unsafe": false }).to_string(),
            steps: Vec::new(),
        },
    )
    .await
    .expect("safe insert");
    repo::insert_history_record(
        &db.pool,
        NewHistoryRecord {
            game_id: "g1".to_string(),
            category: HistoryCategory::Rename,
            action_kind: "rename-mod".to_string(),
            summary_text: "Renamed SecretAlpha".to_string(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::Undoable,
            can_undo: true,
            checkpoint_id: None,
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: serde_json::json!({ "contains_unsafe": true }).to_string(),
            steps: Vec::new(),
        },
    )
    .await
    .expect("unsafe insert");

    let filter = ActionHistoryFilter {
        game_id: "g1".to_string(),
        category: None,
        search: Some("SecretAlpha".to_string()),
        only_undoable: Some(false),
        only_redoable: None,
        limit: 20,
        offset: 0,
    };
    let safe_page = repo::list_history_with_safety(&db.pool, &filter, true)
        .await
        .expect("safe search");
    assert_eq!(safe_page.total, 0);
    assert!(safe_page.items.is_empty());

    let normal_page = repo::list_history_with_safety(&db.pool, &filter, false)
        .await
        .expect("normal search");
    assert_eq!(normal_page.total, 1);
    assert_eq!(normal_page.items[0].summary_text, "Renamed SecretAlpha");
}

#[tokio::test]
async fn pruning_uses_rowid_tie_breaker_and_preserves_referenced_auto_checkpoints() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;

    let mut cp_ids = Vec::new();
    for i in 0..7 {
        let cp = checkpoints::create_checkpoint_for_trigger(
            &db.pool,
            "g1",
            "auto_organize",
            &format!("Auto {i}"),
            false,
            false,
        )
        .await
        .expect("create auto cp");
        sqlx::query(
            "UPDATE action_checkpoints SET created_at = '2026-12-20 12:00:00' WHERE id = ?",
        )
        .bind(&cp.id)
        .execute(&db.pool)
        .await
        .expect("pin timestamp");
        cp_ids.push(cp.id);
    }

    // Link the oldest auto checkpoint to an active history entry so pruning must retain it.
    repo::insert_history_record(
        &db.pool,
        NewHistoryRecord {
            game_id: "g1".to_string(),
            category: HistoryCategory::Move,
            action_kind: "move-mods".to_string(),
            summary_text: "Moved batch".to_string(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::Undoable,
            can_undo: true,
            checkpoint_id: Some(cp_ids[0].clone()),
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: "{}".to_string(),
            steps: Vec::new(),
        },
    )
    .await
    .expect("link history");

    repo::prune_history_for_game(&db.pool, "g1", Some(20), Some(50), Some(30), Some(5))
        .await
        .expect("prune");

    let remaining = repo::list_checkpoints(&db.pool, "g1")
        .await
        .expect("list cps");
    let ids: Vec<&str> = remaining.iter().map(|c| c.id.as_str()).collect();
    // Oldest referenced checkpoint preserved + 5 newest (Auto 2..=6) retained by rowid DESC.
    assert!(ids.contains(&cp_ids[0].as_str()));
    assert!(!ids.contains(&cp_ids[1].as_str()));
    assert!(ids.contains(&cp_ids[6].as_str()));
}

#[test]
fn quarantine_key_normalizes_paths_consistently() {
    let key_a = crate::modules::history::application::recycle_bin::quarantine_key(
        std::path::Path::new("E:/Mods/Char/.emmm-trash-abc"),
    );
    let key_b = crate::modules::history::application::recycle_bin::quarantine_key(
        std::path::Path::new("E:/Mods/Char/.emmm-trash-abc"),
    );
    assert!(key_a.is_some());
    assert_eq!(key_a, key_b);
    #[cfg(target_os = "windows")]
    {
        let key_win = crate::modules::history::application::recycle_bin::quarantine_key(
            std::path::Path::new(r"\\?\e:\mods\char\.EMMM-TRASH-ABC"),
        );
        assert_eq!(key_a, key_win);
    }
}

#[tokio::test]
async fn checkpoint_object_update_skips_unchanged_rows_and_detects_tags_change() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;
    sqlx::query(
        r#"INSERT INTO objects (id, game_id, name, folder_path, object_type, tags)
           VALUES ('o1', 'g1', 'Ayaka', 'Ayaka', 'Character', '["old"]')"#,
    )
    .execute(&db.pool)
    .await
    .expect("seed object");

    let cp = checkpoints::create_checkpoint_for_trigger(
        &db.pool, "g1", "manual", "Obj diff", false, false,
    )
    .await
    .expect("create cp");
    let (_, _, payload) = repo::load_checkpoint_payload(&db.pool, &cp.id)
        .await
        .expect("load payload");
    let obj = &payload.objects[0];

    // Mutate only `tags` (not object_type or matched_entry_key).
    sqlx::query("UPDATE objects SET tags = '[\"new\"]' WHERE id = 'o1'")
        .execute(&db.pool)
        .await
        .expect("mutate tags");

    let update_sql = r#"UPDATE objects
        SET object_type = ?, sub_category = ?, tags = ?, metadata = ?,
            custom_skins = ?, matched_entry_key = ?, matched_alias_name = ?,
            updated_at = CURRENT_TIMESTAMP
        WHERE id = ? AND game_id = ?
          AND (
              object_type IS NOT ? OR sub_category IS NOT ? OR tags IS NOT ?
              OR metadata IS NOT ? OR custom_skins IS NOT ?
              OR matched_entry_key IS NOT ? OR matched_alias_name IS NOT ?
          )"#;
    let first_changed = sqlx::query(update_sql)
        .bind(&obj.object_type)
        .bind(&obj.sub_category)
        .bind(&obj.tags)
        .bind(&obj.metadata)
        .bind(&obj.custom_skins)
        .bind(&obj.matched_entry_key)
        .bind(&obj.matched_alias_name)
        .bind(&obj.id)
        .bind("g1")
        .bind(&obj.object_type)
        .bind(&obj.sub_category)
        .bind(&obj.tags)
        .bind(&obj.metadata)
        .bind(&obj.custom_skins)
        .bind(&obj.matched_entry_key)
        .bind(&obj.matched_alias_name)
        .execute(&db.pool)
        .await
        .expect("first update")
        .rows_affected();
    assert_eq!(first_changed, 1);

    let second_changed = sqlx::query(update_sql)
        .bind(&obj.object_type)
        .bind(&obj.sub_category)
        .bind(&obj.tags)
        .bind(&obj.metadata)
        .bind(&obj.custom_skins)
        .bind(&obj.matched_entry_key)
        .bind(&obj.matched_alias_name)
        .bind(&obj.id)
        .bind("g1")
        .bind(&obj.object_type)
        .bind(&obj.sub_category)
        .bind(&obj.tags)
        .bind(&obj.metadata)
        .bind(&obj.custom_skins)
        .bind(&obj.matched_entry_key)
        .bind(&obj.matched_alias_name)
        .execute(&db.pool)
        .await
        .expect("second update")
        .rows_affected();
    assert_eq!(second_changed, 0);
}

#[tokio::test]
async fn mark_history_redone_and_only_redoable_filter_round_trip() {
    let db = init_test_db().await;
    seed_game(&db.pool, "g1", "E:/Mods").await;

    let id = repo::insert_history_record(
        &db.pool,
        NewHistoryRecord::undoable("g1", HistoryCategory::Rename, "rename-mod", "Renamed ModA")
            .with_step(NewHistoryStep::simple(
                0,
                "rename_path",
                "mod",
                Some("E:/Mods/A/ModA".to_string()),
                Some("E:/Mods/A/ModARenamed".to_string()),
            )),
    )
    .await
    .expect("insert");
    let detail = repo::get_history_detail(&db.pool, &id)
        .await
        .expect("detail")
        .expect("exists");
    let step_ids: Vec<String> = detail.steps.iter().map(|s| s.id.clone()).collect();

    repo::mark_history_undone(&db.pool, &id, &step_ids)
        .await
        .expect("mark undone");

    let redo_page = repo::list_history(
        &db.pool,
        &ActionHistoryFilter {
            game_id: "g1".to_string(),
            category: None,
            search: None,
            only_undoable: Some(false),
            only_redoable: Some(true),
            limit: 10,
            offset: 0,
        },
    )
    .await
    .expect("list redoable");
    assert_eq!(redo_page.total, 1);
    assert_eq!(redo_page.items[0].id, id);

    repo::mark_history_redone(&db.pool, &id, &step_ids)
        .await
        .expect("mark redone");

    let after = repo::get_history_detail(&db.pool, &id)
        .await
        .expect("detail after")
        .expect("exists");
    assert_eq!(after.entry.status, HistoryStatus::Undoable);
    assert!(after.entry.can_undo);
    assert_eq!(
        after.steps[0].status,
        crate::modules::history::domain::StepStatus::Applied
    );
}

#[test]
fn undo_helpers_reject_forbidden_and_reserved_leaf_names() {
    use crate::modules::history::application::undo_helpers::validate_leaf_file_name;
    use std::ffi::OsStr;

    for bad in [
        "",
        ".",
        "..",
        "mod:stream",
        "mod\0name",
        "trailing.",
        "trailing ",
        "CON",
        "con.txt",
        "PRN",
        "AUX",
        "NUL.json",
        "COM1",
        "com9.ini",
        "LPT1",
        "lpt9.bak",
    ] {
        assert!(
            validate_leaf_file_name(OsStr::new(bad), bad).is_err(),
            "expected leaf name {bad:?} to be rejected"
        );
    }

    for good in ["MyMod", "DISABLED MyMod", "config.json", "CONCEPT", "COM10"] {
        assert!(
            validate_leaf_file_name(OsStr::new(good), good).is_ok(),
            "expected leaf name {good:?} to be accepted"
        );
    }
}

#[test]
fn info_json_undo_handles_missing_file_and_rejects_symlinks() {
    use crate::modules::history::application::undo_engine::apply_info_json_undo;

    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("info.json");
    assert!(apply_info_json_undo(&missing, None).is_ok());

    #[cfg(unix)]
    {
        let target = dir.path().join("outside.json");
        fs::write(&target, b"{}").expect("write target");
        std::os::unix::fs::symlink(&target, &missing).expect("create symlink");
        assert!(matches!(
            apply_info_json_undo(&missing, Some("{\"ok\":true}")),
            Err(crate::shared::errors::AppError::Security(_))
        ));
        assert!(matches!(
            apply_info_json_undo(&missing, None),
            Err(crate::shared::errors::AppError::Security(_))
        ));
    }

    #[cfg(windows)]
    {
        let target = dir.path().join("outside.json");
        fs::write(&target, b"{}").expect("write target");
        if std::os::windows::fs::symlink_file(&target, &missing).is_ok() {
            assert!(matches!(
                apply_info_json_undo(&missing, Some("{\"ok\":true}")),
                Err(crate::shared::errors::AppError::Security(_))
            ));
            assert!(matches!(
                apply_info_json_undo(&missing, None),
                Err(crate::shared::errors::AppError::Security(_))
            ));
        }
    }
}

#[test]
fn hardlink_undo_reports_missing_and_rejects_symlink_targets() {
    let dir = tempdir().expect("tempdir");
    let keeper = dir.path().join("keeper.dds");
    let missing = dir.path().join("missing.dds");
    fs::write(&keeper, b"payload").expect("write keeper");

    assert!(matches!(
        hardlink_undo::check_hardlink_undoable(&keeper, &missing, ""),
        Err(crate::shared::errors::AppError::NotFound(_))
    ));

    #[cfg(unix)]
    {
        let link = dir.path().join("link.dds");
        std::os::unix::fs::symlink(&keeper, &link).expect("create symlink");
        assert!(matches!(
            hardlink_undo::check_hardlink_undoable(&keeper, &link, ""),
            Err(crate::shared::errors::AppError::Security(_))
        ));
    }

    #[cfg(windows)]
    {
        let link = dir.path().join("link.dds");
        if std::os::windows::fs::symlink_file(&keeper, &link).is_ok() {
            assert!(matches!(
                hardlink_undo::check_hardlink_undoable(&keeper, &link, ""),
                Err(crate::shared::errors::AppError::Security(_))
            ));
        }
    }
}
