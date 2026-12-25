use super::validate_no_new_installed_duplicate;
use crate::shared::errors::AppError;
use std::path::PathBuf;

#[test]
fn queued_import_rejects_old_root_replacement_after_configured_root_moves() {
    let temp = tempfile::tempdir().unwrap();
    let captured = temp.path().join("original-root");
    let relocated = temp.path().join("relocated-root");
    std::fs::create_dir(&captured).unwrap();
    let proof =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&captured).unwrap();
    std::fs::rename(&captured, &relocated).unwrap();
    std::fs::create_dir(&captured).unwrap();
    proof.validate(&relocated).unwrap();
    assert!(super::validate_import_root(&proof, &captured, &relocated).is_err());
    assert!(captured.is_dir());
    assert!(relocated.is_dir());
}

#[tokio::test]
async fn copied_import_recovery_preserves_different_target_identity_after_journal_reopen() {
    use crate::modules::mutation::journal::{
        OperationJournal, OperationPlan, OperationStatus, PlannedStep,
    };
    use crate::modules::mutation::recovery::{RecoveryRoots, RecoveryRunner};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let source = root.join("source");
    let target = root.join("copied-target");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("payload"), "original").unwrap();
    let source_identity = crate::platform::fs::file_utils::filesystem_identity(&source).unwrap();
    let root_identity = crate::platform::fs::file_utils::filesystem_identity(&root).unwrap();
    let journal_path = temp.path().join("journal.json");
    let journal = OperationJournal::open(journal_path.clone(), 16).unwrap();
    let id = journal
        .plan_operation(
            OperationPlan::new(
                "import-commit",
                "game",
                vec![PlannedStep::rename(0, source.clone(), target.clone())
                    .with_expected_identity(Some(source_identity.clone()))],
            )
            .with_source_epoch(root_identity),
        )
        .unwrap();
    journal.mark_applying(&id).unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::copy(source.join("payload"), target.join("payload")).unwrap();
    std::fs::remove_file(source.join("payload")).unwrap();
    std::fs::remove_dir(&source).unwrap();
    let target_identity = crate::platform::fs::file_utils::filesystem_identity(&target).unwrap();
    assert_ne!(source_identity, target_identity);
    journal.mark_step_applied(&id, 0).unwrap();
    drop(journal);
    let journal = std::sync::Arc::new(OperationJournal::open(journal_path.clone(), 16).unwrap());
    let recovery = RecoveryRunner::new(
        journal.clone(),
        RecoveryRoots::new(
            std::collections::HashMap::from([("game".into(), root)]),
            temp.path().join("staging"),
        ),
    );
    recovery.run_recovery().await.unwrap();
    assert_eq!(
        journal.entries()[0].status,
        OperationStatus::FailedNeedsRepair
    );
    assert_eq!(
        std::fs::read_to_string(target.join("payload")).unwrap(),
        "original"
    );
    assert_eq!(
        crate::platform::fs::file_utils::filesystem_identity(&target).as_deref(),
        Some(target_identity.as_str())
    );
    assert!(!source.exists());
    drop(recovery);
    drop(journal);
    let reopened = OperationJournal::open(journal_path, 16).unwrap();
    assert_eq!(
        reopened.entries()[0].status,
        OperationStatus::FailedNeedsRepair
    );
}

#[test]
fn duplicate_scan_failure_does_not_block_a_commit() {
    assert!(validate_no_new_installed_duplicate(
        "item-1",
        Err(AppError::Io("unreadable unrelated target".to_string())),
    )
    .is_ok());
}

#[test]
fn newly_installed_identical_payload_blocks_a_commit() {
    let error =
        validate_no_new_installed_duplicate("item-1", Ok(Some(PathBuf::from("C:/Mods/Existing"))))
            .unwrap_err();

    assert!(error
        .to_string()
        .contains("an identical payload is now installed"));
}

