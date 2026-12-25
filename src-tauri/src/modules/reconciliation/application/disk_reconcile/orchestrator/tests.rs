use std::sync::Arc;

use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileReason, DiskReconcileScanScope, DiskReconcileStatus,
};
use crate::modules::workspace::api::scanner::watcher::{
    ExpectedRenameEcho, ModWatchEvent, WatcherState, WatcherSuppressor,
};
use notify::event::{ModifyKind, RenameMode};
use notify::EventKind;

use super::*;

#[test]
fn proven_prefix_toggle_retains_dirty_evidence_without_waiting_for_projection() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let source = root.join("Alice/Skin");
    std::fs::create_dir_all(&source).unwrap();
    let state = DiskReconcileState::new();
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&root);
    let generation = state.mark_initial_recovery_pending("game-1");
    state.begin_authority_session("game-1", &root, session.generation());
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game-1",
        &root,
        session.generation(),
        0,
        &baseline,
        &[]
    ));
    state.finish_initial_recovery(
        "game-1",
        generation,
        InitialRecoveryOutcome::Completed(Box::new(baseline)),
    );
    let proof = state
        .capture_toggle_storage_proof("game-1", &root, std::slice::from_ref(&source), &watcher)
        .unwrap()
        .unwrap();
    state.observe_authority_event(
        "game-1",
        session.generation(),
        &root,
        &[root.join("Alice")],
        false,
    );
    let paths = vec![
        source.to_string_lossy().into_owned(),
        root.join("Alice/DISABLED Skin")
            .to_string_lossy()
            .into_owned(),
    ];
    assert!(!state.toggle_scope_is_ready("game-1", &root, &paths));
    assert_eq!(
        watcher.current_session_for_root(&root).as_ref(),
        Some(proof.session())
    );
    state
        .validate_toggle_storage_proof("game-1", &root, &paths, &proof, &watcher)
        .expect("physical prefix action must not wait for dirty metadata projection");
    assert!(
        state.ensure_core_ready_for_mutation("game-1").is_err(),
        "snapshot barrier must retain dirt"
    );
    std::fs::rename(&source, root.join("Alice/DISABLED Skin")).unwrap();
    state
        .validate_toggle_storage_proof("game-1", &root, &paths, &proof, &watcher)
        .unwrap();
    std::fs::rename(root.join("Alice"), root.join("OriginalAlice")).unwrap();
    std::fs::create_dir(root.join("Alice")).unwrap();
    std::fs::rename(
        root.join("OriginalAlice/DISABLED Skin"),
        root.join("Alice/DISABLED Skin"),
    )
    .unwrap();
    assert!(
        state
            .validate_toggle_storage_proof("game-1", &root, &paths, &proof, &watcher)
            .is_err(),
        "same source identity cannot authorize a replacement ancestor"
    );
}

#[test]
fn toggle_storage_proof_rejects_session_suppressor_gap_and_root_replacement() {
    for failure in ["authority-gap", "suppressor-gap", "session", "root"] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Mods");
        let source = root.join("Alice/Skin");
        std::fs::create_dir_all(&source).unwrap();
        let state = DiskReconcileState::new();
        let watcher = WatcherState::new();
        let session = watcher.begin_session(&root);
        let generation = state.mark_initial_recovery_pending("game-1");
        state.begin_authority_session("game-1", &root, session.generation());
        let mut baseline = applied_result("game-1");
        state.record_result("game-1", &mut baseline);
        assert!(state.mark_authority_reconciled(
            "game-1",
            &root,
            session.generation(),
            0,
            &baseline,
            &[]
        ));
        state.finish_initial_recovery(
            "game-1",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(baseline)),
        );
        let proof = state
            .capture_toggle_storage_proof("game-1", &root, std::slice::from_ref(&source), &watcher)
            .unwrap()
            .unwrap();
        match failure {
            "authority-gap" => state.observe_authority_event(
                "game-1",
                session.generation(),
                &root,
                std::slice::from_ref(&source),
                true,
            ),
            "suppressor-gap" => watcher.suppressor.mark_blanket_event_dropped(&session),
            "session" => {
                watcher.begin_session(&root);
            }
            "root" => {
                std::fs::rename(&root, temp.path().join("OriginalMods")).unwrap();
                std::fs::create_dir(&root).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            state
                .validate_toggle_storage_proof(
                    "game-1",
                    &root,
                    &[source.to_string_lossy().into_owned()],
                    &proof,
                    &watcher
                )
                .is_err(),
            "{failure}"
        );
        assert!(
            state
                .capture_toggle_storage_proof("game-1", &root, &[source], &watcher)
                .unwrap()
                .is_none(),
            "{failure}"
        );
    }
}

#[tokio::test]
async fn watcher_batch_yields_to_foreground_without_losing_dirty_authority() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    std::fs::create_dir_all(root.join("Alice")).unwrap();
    seed_game_row(&ctx.pool, "game-1", &root).await;
    let config = ConfigService::new_for_test_async(ctx.pool.clone()).await;
    let state = DiskReconcileState::new();
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&root);
    let operation_lock = OperationLock::new();
    state.begin_authority_session("game-1", &root, session.generation());
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    state.mark_authority_reconciled("game-1", &root, session.generation(), 0, &baseline, &[]);
    state.observe_authority_event(
        "game-1",
        session.generation(),
        &root,
        &[root.join("Alice")],
        false,
    );
    let foreground = operation_lock.foreground_intent();
    let context = DiskReconcileContext {
        pool: &ctx.pool,
        config: &config,
        state: &state,
        watcher_suppressor: watcher.suppressor.clone(),
        operation_lock: &operation_lock,
        progress_reporter: None,
    };
    let request = || {
        DiskReconcileRequest::watcher_batch(
            "game-1".into(),
            &root,
            vec![root.join("Alice").to_string_lossy().into_owned()],
            &[],
        )
        .for_watcher_session(session.clone())
    };
    assert!(
        super::entry::try_reconcile_disk_state_for_prewarm(context.clone(), request())
            .await
            .unwrap()
            .is_none()
    );
    assert!(state.game_lock("game-1").try_lock_owned().is_ok());
    assert!(matches!(
        state.authority_catch_up("game-1", &root, session.generation()),
        AuthorityCatchUp::Scoped { .. }
    ));
    drop(foreground);
    assert!(
        super::entry::try_reconcile_disk_state_for_prewarm(context, request())
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn prepared_toggle_repairs_dirt_observed_during_journal_preparation() {
    use crate::modules::mutation::api::{OperationPlan, PlannedStep};
    use crate::modules::mutation::coordinator::MutationCoordinator;
    use crate::modules::mutation::journal::OperationJournal;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let source = root.join("Alice");
    let destination = root.join("DISABLED Alice");
    std::fs::create_dir_all(&source).unwrap();
    let state = DiskReconcileState::new();
    let generation = state.mark_initial_recovery_pending("game-1");
    state.begin_authority_session("game-1", &root, 7);
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled("game-1", &root, 7, 0, &baseline, &[]));
    assert!(state.finish_initial_recovery(
        "game-1",
        generation,
        InitialRecoveryOutcome::Completed(Box::new(baseline))
    ));
    let paths = vec![
        source.to_string_lossy().into_owned(),
        destination.to_string_lossy().into_owned(),
    ];
    assert!(state.toggle_scope_is_ready("game-1", &root, &paths));
    let journal = Arc::new(OperationJournal::open(temp.path().join("journal.json"), 16).unwrap());
    let coordinator = MutationCoordinator::with_lock(OperationLock::new(), journal.clone());
    let game_guard = state.game_lock("game-1").lock_owned().await;
    let operation_guard = coordinator
        .acquire_operation(OperationPlan::new(
            "bulk-toggle",
            "game-1",
            vec![PlannedStep::rename(0, source.clone(), destination.clone())],
        ))
        .await
        .unwrap();
    state.observe_authority_event("game-1", 7, &root, &[source.join("mod.ini")], false);
    assert!(!state.toggle_scope_is_ready("game-1", &root, &paths));
    let lease = DiskMutationLease::from_toggle_scope_guard(
        &state,
        "game-1",
        &root,
        &paths,
        game_guard,
        operation_guard,
        None,
        async |_game_guard, _operation_guard| {
            assert!(state.game_lock("game-1").try_lock_owned().is_err());
            assert!(coordinator
                .inner_lock()
                .try_acquire_for_reconcile()
                .is_none());
            let generation = state.authority_event_generation("game-1", 7).unwrap();
            let mut repaired = applied_result("game-1");
            state.record_result("game-1", &mut repaired);
            assert!(state.mark_authority_reconciled(
                "game-1",
                &root,
                7,
                generation,
                &repaired,
                &[]
            ));
            Ok(())
        },
    )
    .await
    .expect("unchanged prepared target must repair rather than fail");
    lease.abort_unapplied().unwrap();
    assert!(source.is_dir());
    assert!(!destination.exists());
}

