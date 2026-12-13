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