#[tokio::test]
async fn reconciling_rollback_restores_item_to_ready_when_source_remains() {
    use crate::modules::ingestion::api::import_batch::types::{
        ConfidenceTier, ImportDecision, ImportFlow, ImportItemStatus, ImportSourceKind, ReviewGate,
        SetImportItemDecisionInput, TargetMode,
    };
    use crate::modules::ingestion::api::sqlite::import_batch;

    let ctx = crate::test_utils::init_test_db().await;
    let temp = tempfile::tempdir().unwrap();
    let mods_root = temp.path().join("Mods");
    let source_dir = temp.path().join("Staging/AyakaMod");
    let target_dir = mods_root.join("Ayaka/AyakaMod");
    std::fs::create_dir_all(&mods_root).unwrap();
    std::fs::create_dir_all(&source_dir).unwrap();
    std::fs::write(source_dir.join("mod.ini"), "[TextureOverride]\n").unwrap();

    crate::test_utils::insert_test_game(
        &ctx.pool,
        &crate::test_utils::TestGameFixture {
            id: "game-1",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: temp.path().to_str().unwrap(),
            mods_path: Some(mods_root.to_str().unwrap()),
        },
    )
    .await
    .unwrap();
    let batch_id = "batch-reconcile-rollback".to_string();
    let item_id = "item-reconcile-rollback".to_string();
    import_batch::create_batch(
        &ctx.pool,
        &import_batch::CreateImportBatchRecord {
            id: batch_id.clone(),
            game_id: "game-1".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[import_batch::NewImportItemRecord {
            id: item_id.clone(),
            source_kind: ImportSourceKind::Folder,
            source_path: source_dir.to_string_lossy().into_owned(),
            staging_path: None,
            planned_name: "AyakaMod".to_string(),
        }],
    )
    .await
    .unwrap();
    import_batch::store_decision(
        &ctx.pool,
        &SetImportItemDecisionInput {
            item_id: item_id.clone(),
            decision: ImportDecision::Confirm,
            destination_object_id: None,
            destination_path: Some(target_dir.to_string_lossy().into_owned()),
            canonical_entry_key: None,
            matched_alias: None,
        },
        100,
        ConfidenceTier::High,
        &ReviewGate::default(),
    )
    .await
    .unwrap();
    import_batch::set_commit_item_state(
        &ctx.pool,
        &item_id,
        ImportItemStatus::Reconciling,
        Some(&target_dir.to_string_lossy()),
        None,
        None,
    )
    .await
    .unwrap();

    let reloaded = import_batch::get_batch(&ctx.pool, &batch_id)
        .await
        .unwrap()
        .unwrap();
    let requested = std::collections::BTreeSet::from([item_id.clone()]);
    let canonical_mods_root = mods_root.canonicalize().unwrap();
    let restored = super::recovery::recover_reconciling_rollbacks(
        &ctx.pool,
        &reloaded,
        &requested,
        &canonical_mods_root,
    )
    .await
    .unwrap();
    assert!(restored);
    let after = import_batch::get_item(&ctx.pool, &item_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.status, ImportItemStatus::Ready);
}

#[tokio::test]
async fn sync_imported_browser_downloads_updates_finished_rows_for_auto_import_batches() {
    use crate::modules::browser::api::sqlite::browser;
    use crate::modules::ingestion::api::import_batch::types::{
        ImportFlow, ImportItemStatus, ImportSourceKind, TargetMode,
    };
    use crate::modules::ingestion::api::sqlite::import_batch;

    let ctx = crate::test_utils::init_test_db().await;
    crate::test_utils::insert_test_game(
        &ctx.pool,
        &crate::test_utils::TestGameFixture {
            id: "game-dl-sync",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:/Game",
            mods_path: Some("C:/Game/Mods"),
        },
    )
    .await
    .unwrap();

    browser::insert_download(
        &ctx.pool,
        browser::NewDownloadRow {
            id: "dl-done",
            game_id: "game-dl-sync",
            session_id: None,
            filename: "skin.zip",
            source_url: "https://example.com/skin.zip",
            file_path: "C:\\Downloads\\skin.zip",
            queue_order: 1,
            started_at: "2026-12-20T00:00:00",
            tab_label: None,
            origin_page_url: None,
            gamebanana_item_type: None,
            gamebanana_item_id: None,
            discover_meta_json: None,
        },
    )
    .await
    .unwrap();
    browser::update_status(
        &ctx.pool,
        "dl-done",
        "finished",
        Some(1024),
        Some(1024),
        None,
        Some("C:\\Downloads\\skin.zip"),
        Some("2026-12-20T00:01:00".to_string()),
    )
    .await
    .unwrap();

    import_batch::create_batch(
        &ctx.pool,
        &import_batch::CreateImportBatchRecord {
            id: "batch-auto-dl".to_string(),
            game_id: "game-dl-sync".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[import_batch::NewImportItemRecord {
            id: "item-auto-dl".to_string(),
            source_kind: ImportSourceKind::ArchiveRoot,
            source_path: "C:/Downloads/skin.zip".to_string(),
            staging_path: None,
            planned_name: "SkinMod".to_string(),
        }],
    )
    .await
    .unwrap();
    import_batch::set_commit_item_state(
        &ctx.pool,
        "item-auto-dl",
        ImportItemStatus::Done,
        Some("C:/Game/Mods/Alice/SkinMod"),
        None,
        None,
    )
    .await
    .unwrap();

    let batch = import_batch::get_batch(&ctx.pool, "batch-auto-dl")
        .await
        .unwrap()
        .unwrap();
    super::finalization::sync_imported_browser_downloads_for_batch(&ctx.pool, None, &batch).await;

    let rows = browser::list_downloads(&ctx.pool, "game-dl-sync")
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "imported");
}