#[tokio::test]
async fn prepared_toggle_aborts_unapplied_when_repair_fails_or_remains_unproven() {
    use crate::modules::mutation::api::{OperationPlan, PlannedStep};
    use crate::modules::mutation::coordinator::MutationCoordinator;
    use crate::modules::mutation::journal::{OperationJournal, OperationStatus, StepStatus};
    for repair_fails in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Mods");
        let source = root.join("Alice");
        let destination = root.join("DISABLED Alice");
        std::fs::create_dir_all(&source).unwrap();
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game-1");
        state.begin_authority_session("game-1", &root, 7);
        let mut baseline = applied_result("game-1");
        state.record_result("game-1", &mut baseline);
        assert!(state.mark_authority_reconciled("game-1", &root, 7, 0, &baseline, &[]));
        state.finish_initial_recovery(
            "game-1",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(baseline)),
        );
        let paths = vec![
            source.to_string_lossy().into_owned(),
            destination.to_string_lossy().into_owned(),
        ];
        let journal =
            Arc::new(OperationJournal::open(temp.path().join("journal.json"), 16).unwrap());
        let coordinator = MutationCoordinator::with_lock(OperationLock::new(), journal.clone());
        let game_guard = state.game_lock("game-1").lock_owned().await;
        let operation_guard = coordinator
            .acquire_operation(OperationPlan::new(
                "bulk-toggle",
                "game-1",
                vec![PlannedStep::rename(0, source.clone(), destination.clone())],
            ))
            .await
            .unwrap();
        state.observe_authority_event("game-1", 7, &root, &[source.join("mod.ini")], false);
        let outcome = DiskMutationLease::from_toggle_scope_guard(
            &state,
            "game-1",
            &root,
            &paths,
            game_guard,
            operation_guard,
            None,
            async |_game_guard, _operation_guard| {
                if repair_fails {
                    return Err(crate::shared::errors::AppError::Io("repair failed".into()));
                }
                let generation = state.authority_event_generation("game-1", 7).unwrap();
                let mut repaired = applied_result("game-1");
                state.record_result("game-1", &mut repaired);
                assert!(state.mark_authority_reconciled(
                    "game-1",
                    &root,
                    7,
                    generation,
                    &repaired,
                    &[]
                ));
                state.observe_authority_event(
                    "game-1",
                    7,
                    &root,
                    std::slice::from_ref(&source),
                    true,
                );
                Ok(())
            },
        )
        .await;
        assert!(outcome.is_err());
        assert!(source.is_dir());
        assert!(!destination.exists());
        let entries = journal.entries();
        assert_eq!(entries[0].status, OperationStatus::RolledBack);
        assert!(entries[0]
            .steps
            .iter()
            .all(|step| step.status == StepStatus::Skipped));
        assert!(state.game_lock("game-1").try_lock_owned().is_ok());
    }
}

fn applied_result(
    game_id: &str,
) -> crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult {
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult {
        game_id: game_id.to_string(),
        reconcile_revision: 0,
        reason: DiskReconcileReason::StartupBoot,
        status: DiskReconcileStatus::Applied,
        scan_scope: DiskReconcileScanScope::Full,
        folder_conflicts: Vec::new(),
        rename_confirmations: Vec::new(),
        error_message: None,
        changed_roots: Vec::new(),
        objects_changed: false,
        folders_changed: false,
        collections_changed: false,
        runtime_file_changed: false,
        thumbnail_roots: Vec::new(),
        cleared_selection_paths: Vec::new(),
        path_updates: Vec::new(),
        collection_reference_impact: Default::default(),
        change_summary: Default::default(),
        pending_runtime_effects: Default::default(),
        warnings: Vec::new(),
    }
}

#[test]
fn activation_reuses_only_the_current_clean_authoritative_result() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).expect("create Mods root");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 7);
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state
        .clean_authoritative_result("game-1", &mods_root, 7)
        .is_none());

    assert!(state.mark_authority_reconciled("game-1", &mods_root, 7, 0, &baseline, &[]));
    let cached = state
        .clean_authoritative_result("game-1", &mods_root, 7)
        .expect("same-session takeover reuses baseline");
    assert_eq!(cached.reconcile_revision, baseline.reconcile_revision);
    assert_eq!(cached.scan_scope, DiskReconcileScanScope::None);

    let mut newer_untrusted = applied_result("game-1");
    state.record_result("game-1", &mut newer_untrusted);
    assert!(state
        .clean_authoritative_result("game-1", &mods_root, 7)
        .is_none());

    assert!(state.mark_authority_reconciled("game-1", &mods_root, 7, 0, &newer_untrusted, &[]));
    state.observe_authority_event(
        "game-1",
        7,
        &mods_root,
        &[mods_root.join("external.ini")],
        false,
    );
    assert!(state
        .clean_authoritative_result("game-1", &mods_root, 7)
        .is_none());
}

#[test]
fn older_prewarm_result_cannot_regress_adopted_watcher_authority() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).expect("mods root");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 7);
    let mut prewarm = applied_result("game-1");
    state.record_result("game-1", &mut prewarm);
    let mut activation = applied_result("game-1");
    state.record_result("game-1", &mut activation);
    assert!(state.mark_authority_reconciled("game-1", &mods_root, 7, 0, &activation, &[]));

    assert!(!state.mark_authority_reconciled("game-1", &mods_root, 7, 0, &prewarm, &[]));
    let accepted = state
        .clean_authoritative_result("game-1", &mods_root, 7)
        .expect("newer activation proof remains current");
    assert_eq!(accepted.reconcile_revision, activation.reconcile_revision);
}

#[test]
fn authority_token_uses_clean_scoped_and_full_catch_up_without_acknowledging_newer_events() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(mods_root.join("Alice")).expect("create Mods root");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 7);
    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 7),
        AuthorityCatchUp::Full { .. }
    ));

    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled("game-1", &mods_root, 7, 0, &baseline, &[],));
    assert!(state.trusted_regional_mutation_allowed("game-1", &mods_root));
    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 7),
        AuthorityCatchUp::Clean {
            reconcile_revision: 1,
            ..
        }
    ));
    state.begin_authority_session("game-1", &mods_root, 6);
    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 7),
        AuthorityCatchUp::Clean { .. }
    ));

    let alice_ini = mods_root.join("Alice").join("mod.ini");
    state.observe_authority_event("game-1", 7, &mods_root, &[alice_ini], false);
    assert!(!state.trusted_regional_mutation_allowed("game-1", &mods_root));
    let observed_generation = match state.authority_catch_up("game-1", &mods_root, 7) {
        AuthorityCatchUp::Scoped {
            changed_paths,
            observed_generation,
        } => {
            assert_eq!(
                changed_paths,
                vec![
                    crate::shared::path_key::physical_namespace_path(&mods_root.join("Alice"))
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                ]
            );
            observed_generation
        }
        other => panic!("expected scoped catch-up, got {other:?}"),
    };

    state.observe_authority_event(
        "game-1",
        7,
        &mods_root,
        &[mods_root.join("Bob").join("mod.ini")],
        false,
    );
    let mut scoped = applied_result("game-1");
    scoped.scan_scope = DiskReconcileScanScope::Scoped;
    state.record_result("game-1", &mut scoped);
    assert!(!state.mark_authority_reconciled(
        "game-1",
        &mods_root,
        7,
        observed_generation,
        &scoped,
        &[mods_root.join("Alice").to_string_lossy().into_owned()],
    ));

    state.observe_authority_event(
        "game-1",
        7,
        &mods_root,
        &[temp.path().join("d3dx.ini")],
        false,
    );
    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 7),
        AuthorityCatchUp::Full { .. }
    ));
}

#[test]
fn inactive_watcher_failure_or_unproven_handoff_forces_full_catch_up() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).expect("create Mods root");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 3);
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled("game-1", &mods_root, 3, 0, &baseline, &[],));

    state.invalidate_authority("game-1", &mods_root);
    state.begin_authority_session("game-1", &mods_root, 4);

    assert!(!state.trusted_regional_mutation_allowed("game-1", &mods_root));
    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 4),
        AuthorityCatchUp::Full { .. }
    ));
}

#[cfg(windows)]
#[test]
fn canonical_watcher_events_keep_scoped_authority_and_clear_with_regular_paths() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    std::fs::create_dir_all(root.join("Alice/Skin")).unwrap();
    let canonical = std::fs::canonicalize(&root).unwrap();
    let state = DiskReconcileState::new();
    let generation = state.mark_initial_recovery_pending("game");
    state.begin_authority_session("game", &root, 1);
    let mut baseline = applied_result("game");
    state.record_result("game", &mut baseline);
    assert!(state.mark_authority_reconciled("game", &root, 1, 0, &baseline, &[]));
    state.finish_initial_recovery(
        "game",
        generation,
        InitialRecoveryOutcome::Completed(Box::new(baseline)),
    );
    state.observe_authority_event("game", 1, &root, &[canonical.join("Alice/Skin")], false);
    let observed_generation = match state.authority_catch_up("game", &root, 1) {
        AuthorityCatchUp::Scoped {
            observed_generation,
            ..
        } => observed_generation,
        other => panic!("namespace spelling must not create lost coverage: {other:?}"),
    };
    for spelling in [&root, &canonical] {
        assert!(!state.toggle_scope_is_ready(
            "game",
            spelling,
            &[spelling.join("Alice/Skin").to_string_lossy().into_owned()]
        ));
        assert!(state.toggle_scope_is_ready(
            "game",
            spelling,
            &[spelling.join("Bob/Skin").to_string_lossy().into_owned()]
        ));
    }
    let mut scoped = applied_result("game");
    scoped.scan_scope = DiskReconcileScanScope::Scoped;
    state.record_result("game", &mut scoped);
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        1,
        observed_generation,
        &scoped,
        &[root.join("Alice").to_string_lossy().into_owned()]
    ));
    assert!(matches!(
        state.authority_catch_up("game", &root, 1),
        AuthorityCatchUp::Clean { .. }
    ));
    state.observe_authority_event(
        "game",
        1,
        &root,
        &[std::fs::canonicalize(temp.path())
            .unwrap()
            .join("OtherMods/Alice")],
        false,
    );
    assert!(matches!(
        state.authority_catch_up("game", &root, 1),
        AuthorityCatchUp::Full { .. }
    ));
}

#[test]
fn root_only_watcher_event_forces_full_catch_up() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).expect("create Mods root");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 3);
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled("game-1", &mods_root, 3, 0, &baseline, &[],));

    state.observe_authority_event(
        "game-1",
        3,
        &mods_root,
        std::slice::from_ref(&mods_root),
        false,
    );

    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 3),
        AuthorityCatchUp::Full { .. }
    ));
}

#[test]
fn watcher_gap_invalidates_an_otherwise_clean_authority_token() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).expect("create Mods root");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 3);
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled("game-1", &mods_root, 3, 0, &baseline, &[],));

    state.observe_authority_event("game-1", 3, &mods_root, &[], true);

    assert!(!state.trusted_regional_mutation_allowed("game-1", &mods_root));
    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 3),
        AuthorityCatchUp::Full { .. }
    ));
}

#[test]
fn excessive_dirty_roots_escalate_to_one_full_catch_up() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).expect("create Mods root");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 3);
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled("game-1", &mods_root, 3, 0, &baseline, &[],));
    let paths = (0..=super::state::MAX_SCOPED_DIRTY_ROOTS)
        .map(|index| mods_root.join(format!("Object {index}")).join("mod.ini"))
        .collect::<Vec<_>>();

    state.observe_authority_event("game-1", 3, &mods_root, &paths, false);

    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, 3),
        AuthorityCatchUp::Full { .. }
    ));
}

#[test]
fn trusted_rename_echo_is_consumed_and_commit_keeps_authority_clean() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    let old_path = mods_root.join("DISABLED Alice");
    let new_path = mods_root.join("Alice");
    std::fs::create_dir_all(&old_path).expect("source folder");
    let expected_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&old_path)
        .expect("source identity");
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&mods_root);
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, session.generation());
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game-1",
        &mods_root,
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    let authority = state
        .trusted_internal_mutation_evidence("game-1", &mods_root, session.generation())
        .expect("clean authority evidence");
    let echo_evidence = watcher.suppressor.expect_rename_echoes(
        "game-1",
        &session,
        [ExpectedRenameEcho {
            old_path: old_path.clone(),
            new_path: new_path.clone(),
            expected_identity,
        }],
    );

    std::fs::rename(&old_path, &new_path).expect("trusted rename");
    assert!(watcher
        .suppressor
        .commit_expected_rename_echoes(&echo_evidence));
    let kind = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
    assert!(watcher.suppressor.consume_expected_rename_echo(
        "game-1",
        &session,
        &kind,
        &[old_path, new_path],
    ));
    let mut committed = applied_result("game-1");
    committed.scan_scope = DiskReconcileScanScope::Scoped;
    state.record_result("game-1", &mut committed);
    assert!(state.mark_trusted_internal_mutation_reconciled(&authority, &committed, &[],));
    assert!(matches!(
        state.authority_catch_up("game-1", &mods_root, session.generation()),
        AuthorityCatchUp::Clean {
            reconcile_revision: 2,
            ..
        }
    ));
}

#[test]
fn split_rename_echoes_are_consumed_as_one_trusted_mutation() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    let old_path = mods_root.join("DISABLED Alice");
    let new_path = mods_root.join("Alice");
    std::fs::create_dir_all(&old_path).expect("source folder");
    let expected_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&old_path)
        .expect("source identity");
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&mods_root);
    let echo_evidence = watcher.suppressor.expect_rename_echoes(
        "game-1",
        &session,
        [ExpectedRenameEcho {
            old_path: old_path.clone(),
            new_path: new_path.clone(),
            expected_identity,
        }],
    );

    std::fs::rename(&old_path, &new_path).expect("trusted rename");
    assert!(watcher
        .suppressor
        .commit_expected_rename_echoes(&echo_evidence));
    assert!(watcher.suppressor.consume_expected_rename_echo(
        "game-1",
        &session,
        &EventKind::Modify(ModifyKind::Name(RenameMode::From)),
        std::slice::from_ref(&old_path),
    ));
    assert!(watcher.suppressor.consume_expected_rename_echo(
        "game-1",
        &session,
        &EventKind::Modify(ModifyKind::Name(RenameMode::To)),
        std::slice::from_ref(&new_path),
    ));
    assert!(!watcher.suppressor.consume_expected_rename_echo(
        "game-1",
        &session,
        &EventKind::Modify(ModifyKind::Name(RenameMode::To)),
        &[new_path],
    ));
}

#[test]
fn mismatched_identity_or_additional_rename_echo_dirties_authority() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    let old_path = mods_root.join("DISABLED Alice");
    let new_path = mods_root.join("Alice");
    std::fs::create_dir_all(&old_path).expect("source folder");
    let expected_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&old_path)
        .expect("source identity");
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&mods_root);
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, session.generation());
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game-1",
        &mods_root,
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    let echo_evidence = watcher.suppressor.expect_rename_echoes(
        "game-1",
        &session,
        [ExpectedRenameEcho {
            old_path: old_path.clone(),
            new_path: new_path.clone(),
            expected_identity: format!("{expected_identity}-stale"),
        }],
    );

    std::fs::rename(&old_path, &new_path).expect("trusted rename");
    assert!(!watcher
        .suppressor
        .commit_expected_rename_echoes(&echo_evidence));
    let additional_path = mods_root.join("Bob").join("mod.ini");
    let kind = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
    let mismatched_paths = vec![old_path.clone(), new_path.clone()];
    assert!(!watcher.suppressor.consume_expected_rename_echo(
        "game-1",
        &session,
        &kind,
        &mismatched_paths,
    ));
    state.observe_authority_event(
        "game-1",
        session.generation(),
        &mods_root,
        &mismatched_paths,
        false,
    );
    let paths = vec![old_path, new_path, additional_path];
    assert!(!watcher
        .suppressor
        .consume_expected_rename_echo("game-1", &session, &kind, &paths,));
    state.observe_authority_event("game-1", session.generation(), &mods_root, &paths, false);
    assert!(!state.trusted_regional_mutation_allowed("game-1", &mods_root));
}

#[test]
fn stale_watcher_session_cannot_consume_trusted_echo_evidence() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    let old_path = mods_root.join("DISABLED Alice");
    let new_path = mods_root.join("Alice");
    std::fs::create_dir_all(&old_path).expect("source folder");
    let expected_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&old_path)
        .expect("source identity");
    let watcher = WatcherState::new();
    let owner = watcher.begin_session(&mods_root);
    let stale = watcher.begin_session(&mods_root);
    let echo_evidence = watcher.suppressor.expect_rename_echoes(
        "game-1",
        &owner,
        [ExpectedRenameEcho {
            old_path: old_path.clone(),
            new_path: new_path.clone(),
            expected_identity,
        }],
    );

    std::fs::rename(&old_path, &new_path).expect("trusted rename");
    assert!(watcher
        .suppressor
        .commit_expected_rename_echoes(&echo_evidence));
    let kind = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
    assert!(!watcher.suppressor.consume_expected_rename_echo(
        "game-1",
        &stale,
        &kind,
        &[old_path.clone(), new_path.clone()],
    ));
    assert!(watcher.suppressor.consume_expected_rename_echo(
        "game-1",
        &owner,
        &kind,
        &[old_path, new_path],
    ));
}

#[test]
fn recorded_results_receive_monotonic_per_game_revisions() {
    let state = DiskReconcileState::new();
    let mut first = applied_result("game-1");
    let mut second = applied_result("game-1");

    state.record_result("game-1", &mut first);
    state.record_result("game-1", &mut second);

    assert_eq!(first.reconcile_revision, 1);
    assert_eq!(second.reconcile_revision, 2);
}

#[test]
fn completed_watcher_result_is_superseded_when_its_session_was_replaced() {
    let watcher = WatcherState::new();
    let root = std::path::Path::new("C:/Mods");
    let original_session = watcher.begin_session(root);
    watcher.begin_session(root);

    assert!(matches!(
        watcher_outcome_for_current_session(&watcher, &original_session, applied_result("game-1")),
        WatcherReconcileOutcome::Superseded
    ));
}

use crate::modules::games::api::domain::models::{GameType, ItemStatus};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::operation_lock::OperationLock;
use crate::test_utils::{
    init_test_db, insert_test_game, insert_test_mod, insert_test_object, TestGameFixture,
    TestModFixture, TestObjectFixture,
};

async fn seed_game_row(pool: &sqlx::SqlitePool, game_id: &str, mods_path: &std::path::Path) {
    insert_test_game(
        pool,
        &TestGameFixture {
            id: game_id,
            name: "Game",
            game_type: GameType::Gimi,
            path: mods_path.parent().unwrap().to_string_lossy().as_ref(),
            mods_path: Some(mods_path.to_string_lossy().as_ref()),
        },
    )
    .await
    .expect("game seed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn reconcile_disk_state_errors_when_game_is_not_registered() {
    let ctx = init_test_db().await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();

    let result = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: Arc::new(WatcherSuppressor::new(false)),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "missing-game".to_string(),
            DiskReconcileReason::ManualRepair,
            Vec::new(),
            false,
        ),
    )
    .await;

    let error = result.expect_err("unknown game must error").to_string();
    assert!(error.contains("not found for disk reconcile"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn reconcile_disk_state_reports_source_unavailable_for_missing_mods_path() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let missing_mods_path = temp.path().join("Missing Mods");
    seed_game_row(&ctx.pool, "game-1", &missing_mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();

    let result = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: Arc::new(WatcherSuppressor::new(false)),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::ManualRepair,
            Vec::new(),
            false,
        ),
    )
    .await
    .expect("source-unavailable is a result, not an error");

    assert_eq!(result.status, DiskReconcileStatus::SourceUnavailable);
    assert!(result
        .error_message
        .as_deref()
        .unwrap_or_default()
        .contains("unavailable"));
    assert!(!result.objects_changed);
    assert!(!result.folders_changed);
    assert!(!result.collections_changed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn superseded_initial_recovery_exits_before_scanning_or_recording_result() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let watcher = WatcherState::new();
    let operation_lock = OperationLock::new();
    let stale_generation = state.mark_initial_recovery_pending("game-1");
    let onboarding_generation = state.mark_initial_recovery_pending("game-1");

    let result = reconcile_disk_state_with_authority(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::StartupBoot,
            Vec::new(),
            true,
        )
        .for_initial_recovery(stale_generation),
        &watcher,
        &mods_path,
    )
    .await;

    assert!(matches!(
        result,
        Err(crate::shared::errors::AppError::Cancelled)
    ));
    assert!(state.initial_recovery_generation_is_pending("game-1", onboarding_generation));
    assert!(state.authoritative_result("game-1").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn authority_reconcile_preserves_readiness_and_repairs_focus_after_dropped_events() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&mods_path);
    state.begin_authority_session("game-1", &mods_path, session.generation());
    let operation_lock = OperationLock::new();
    let generation = state.mark_initial_recovery_pending("game-1");
    assert!(state
        .ensure_core_recovery_allows_preflight("game-1")
        .is_err());

    let baseline = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::StartupBoot,
            Vec::new(),
            true,
        ),
    )
    .await
    .expect("initial reconcile");
    assert!(state.mark_authority_reconciled(
        "game-1",
        &mods_path,
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    state.finish_initial_recovery(
        "game-1",
        generation,
        InitialRecoveryOutcome::Completed(Box::new(baseline)),
    );
    state
        .ensure_core_ready_for_mutation("game-1")
        .expect("ready");

    let result = reconcile_disk_state_with_authority(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::InternalMutation,
            Vec::new(),
            true,
        ),
        &watcher,
        &mods_path,
    )
    .await
    .expect("preflight reconcile");
    assert!(result.status.applied());
    state
        .ensure_core_ready_for_mutation("game-1")
        .expect("applied preflight must remain ready");

    let changed_path = mods_path.join("Alice").join("mod.ini");
    std::fs::create_dir_all(changed_path.parent().expect("mod parent"))
        .expect("create external mod");
    std::fs::write(&changed_path, "[TextureOverride]\nhash = abc\n").expect("write external mod");
    state.observe_authority_event(
        "game-1",
        session.generation(),
        &mods_path,
        std::slice::from_ref(&changed_path),
        false,
    );
    watcher.suppressor.mark_blanket_event_dropped(&session);
    assert!(state.ensure_core_ready_for_mutation("game-1").is_err());
    state
        .ensure_core_recovery_allows_preflight("game-1")
        .expect("dirty watcher can be repaired by preflight");
    let repaired = reconcile_disk_state_with_authority(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::WindowRefocused,
            vec![changed_path.to_string_lossy().into_owned()],
            false,
        ),
        &watcher,
        &mods_path,
    )
    .await
    .expect("dirty watcher catch-up");
    assert_eq!(repaired.reason, DiskReconcileReason::WindowRefocused);
    assert_eq!(repaired.scan_scope, DiskReconcileScanScope::Full);
    assert!(!watcher.suppressor.has_unrepaired_drops());
    state
        .ensure_core_ready_for_mutation("game-1")
        .expect("full catch-up must restore readiness");

    let replacement_root = temp.path().join("Replacement Mods");
    std::fs::create_dir_all(&replacement_root).expect("replacement root");
    watcher.begin_session(&replacement_root);
    let lost_authority = reconcile_disk_state_with_authority(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::InternalMutation,
            Vec::new(),
            true,
        ),
        &watcher,
        &mods_path,
    )
    .await
    .expect("disk projection itself succeeded");
    assert!(lost_authority.status.applied());
    assert!(lost_authority.warnings.iter().any(|warning| {
        warning.kind
            == crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileWarningKind::AuthorityPending
    }));
    assert!(state.ensure_core_ready_for_mutation("game-1").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn watcher_batch_with_128_events_in_one_root_uses_scoped_discovery() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let mod_path = mods_path.join("Alice").join("Blue");
    std::fs::create_dir_all(&mod_path).expect("mod directory");
    std::fs::write(mod_path.join("mod.ini"), "[TextureOverride]\nhash = abc\n").expect("mod ini");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;

    let changed_paths = (0..128)
        .map(|index| {
            mod_path
                .join(format!("asset-{index}.buf"))
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    let watcher_events = changed_paths
        .iter()
        .cloned()
        .map(ModWatchEvent::Modified)
        .collect::<Vec<_>>();
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();

    let result = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: Arc::new(WatcherSuppressor::new(false)),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::watcher_batch(
            "game-1".to_string(),
            &mods_path,
            changed_paths,
            &watcher_events,
        ),
    )
    .await
    .expect("watcher batch should reconcile");

    assert_eq!(result.scan_scope, DiskReconcileScanScope::Scoped);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn reconcile_disk_state_applies_new_disk_folders_end_to_end() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let terminal = mods_path.join("Alice").join("Blue Dress");
    std::fs::create_dir_all(&terminal).expect("mod folder");
    std::fs::write(
        terminal.join("mod.ini"),
        "[TextureOverrideAlice]\nhash = abc\n",
    )
    .expect("ini");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();

    let result = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: Arc::new(WatcherSuppressor::new(false)),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::OnboardingCompleted,
            Vec::new(),
            true,
        ),
    )
    .await
    .expect("reconcile should succeed");

    assert_eq!(result.status, DiskReconcileStatus::Applied);
    assert!(result.objects_changed);
    assert!(result.folders_changed);
    assert!(result.collections_changed);
    assert!(result.changed_roots.contains(&"Alice".to_string()));
    assert!(result.change_summary.has_user_visible_changes);

    let object_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM objects WHERE game_id = ?")
        .bind("game-1")
        .fetch_one(&ctx.pool)
        .await
        .expect("object count");
    let mod_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mods WHERE game_id = ?")
        .bind("game-1")
        .fetch_one(&ctx.pool)
        .await
        .expect("mod count");
    assert_eq!(object_count, 1);
    assert_eq!(mod_count, 1);

    let persisted_key: String =
        sqlx::query_scalar("SELECT folder_path_key FROM mods WHERE game_id = ?")
            .bind("game-1")
            .fetch_one(&ctx.pool)
            .await
            .expect("persisted mod key");
    assert_eq!(
        persisted_key,
        crate::shared::path_key::folder_path_key(
            "Alice/Blue Dress",
            Some(&mods_path.to_string_lossy())
        )
    );

    let repeat = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: Arc::new(WatcherSuppressor::new(false)),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::ManualRepair,
            Vec::new(),
            true,
        ),
    )
    .await
    .expect("unchanged full reconcile should succeed");
    assert!(!repeat.objects_changed);
    assert!(!repeat.folders_changed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
#[ignore = "manual isolated 100/1k/10k-folder end-to-end reconcile benchmark"]
async fn benchmark_onboarding_reconcile_fixtures() {
    struct TimingLogger;
    impl log::Log for TimingLogger {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Info
        }

        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata())
                && record
                    .args()
                    .to_string()
                    .starts_with("disk reconcile timing")
            {
                eprintln!("{}", record.args());
            }
        }

        fn flush(&self) {}
    }
    static TIMING_LOGGER: TimingLogger = TimingLogger;
    if log::set_logger(&TIMING_LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }

    for total_mods in [100_usize, 1_000, 10_000] {
        let ctx = init_test_db().await;
        let temp = tempfile::tempdir().expect("tempdir");
        let mods_path = temp.path().join("Mods");
        for mod_index in 0..total_mods {
            let terminal = mods_path
                .join(format!("Object {:03}", mod_index / 100))
                .join(format!("Mod {:03}", mod_index % 100));
            std::fs::create_dir_all(&terminal).expect("mod folder");
            std::fs::write(
                terminal.join("mod.ini"),
                "[TextureOverrideBenchmark]\nhash = abc\n",
            )
            .expect("ini");
        }
        seed_game_row(&ctx.pool, "game-1", &mods_path).await;
        let config = ConfigService::new_for_test(ctx.pool.clone());
        let state = DiskReconcileState::new();
        let operation_lock = OperationLock::new();
        let suppressor = Arc::new(WatcherSuppressor::new(false));
        let context = DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor,
            operation_lock: &operation_lock,
            progress_reporter: None,
        };
        let started = std::time::Instant::now();
        let result = reconcile_disk_state(
            context.clone(),
            DiskReconcileRequest::manual(
                "game-1".to_string(),
                DiskReconcileReason::OnboardingCompleted,
                Vec::new(),
                true,
            )
            .defer_overlay_sync(),
        )
        .await
        .expect("first reconcile");
        let first_elapsed = started.elapsed();
        assert!(result.status.applied());
        let mod_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mods WHERE game_id = ?")
            .bind("game-1")
            .fetch_one(&ctx.pool)
            .await
            .expect("mod count");
        assert_eq!(mod_count, total_mods as i64);

        let started = std::time::Instant::now();
        let repeat = reconcile_disk_state(
            context,
            DiskReconcileRequest::manual(
                "game-1".to_string(),
                DiskReconcileReason::ManualRepair,
                Vec::new(),
                true,
            )
            .defer_overlay_sync(),
        )
        .await
        .expect("repeat reconcile");
        assert!(repeat.status.applied());
        assert!(!repeat.folders_changed);
        assert!(!repeat.objects_changed);
        eprintln!(
            "onboarding_reconcile_{total_mods}: first={first_elapsed:?} repeat_full={:?} repeat_folders_changed={} repeat_objects_changed={}",
            started.elapsed(),
            repeat.folders_changed,
            repeat.objects_changed,
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn failed_request_does_not_leak_scope_or_path_hints_into_the_next_request() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let stale_old = mods_path.join("Alice").join("Old");
    let stale_new = mods_path.join("Alice").join("New");
    let bob = mods_path.join("Bob").join("Blue");
    std::fs::create_dir_all(&bob).expect("bob mod folder");
    std::fs::write(bob.join("mod.ini"), "[TextureOverrideBob]\nhash = abc\n").expect("bob ini");

    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let suppressor = Arc::new(WatcherSuppressor::new(false));

    let failed = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual_with_path_hints(
            "game-1".to_string(),
            DiskReconcileReason::InternalMutation,
            vec![
                stale_old.to_string_lossy().to_string(),
                stale_new.to_string_lossy().to_string(),
            ],
            vec![DiskReconcilePathHint {
                old_path: stale_old.to_string_lossy().to_string(),
                new_path: stale_new.to_string_lossy().to_string(),
                target_object_id: "stale-object".to_string(),
            }],
        ),
    )
    .await;
    assert!(failed.is_err(), "the unregistered game must fail");

    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let result = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor,
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::watcher_batch(
            "game-1".to_string(),
            &mods_path,
            vec![bob.to_string_lossy().to_string()],
            &[ModWatchEvent::Created(bob.to_string_lossy().to_string())],
        ),
    )
    .await
    .expect("the next independent request should reconcile");

    assert_eq!(result.changed_roots, vec!["Bob".to_string()]);
    assert!(result
        .path_updates
        .iter()
        .all(|update| !update.from.contains("Alice") && !update.to.contains("Alice")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serialized_public_requests_keep_their_own_watcher_events_and_path_hints() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let alice_old = mods_path.join("Alice").join("Old Blue");
    let alice = mods_path.join("Alice").join("Blue");
    let bob_old = mods_path.join("Bob").join("Old Red");
    let bob = mods_path.join("Bob").join("Red");
    for (folder, owner) in [(&alice_old, "Alice"), (&bob_old, "Bob")] {
        std::fs::create_dir_all(folder).expect("mod folder");
        std::fs::write(
            folder.join("mod.ini"),
            format!("[TextureOverride{owner}]\nhash = abc\n"),
        )
        .expect("mod ini");
    }
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    for (id, name) in [("alice-object", "Alice"), ("bob-object", "Bob")] {
        insert_test_object(
            &ctx.pool,
            &TestObjectFixture {
                id,
                game_id: "game-1",
                name,
                folder_path: name,
                object_type: "Character",
            },
        )
        .await
        .expect("object seed");
    }
    let mods_path_text = mods_path.to_string_lossy().to_string();
    for (id, object_id, name, folder_path) in [
        ("alice-mod", "alice-object", "Old Blue", "Alice/Old Blue"),
        ("bob-mod", "bob-object", "Old Red", "Bob/Old Red"),
    ] {
        insert_test_mod(
            &ctx.pool,
            &TestModFixture {
                id,
                game_id: "game-1",
                object_id: Some(object_id),
                actual_name: name,
                folder_path,
                status: ItemStatus::Enabled,
                is_safe: true,
                object_type: Some("Character"),
                mods_path: Some(&mods_path_text),
            },
        )
        .await
        .expect("mod seed");
        let source = mods_path.join(folder_path);
        let identity = crate::platform::fs::file_utils::filesystem_identity(&source)
            .expect("seed source identity");
        sqlx::query("UPDATE mods SET filesystem_identity = ? WHERE id = ?")
            .bind(identity)
            .bind(id)
            .execute(&ctx.pool)
            .await
            .expect("seed physical identity");
    }
    std::fs::rename(&alice_old, &alice).expect("rename Alice mod");
    std::fs::rename(&bob_old, &bob).expect("rename Bob mod");

    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let operation_guard = operation_lock.acquire().await.expect("operation lock");

    let mut alice_request = DiskReconcileRequest::watcher_batch(
        "game-1".to_string(),
        &mods_path,
        vec![
            alice_old.to_string_lossy().to_string(),
            alice.to_string_lossy().to_string(),
        ],
        &[ModWatchEvent::Renamed {
            from: alice_old.to_string_lossy().to_string(),
            to: alice.to_string_lossy().to_string(),
        }],
    );
    alice_request.path_hints = vec![DiskReconcilePathHint {
        old_path: alice_old.to_string_lossy().to_string(),
        new_path: alice.to_string_lossy().to_string(),
        target_object_id: "alice-object".to_string(),
    }];
    let mut bob_request = DiskReconcileRequest::watcher_batch(
        "game-1".to_string(),
        &mods_path,
        vec![
            bob_old.to_string_lossy().to_string(),
            bob.to_string_lossy().to_string(),
        ],
        &[ModWatchEvent::Renamed {
            from: bob_old.to_string_lossy().to_string(),
            to: bob.to_string_lossy().to_string(),
        }],
    );
    bob_request.path_hints = vec![DiskReconcilePathHint {
        old_path: bob_old.to_string_lossy().to_string(),
        new_path: bob.to_string_lossy().to_string(),
        target_object_id: "bob-object".to_string(),
    }];

    let first = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        alice_request,
    );
    tokio::pin!(first);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut first)
            .await
            .is_err(),
        "the first request should hold the game lease while operation lock is busy"
    );

    let second = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor,
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        bob_request,
    );
    drop(operation_guard);
    let (alice_result, bob_result) = tokio::join!(first, second);
    let alice_result = alice_result.expect("Alice request");
    let bob_result = bob_result.expect("Bob request");

    assert_eq!(alice_result.changed_roots, vec!["Alice".to_string()]);
    assert_eq!(bob_result.changed_roots, vec!["Bob".to_string()]);
    assert_eq!(alice_result.path_updates.len(), 1);
    assert!(alice_result.path_updates[0].from.contains("Alice"));
    assert!(alice_result.path_updates[0].to.contains("Alice"));
    assert_eq!(bob_result.path_updates.len(), 1);
    assert!(bob_result.path_updates[0].from.contains("Bob"));
    assert!(bob_result.path_updates[0].to.contains("Bob"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn dropped_blanket_events_upgrade_a_thumbnail_batch_to_full_reconcile() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    insert_test_object(
        &ctx.pool,
        &TestObjectFixture {
            id: "stale-bob",
            game_id: "game-1",
            name: "Bob",
            folder_path: "Bob",
            object_type: "Character",
        },
    )
    .await
    .expect("stale object");
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let watcher = WatcherState::new();
    let watcher_session = watcher.begin_session(&mods_path);
    let suppressor = watcher.suppressor.clone();
    suppressor.mark_blanket_event_dropped(&watcher_session);

    let result = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::watcher_batch(
            "game-1".to_string(),
            &mods_path,
            vec![mods_path
                .join("Alice")
                .join("preview.png")
                .to_string_lossy()
                .to_string()],
            &[ModWatchEvent::Modified(
                mods_path
                    .join("Alice")
                    .join("preview.png")
                    .to_string_lossy()
                    .to_string(),
            )],
        )
        .for_watcher_session(watcher_session),
    )
    .await
    .expect("repair reconcile");

    let stale_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM objects WHERE id = 'stale-bob'")
            .fetch_one(&ctx.pool)
            .await
            .expect("stale count");
    assert_eq!(result.status, DiskReconcileStatus::Applied);
    assert_eq!(result.scan_scope, DiskReconcileScanScope::Full);
    assert_eq!(stale_count, 0);
    assert!(!suppressor.has_unrepaired_drops());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn source_unavailable_watcher_reconcile_keeps_repair_pending() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let missing_mods_path = temp.path().join("Missing Mods");
    seed_game_row(&ctx.pool, "game-1", &missing_mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let watcher = WatcherState::new();
    let watcher_session = watcher.begin_session(&missing_mods_path);
    let suppressor = watcher.suppressor.clone();
    suppressor.mark_blanket_event_dropped(&watcher_session);

    let result = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::watcher_batch(
            "game-1".to_string(),
            &missing_mods_path,
            vec![missing_mods_path
                .join("preview.png")
                .to_string_lossy()
                .to_string()],
            &[ModWatchEvent::Modified(
                missing_mods_path
                    .join("preview.png")
                    .to_string_lossy()
                    .to_string(),
            )],
        )
        .for_watcher_session(watcher_session),
    )
    .await
    .expect("source unavailable is a result");

    assert_eq!(result.status, DiskReconcileStatus::SourceUnavailable);
    assert_eq!(result.scan_scope, DiskReconcileScanScope::None);
    assert!(suppressor.has_unrepaired_drops());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watcher_reconcile_superseded_while_waiting_for_game_lock_skips_the_scan() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&mods_path);
    let game_lock = state.lock_for_game("game-1");
    let game_guard = game_lock.lock().await;

    let reconcile = reconcile_disk_state_for_watcher(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::WatcherBatch,
            Vec::new(),
            true,
        ),
        &watcher,
        session,
    );
    tokio::pin!(reconcile);

    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut reconcile)
            .await
            .is_err(),
        "watcher reconcile should wait for the game lock"
    );
    watcher.begin_session(&mods_path);
    drop(game_guard);

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), &mut reconcile)
        .await
        .expect("watcher reconcile should finish after the game lock releases")
        .expect("superseded watcher request is not an error");
    assert!(matches!(outcome, WatcherReconcileOutcome::Superseded));
    assert!(state.authoritative_result("game-1").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watcher_reconcile_superseded_while_waiting_for_operation_lock_skips_the_scan() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&mods_path);
    let operation_guard = operation_lock.acquire().await.expect("operation lock");

    let reconcile = reconcile_disk_state_for_watcher(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::WatcherBatch,
            Vec::new(),
            true,
        ),
        &watcher,
        session,
    );
    tokio::pin!(reconcile);

    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut reconcile)
            .await
            .is_err(),
        "watcher reconcile should wait for the operation lock after it acquires the game lock"
    );
    watcher.begin_session(&mods_path);
    drop(operation_guard);

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), &mut reconcile)
        .await
        .expect("watcher reconcile should finish after the operation lock releases")
        .expect("superseded watcher request is not an error");
    assert!(matches!(outcome, WatcherReconcileOutcome::Superseded));
    assert!(state.authoritative_result("game-1").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconcile_waits_for_an_in_flight_filesystem_mutation() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let mutation_guard = operation_lock.acquire().await.expect("mutation lock");

    let reconcile = reconcile_disk_state(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor,
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::ManualRepair,
            Vec::new(),
            true,
        ),
    );
    tokio::pin!(reconcile);

    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut reconcile)
            .await
            .is_err(),
        "reconcile must not observe the filesystem mid-mutation"
    );

    drop(mutation_guard);
    let result = tokio::time::timeout(std::time::Duration::from_secs(2), &mut reconcile)
        .await
        .expect("reconcile should resume after mutation")
        .expect("reconcile should succeed");
    assert_eq!(result.status, DiskReconcileStatus::Applied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconcile_and_collection_apply_do_not_deadlock_on_inverted_locks() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    let disabled_mod = mods_path.join("Alice").join("DISABLED Blue Dress");
    std::fs::create_dir_all(&disabled_mod).expect("disabled mod folder");
    std::fs::write(
        disabled_mod.join("mod.ini"),
        "[TextureOverrideAlice]\nhash = abc\n",
    )
    .expect("ini");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    insert_test_object(
        &ctx.pool,
        &TestObjectFixture {
            id: "object-1",
            game_id: "game-1",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .expect("object seed");
    let mods_path_text = mods_path.to_string_lossy().to_string();
    insert_test_mod(
        &ctx.pool,
        &TestModFixture {
            id: "mod-1",
            game_id: "game-1",
            object_id: Some("object-1"),
            actual_name: "Blue Dress",
            folder_path: "Alice/DISABLED Blue Dress",
            status: ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_path_text),
        },
    )
    .await
    .expect("mod seed");

    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let game_lock = state.game_lock("game-1");
    let mut apply_context =
        crate::modules::collections::api::apply::apply_pipeline::ApplyContext::new(
            crate::modules::collections::api::collection::ApplyCollectionRequest {
                pool: &ctx.pool,
                game_id: "game-1",
                collection_id: "collection-1",
                capture_last_changes: false,
                mods_path: mods_path.clone(),
                suppressor: suppressor.clone(),
                ignore_missing: false,
                settings: config.get_settings(),
            },
        );
    apply_context.to_enable = vec![crate::shared::path_key::folder_path_key(
        "Alice/Blue Dress",
        Some(&mods_path_text),
    )];
    crate::modules::collections::api::apply::steps::batch_rename::prepare(&mut apply_context)
        .await
        .expect("prepare collection rename");

    // Match the collection command boundary: it owns the operation lease
    // before the pipeline reaches its inline per-game reconcile.
    let operation_guard = operation_lock.acquire().await.expect("operation lock");
    let start = Arc::new(tokio::sync::Barrier::new(2));
    let reconcile_start = start.clone();
    let reconcile = async {
        reconcile_start.wait().await;
        reconcile_disk_state(
            DiskReconcileContext {
                pool: &ctx.pool,
                config: &config,
                state: &state,
                watcher_suppressor: suppressor,
                operation_lock: &operation_lock,
                progress_reporter: None,
            },
            DiskReconcileRequest::manual(
                "game-1".to_string(),
                DiskReconcileReason::ManualRepair,
                Vec::new(),
                true,
            ),
        )
        .await
    };
    let apply = async {
        start.wait().await;

        // Do not start the inline apply reconcile until the public reconcile
        // demonstrably owns the game lease and is waiting on our operation
        // lease. Yielding is only scheduler cooperation, not timing input.
        while let Ok(guard) = game_lock.try_lock() {
            drop(guard);
            tokio::task::yield_now().await;
        }

        let result = crate::modules::collections::api::apply::steps::batch_rename::rename(
            &mut apply_context,
        )
        .await;
        drop(operation_guard);
        result
    };

    let (reconcile_result, apply_result) =
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(reconcile, apply)
        })
        .await
        .expect("reconcile/apply lock inversion must not deadlock");

    reconcile_result.expect("public reconcile should complete");
    apply_result.expect("collection apply rename should complete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconcile_under_existing_locks_keeps_the_operation_lease_owned_by_the_caller() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-1", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let game_lock = state.game_lock("game-1");
    let game_guard = game_lock.lock().await;
    let operation_guard = operation_lock.acquire().await.expect("operation lock");

    let result = reconcile_disk_state_under_locks(
        DiskReconcileContext {
            pool: &ctx.pool,
            config: &config,
            state: &state,
            watcher_suppressor: suppressor,
            operation_lock: &operation_lock,
            progress_reporter: None,
        },
        DiskReconcileRequest::manual(
            "game-1".to_string(),
            DiskReconcileReason::ManualRepair,
            Vec::new(),
            true,
        ),
        &game_guard,
        &operation_guard,
    )
    .await
    .expect("reconcile should succeed under caller-owned locks");

    assert_eq!(result.status, DiskReconcileStatus::Applied);
    assert!(
        operation_lock.acquire().await.is_err(),
        "the caller must still own the operation lease after reconcile"
    );

    drop(operation_guard);
    drop(game_guard);
    operation_lock
        .acquire()
        .await
        .expect("operation lease should be released by the caller");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconcile_under_mutation_lease_does_not_reacquire_or_release_either_lock() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_path = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_path).expect("mods root");
    seed_game_row(&ctx.pool, "game-lease", &mods_path).await;
    let config = ConfigService::new_for_test(ctx.pool.clone());
    let state = DiskReconcileState::new();
    let operation_lock = OperationLock::new();
    let watcher = WatcherState::new();
    let lease = state
        .acquire_mutation_lease("game-lease", &operation_lock)
        .await
        .expect("mutation lease");

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        super::entry::reconcile_disk_state_under_lease_with_authority(
            DiskReconcileContext {
                pool: &ctx.pool,
                config: &config,
                state: &state,
                watcher_suppressor: watcher.suppressor.clone(),
                operation_lock: &operation_lock,
                progress_reporter: None,
            },
            DiskReconcileRequest::manual(
                "game-lease".to_string(),
                DiskReconcileReason::ManualRepair,
                Vec::new(),
                true,
            ),
            &watcher,
            &mods_path,
            &lease,
        ),
    )
    .await
    .expect("under-lease reconcile must not deadlock")
    .expect("under-lease reconcile should succeed");

    assert_eq!(result.status, DiskReconcileStatus::Applied);
    assert!(
        operation_lock.acquire().await.is_err(),
        "terminal reconcile must leave the caller's mutation lease held"
    );
    drop(lease);
    operation_lock
        .acquire()
        .await
        .expect("dropping the lease should release the operation lock");
}

#[test]
fn mark_authority_reconciled_clears_dirty_roots_for_thumbnail_only_scope() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let mod_dir = root.join("Alice/Skin");
    std::fs::create_dir_all(&mod_dir).unwrap();
    let state = DiskReconcileState::new();
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&root);
    let generation = state.mark_initial_recovery_pending("game-thumb");
    state.begin_authority_session("game-thumb", &root, session.generation());
    let mut baseline = applied_result("game-thumb");
    state.record_result("game-thumb", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game-thumb",
        &root,
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    state.finish_initial_recovery(
        "game-thumb",
        generation,
        InitialRecoveryOutcome::Completed(Box::new(baseline)),
    );

    let thumb_path = mod_dir.join("preview.png");
    state.observe_authority_event(
        "game-thumb",
        session.generation(),
        &root,
        std::slice::from_ref(&thumb_path),
        false,
    );
    assert!(
        state.ensure_core_ready_for_mutation("game-thumb").is_err(),
        "dirty thumbnail root must block authority-dependent mutations until reconciled"
    );

    let observed_gen = state
        .authority_event_generation("game-thumb", session.generation())
        .expect("authority event generation");
    let mut thumb_result = applied_result("game-thumb");
    thumb_result.scan_scope = DiskReconcileScanScope::ThumbnailOnly;
    thumb_result.thumbnail_roots = vec!["Alice".to_string()];
    state.record_result("game-thumb", &mut thumb_result);

    let changed = vec![thumb_path.to_string_lossy().into_owned()];
    assert!(state.mark_authority_reconciled(
        "game-thumb",
        &root,
        session.generation(),
        observed_gen,
        &thumb_result,
        &changed,
    ));
    state
        .ensure_core_ready_for_mutation("game-thumb")
        .expect("ThumbnailOnly reconcile must clear dirty root on authority");
}

#[test]
fn authority_catch_up_keeps_dirty_paths_scoped_when_within_limit() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(mods_root.join("Alice/Skin")).expect("mod dir");
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, 1);
    let mut baseline = applied_result("game-1");
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled("game-1", &mods_root, 1, 0, &baseline, &[]));

    let changed = mods_root.join("Alice/Skin/mod.ini");
    state.observe_authority_event(
        "game-1",
        1,
        &mods_root,
        std::slice::from_ref(&changed),
        false,
    );

    match state.authority_catch_up("game-1", &mods_root, 1) {
        AuthorityCatchUp::Scoped { changed_paths, .. } => {
            assert_eq!(changed_paths.len(), 1);
        }
        other => panic!("expected scoped catch-up, got {other:?}"),
    }
}
