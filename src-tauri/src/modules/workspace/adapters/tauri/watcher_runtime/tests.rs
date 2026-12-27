use super::*;
use crate::modules::workspace::application::scanner::watcher::lifecycle::{
    activation_result_is_accepted, initial_activation_waits_for_barrier,
    pending_watcher_catch_up_plan, try_clean_activation_recovery_result,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::Duration;

#[tokio::test]
async fn canceled_idle_and_backoff_waits_leave_the_receiver_and_authority_live() {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState;

    for backoff in [false, true] {
        let root = tempfile::tempdir().expect("root");
        let watcher = WatcherState::new();
        let session = watcher.begin_session(root.path());
        let state = DiskReconcileState::new();
        state.begin_authority_session_with_coverage("game", root.path(), &session);
        let (sender, mut receiver) = WatchEventReceiver::test_channel();
        let retry_at = backoff.then(|| tokio::time::Instant::now() + Duration::from_secs(30));
        assert!(tokio::time::timeout(
            Duration::from_millis(10),
            wait_for_watcher_activity(&mut receiver, &session, retry_at),
        )
        .await
        .is_err());
        assert!(watcher.is_current_session(&session));
        assert!(watcher_identity_cache_failure(&session).is_none());
        assert_eq!(
            state.authority_event_generation("game", session.generation()),
            Some(0)
        );

        sender
            .send(ModWatchEvent::Modified("after-cancellation.ini".into()))
            .await
            .expect("receiver remains live");
        assert!(matches!(
            wait_for_watcher_activity(&mut receiver, &session, retry_at).await,
            WatcherWaitOutcome::Event(ModWatchEvent::Modified(path))
                if path == "after-cancellation.ini"
        ));
    }
}

#[tokio::test]
async fn wait_preserves_events_and_work_across_repeated_ready_races_and_closure() {
    let root = tempfile::tempdir().expect("root");
    let watcher = WatcherState::new();
    let session = watcher.begin_session(root.path());
    let (sender, mut receiver) = WatchEventReceiver::test_channel();
    for index in 0..32 {
        let path = format!("race-{index}.ini");
        session.request_work();
        sender
            .send(ModWatchEvent::Modified(path.clone()))
            .await
            .expect("event");
        let mut events = 0;
        let mut wakes = 0;
        for _ in 0..2 {
            match tokio::time::timeout(
                Duration::from_secs(1),
                wait_for_watcher_activity(&mut receiver, &session, None),
            )
            .await
            .expect("both ready sources must survive")
            {
                WatcherWaitOutcome::Event(ModWatchEvent::Modified(observed)) => {
                    assert_eq!(observed, path);
                    events += 1;
                }
                WatcherWaitOutcome::Work => wakes += 1,
                _ => panic!("unexpected wait outcome"),
            }
        }
        assert_eq!((events, wakes), (1, 1));
    }
    drop(sender);
    assert!(matches!(
        wait_for_watcher_activity(&mut receiver, &session, None).await,
        WatcherWaitOutcome::Closed
    ));
}

#[tokio::test]
async fn clean_work_wakes_preserve_the_original_backoff_deadline() {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState;

    let root = tempfile::tempdir().expect("root");
    let watcher = WatcherState::new();
    let session = watcher.begin_session(root.path());
    let state = DiskReconcileState::new();
    state.begin_authority_session_with_coverage("game", root.path(), &session);
    let mut baseline = startup_result("game");
    state.record_result("game", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game",
        root.path(),
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    let (_sender, mut receiver) = WatchEventReceiver::test_channel();
    let retry_at = tokio::time::Instant::now() + Duration::from_millis(100);
    for _ in 0..2 {
        session.request_work();
        assert!(matches!(
            wait_for_watcher_activity(&mut receiver, &session, Some(retry_at)).await,
            WatcherWaitOutcome::Work
        ));
        assert!(pending_activation_catch_up_plan(
            &state,
            watcher.suppressor.as_ref(),
            "game",
            root.path(),
            &session,
        )
        .is_none());
    }
    assert!(matches!(
        wait_for_watcher_activity(&mut receiver, &session, Some(retry_at)).await,
        WatcherWaitOutcome::Deadline
    ));
    assert!(tokio::time::Instant::now() >= retry_at);
}

#[tokio::test]
async fn ready_idle_wait_reconciles_suppressed_demand_after_last_guard_release_without_event() {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        try_reconcile_disk_state_for_prewarm, AuthorityCatchUp, DiskReconcileContext,
        DiskReconcileRequest, DiskReconcileState, InitialRecoveryOutcome, InitialRecoveryReadiness,
    };
    use crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason;
    use crate::modules::settings::api::config::ConfigService;
    use crate::modules::workspace::application::scanner::watcher::SuppressionGuard;
    use crate::platform::fs::operation_lock::OperationLock;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("Mods");
    std::fs::create_dir_all(root.join("Alice")).expect("object root");
    let root = std::fs::canonicalize(root).expect("canonical root");
    let db = init_test_db().await;
    insert_test_game(
        &db.pool,
        &TestGameFixture {
            id: "game",
            name: "Game",
            game_type: crate::modules::games::api::testing::domain::models::GameType::Gimi,
            path: temp.path().to_string_lossy().as_ref(),
            mods_path: Some(root.to_string_lossy().as_ref()),
        },
    )
    .await
    .expect("game");
    let config = ConfigService::new_for_test_async(db.pool.clone()).await;
    let state = DiskReconcileState::new();
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&root);
    state.begin_authority_session_with_coverage("game", &root, &session);
    let operation_lock = OperationLock::new();
    let context = DiskReconcileContext {
        pool: &db.pool,
        config: &config,
        state: &state,
        watcher_suppressor: watcher.suppressor.clone(),
        operation_lock: &operation_lock,
        progress_reporter: None,
    };
    let baseline = try_reconcile_disk_state_for_prewarm(
        context.clone(),
        DiskReconcileRequest::manual(
            "game".into(),
            DiskReconcileReason::StartupBoot,
            Vec::new(),
            true,
        )
        .for_watcher_session(session.clone()),
    )
    .await
    .expect("baseline")
    .expect("baseline lease");
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    let recovery = state.mark_initial_recovery_pending("game");
    state.finish_initial_recovery(
        "game",
        recovery,
        InitialRecoveryOutcome::Completed(Box::new(baseline.clone())),
    );
    assert_eq!(
        state.initial_recovery_readiness("game"),
        InitialRecoveryReadiness::Ready {
            generation: recovery
        },
    );
    let (_sender, mut receiver) = WatchEventReceiver::test_channel();
    let (waiting, ready) = tokio::sync::oneshot::channel();
    let consume = async {
        waiting.send(()).expect("idle receiver");
        loop {
            match wait_for_watcher_activity(&mut receiver, &session, None).await {
                WatcherWaitOutcome::Work => {
                    let Some(plan) = pending_activation_catch_up_plan(
                        &state,
                        watcher.suppressor.as_ref(),
                        "game",
                        &root,
                        &session,
                    ) else {
                        continue;
                    };
                    let result = try_reconcile_disk_state_for_prewarm(
                        context.clone(),
                        DiskReconcileRequest::manual(
                            "game".into(),
                            DiskReconcileReason::ManualRepair,
                            plan.changed_paths.clone(),
                            plan.force_full,
                        )
                        .defer_overlay_sync()
                        .for_watcher_session(session.clone()),
                    )
                    .await
                    .expect("wake reconcile")
                    .expect("nonblocking lease");
                    assert!(state.mark_authority_reconciled(
                        "game",
                        &root,
                        session.generation(),
                        plan.observed_generation,
                        &result,
                        &plan.changed_paths,
                    ));
                    break result;
                }
                _ => panic!("the receiver has no event or deadline"),
            }
        }
    };
    let mutate = async {
        ready.await.expect("receiver is idle");
        let first = SuppressionGuard::new(&watcher.suppressor);
        let last = SuppressionGuard::new(&watcher.suppressor);
        let mod_path = root.join("Alice/NewSkin");
        std::fs::create_dir(&mod_path).expect("new mod");
        let ini = mod_path.join("mod.ini");
        std::fs::write(&ini, "[TextureOverrideSkin]\nhash = deadbeef\n").expect("new INI");
        state.observe_authority_event("game", session.generation(), &root, &[ini], false);
        watcher.suppressor.mark_blanket_event_dropped(&session);
        drop(first);
        assert!(watcher
            .suppressor
            .load(std::sync::atomic::Ordering::Acquire));
        assert!(watcher.suppressor.pending_repair(&session).is_some());
        drop(last);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(consume, mutate)
    })
    .await
    .expect("last guard release must project without another event or refocus");
    assert!(result.status.applied());
    assert!(result.reconcile_revision > baseline.reconcile_revision);
    assert!(watcher.suppressor.pending_repair(&session).is_none());
    let count = db.mod_count("game").await.expect("projected mods");
    assert_eq!(count, 1);
    assert!(matches!(
        state.authority_catch_up("game", &root, session.generation()),
        AuthorityCatchUp::Clean { reconcile_revision, .. }
            if reconcile_revision == result.reconcile_revision
    ));
    assert_eq!(
        state
            .authoritative_result("game")
            .expect("authoritative result")
            .reconcile_revision,
        result.reconcile_revision,
    );
    assert!(operation_lock.try_acquire_for_reconcile().is_some());
    assert!(matches!(
        receiver.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty),
    ));
}

#[tokio::test]
async fn canceled_receiver_lifetime_finishes_pending_recovery() {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        DiskReconcileState, InitialRecoveryReadiness,
    };
    for backoff in [false, true] {
        let root = tempfile::tempdir().expect("owned root");
        let state = Arc::new(DiskReconcileState::new());
        let watcher = WatcherState::new();
        let session = watcher.begin_session(root.path());
        state.begin_authority_session_with_coverage("receiver", root.path(), &session);
        let generation = state.mark_initial_recovery_pending("receiver");
        let (started, ready) = tokio::sync::oneshot::channel();
        let receiver_state = Arc::clone(&state);
        let receiver_root = root.path().to_path_buf();
        let receiver_session = session.clone();
        let (_sender, mut events) = WatchEventReceiver::test_channel();
        let retry_at = backoff.then(|| tokio::time::Instant::now() + Duration::from_secs(30));
        let receiver = tokio::spawn(async move {
            let _lifetime = WatcherReceiverLifetime {
                state: receiver_state.as_ref(),
                game_id: "receiver",
                root: &receiver_root,
                session: receiver_session.generation(),
                activation: Some(WatcherActivation {
                    activation_generation: generation,
                    recovery_generation: generation,
                }),
                on_end: None,
            };
            started.send(()).expect("lifetime installed");
            wait_for_watcher_activity(&mut events, &receiver_session, retry_at).await;
        });
        ready.await.expect("receiver started");
        receiver.abort();
        assert!(receiver
            .await
            .expect_err("receiver canceled")
            .is_cancelled());
        assert_eq!(
            state.initial_recovery_readiness("receiver"),
            InitialRecoveryReadiness::Failed { generation }
        );
        assert_eq!(
            state.authority_event_generation("receiver", session.generation()),
            Some(1)
        );
        let mut late_result = startup_result("receiver");
        state.record_result("receiver", &mut late_result);
        assert!(!state.mark_authority_reconciled(
            "receiver",
            root.path(),
            session.generation(),
            1,
            &late_result,
            &[]
        ));
        assert!(state.ensure_core_ready_for_mutation("receiver").is_err());
    }
}

#[test]
fn retired_receiver_cannot_finish_a_successor_recovery() {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        DiskReconcileState, InitialRecoveryReadiness,
    };
    let root = tempfile::tempdir().expect("owned root");
    let state = DiskReconcileState::new();
    let watcher = WatcherState::new();
    let old = watcher.begin_session(root.path());
    state.begin_authority_session_with_coverage("receiver", root.path(), &old);
    let generation = state.mark_initial_recovery_pending("receiver");
    let lifetime = WatcherReceiverLifetime {
        state: &state,
        game_id: "receiver",
        root: root.path(),
        session: old.generation(),
        activation: Some(WatcherActivation {
            activation_generation: generation,
            recovery_generation: generation,
        }),
        on_end: None,
    };
    state.reset_initial_recovery("receiver");
    let successor_generation = state.mark_initial_recovery_pending("receiver");
    let successor = watcher.begin_session(root.path());
    state.begin_authority_session_with_coverage("receiver", root.path(), &successor);
    drop(lifetime);
    assert_eq!(
        state.initial_recovery_readiness("receiver"),
        InitialRecoveryReadiness::Syncing {
            generation: successor_generation
        }
    );
    assert_eq!(
        state.authority_event_generation("receiver", successor.generation()),
        Some(0)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn aborting_receiver_owner_releases_the_resolved_onboarding_claim() {
    use crate::modules::reconciliation::api::disk_reconcile::{
        onboarding_session::{ConsumedOnboardingSnapshot, OnboardingIndexingSessionStore},
        orchestrator::{DiskReconcileState, InitialRecoveryReadiness},
    };
    use crate::modules::settings::api::config::GameConfig;

    let temp = tempfile::tempdir().expect("root");
    let root = temp.path().join("Mods");
    std::fs::create_dir(&root).expect("mods root");
    let store = OnboardingIndexingSessionStore::new();
    let onboarding = store
        .begin(vec![GameConfig {
            id: "game".into(),
            name: "Game".into(),
            game_type: crate::modules::games::api::testing::domain::models::GameType::Gimi,
            instance_path: temp.path().to_path_buf(),
            mod_path: root.clone(),
            ready_to_move_path: None,
            launch_mode: Default::default(),
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }])
        .await
        .expect("onboarding snapshot");
    let (claimed, claim_guard) = store
        .claim_for_activation("game")
        .expect("activation claim");
    let ConsumedOnboardingSnapshot::Snapshot(snapshot_lease) =
        claimed.resolve().await.expect("resolved raw snapshot")
    else {
        panic!("unchanged snapshot must retain its raw lease");
    };
    assert!(snapshot_lease.matches_root(&root));
    assert!(store.is_claimed_by_activation(&onboarding.session_id, "game"));
    let state = Arc::new(DiskReconcileState::new());
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&root);
    state.begin_authority_session_with_coverage("game", &root, &session);
    let recovery = state.mark_initial_recovery_pending("game");
    let receiver_state = Arc::clone(&state);
    let generation = session.generation();
    let (started, ready) = tokio::sync::oneshot::channel();
    let owner = tokio::spawn(async move {
        let _lifetime = WatcherReceiverLifetime {
            state: receiver_state.as_ref(),
            game_id: "game",
            root: &root,
            session: generation,
            activation: Some(WatcherActivation {
                activation_generation: recovery,
                recovery_generation: recovery,
            }),
            on_end: None,
        };
        let _claim_guard = claim_guard;
        let _snapshot_lease = snapshot_lease;
        started.send(()).expect("owner started");
        std::future::pending::<()>().await;
    });
    ready
        .await
        .expect("raw snapshot and claim are held by the receiver owner");
    let wait_for_release = store.wait_for_activation_claim(&onboarding.session_id, "game");
    tokio::pin!(wait_for_release);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut wait_for_release)
            .await
            .is_err()
    );
    owner.abort();
    assert!(owner.await.expect_err("owner canceled").is_cancelled());
    tokio::time::timeout(Duration::from_secs(1), &mut wait_for_release)
        .await
        .expect("background claim waiter resumes after task cancellation");
    assert!(!store.is_claimed_by_activation(&onboarding.session_id, "game"));
    assert_eq!(
        state.initial_recovery_readiness("game"),
        InitialRecoveryReadiness::Failed {
            generation: recovery
        },
    );
    assert_eq!(
        state.authority_event_generation("game", generation),
        Some(1)
    );
    let mut late_result = startup_result("game");
    state.record_result("game", &mut late_result);
    assert!(!state.mark_authority_reconciled(
        "game",
        &temp.path().join("Mods"),
        generation,
        1,
        &late_result,
        &[]
    ));
    assert!(state.ensure_core_ready_for_mutation("game").is_err());
    store.cancel(&onboarding.session_id).expect("cleanup");
}

#[tokio::test]
async fn canceled_reconcile_releases_owned_leases_and_allows_the_next_ordinary_batch() {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        reconcile_disk_state_for_watcher, try_reconcile_disk_state_for_prewarm,
        DiskReconcileContext, DiskReconcileRequest, DiskReconcileState,
    };
    use crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason;
    use crate::modules::settings::api::config::ConfigService;
    use crate::platform::fs::operation_lock::OperationLock;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    let temp = tempfile::tempdir().expect("root");
    let root = temp.path().join("Mods");
    let mod_path = root.join("Alice/NewSkin");
    std::fs::create_dir_all(&mod_path).expect("mod root");
    std::fs::write(
        mod_path.join("mod.ini"),
        "[TextureOverrideSkin]\nhash = deadbeef\n",
    )
    .expect("mod INI");
    let root = std::fs::canonicalize(root).expect("canonical root");
    let db = init_test_db().await;
    insert_test_game(
        &db.pool,
        &TestGameFixture {
            id: "game",
            name: "Game",
            game_type: crate::modules::games::api::testing::domain::models::GameType::Gimi,
            path: temp.path().to_string_lossy().as_ref(),
            mods_path: Some(root.to_string_lossy().as_ref()),
        },
    )
    .await
    .expect("game");
    let config = ConfigService::new_for_test_async(db.pool.clone()).await;
    for waiting_for_operation in [false, true] {
        let state = DiskReconcileState::new();
        let watcher = WatcherState::new();
        let session = watcher.begin_session(&root);
        state.begin_authority_session_with_coverage("game", &root, &session);
        state.observe_authority_event(
            "game",
            session.generation(),
            &root,
            &[root.join("Alice")],
            false,
        );
        watcher.suppressor.mark_blanket_event_dropped(&session);
        let observed = state.authority_event_generation("game", session.generation());
        let operation_lock = OperationLock::new();
        let held_game = if waiting_for_operation {
            None
        } else {
            Some(state.try_game_guard("game").expect("foreground game lease"))
        };
        let held_operation = if waiting_for_operation {
            Some(
                operation_lock
                    .acquire()
                    .await
                    .expect("foreground operation"),
            )
        } else {
            None
        };
        let context = DiskReconcileContext {
            pool: &db.pool,
            config: &config,
            state: &state,
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: &operation_lock,
            progress_reporter: None,
        };
        let mut reconcile = Box::pin(reconcile_disk_state_for_watcher(
            context.clone(),
            DiskReconcileRequest::manual(
                "game".into(),
                DiskReconcileReason::WatcherBatch,
                Vec::new(),
                true,
            ),
            &watcher,
            session.clone(),
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut reconcile)
                .await
                .is_err()
        );
        assert!(state.try_game_guard("game").is_none());
        drop(reconcile);
        assert_eq!(
            state.try_game_guard("game").is_some(),
            waiting_for_operation
        );
        assert_eq!(
            operation_lock.try_acquire_for_reconcile().is_some(),
            !waiting_for_operation
        );
        assert!(state.authoritative_result("game").is_none());
        assert_eq!(
            state.authority_event_generation("game", session.generation()),
            observed
        );
        assert!(watcher.suppressor.pending_repair(&session).is_some());
        drop(held_game);
        drop(held_operation);

        let batch = vec![ModWatchEvent::Created(
            root.join("Alice/NewSkin").to_string_lossy().into_owned(),
        )];
        let paths = crate::modules::reconciliation::api::disk_reconcile::watcher_batch::collect_changed_paths(&batch);
        let result = try_reconcile_disk_state_for_prewarm(
            context,
            DiskReconcileRequest::watcher_batch("game".into(), &root, paths.clone(), &batch)
                .for_watcher_session(session.clone()),
        )
        .await
        .expect("ordinary projection after cancellation")
        .expect("ordinary nonblocking lease");
        assert!(result.status.applied());
        assert!(
            state.try_game_guard("game").is_some()
                && operation_lock.try_acquire_for_reconcile().is_some(),
            "ordinary projection returns with both leases released before runtime work can enqueue",
        );
        assert!(state.mark_authority_reconciled(
            "game",
            &root,
            session.generation(),
            observed.expect("observed generation"),
            &result,
            &paths,
        ));
        let count = db
            .mod_count("game")
            .await
            .expect("ordinary projection rows");
        assert_eq!(count, 1);
    }
}

async fn assert_created_event(
    receiver: &mut crate::modules::workspace::application::scanner::watcher::WatchEventReceiver,
    expected: &Path,
) {
    std::fs::write(expected, "content").expect("write watched file");
    let expected = expected.to_string_lossy().to_string();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match receiver.recv().await {
                Some(ModWatchEvent::Created(path)) if path == expected => break,
                Some(_) => continue,
                None => panic!("installed watcher event channel closed"),
            }
        }
    })
    .await
    .expect("installed watcher should deliver created event");
}

fn build_real_watcher(
    state: &WatcherState,
    root: &Path,
    session: WatcherSession,
) -> Result<
    (
        crate::modules::workspace::application::scanner::watcher::ModWatcher,
        crate::modules::workspace::application::scanner::watcher::WatchEventReceiver,
    ),
    ScannerError,
> {
    crate::modules::workspace::application::scanner::watcher::watch_mod_directory(
        root,
        state.suppressor.clone(),
        session,
    )
}

fn startup_result(
    game_id: &str,
) -> crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult {
    use crate::modules::reconciliation::api::disk_reconcile::types::{
        DiskReconcileReason, DiskReconcileScanScope, DiskReconcileStatus,
    };
    crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult {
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

#[tokio::test]
async fn current_reuse_rejects_replaced_runtime_parent_with_unbound_ready_gate() {
    use crate::modules::mutation::api::MutationCoordinator;
    use crate::modules::mutation::journal::OperationJournal;
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        DiskReconcileState, InitialRecoveryOutcome,
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path().join("Mods");
    let importer = temp.path().join("Importer");
    std::fs::create_dir(&root).expect("mods");
    std::fs::create_dir(&importer).expect("importer");
    let runtime = importer.join("d3dx.ini");
    let watcher = WatcherState::new();
    let (session, _receiver, _) = replace_watcher(&watcher, &root, Some(&runtime), |session| {
            crate::modules::workspace::application::scanner::watcher::watch_mod_directory_with_runtime_config(
                &root,
                Some(&runtime),
                watcher.suppressor.clone(),
                session,
            )
        })
        .expect("installed coverage");
    let state = DiskReconcileState::new();
    state.begin_authority_session_with_coverage("game", &root, &session);
    let mut baseline = startup_result("game");
    state.record_result("game", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        0,
        &baseline,
        &[]
    ));
    let recovery = state.mark_initial_recovery_pending("game");
    assert!(state.finish_initial_recovery(
        "game",
        recovery,
        InitialRecoveryOutcome::Completed(Box::new(baseline))
    ));
    let generation = state.begin_activation(Some("game".into()));
    let coordinator = MutationCoordinator::with_lock(
        crate::platform::fs::operation_lock::OperationLock::new(),
        Arc::new(OperationJournal::open(temp.path().join("journal.json"), 100).expect("journal")),
    );
    assert!(prepare_current_activation_reuse(
        &state,
        &watcher,
        &coordinator,
        "game",
        &root,
        &runtime,
        generation
    )
    .is_some());
    std::fs::rename(&importer, temp.path().join("RetiredImporter"))
        .expect("replace runtime parent");
    std::fs::create_dir(&importer).expect("new importer");
    assert!(
        prepare_current_activation_reuse(
            &state,
            &watcher,
            &coordinator,
            "game",
            &root,
            &runtime,
            generation
        )
        .is_none(),
        "same lexical runtime path cannot reuse coverage of the previous physical parent"
    );
    assert!(watcher.is_current_session(&session));
}

#[tokio::test]
async fn startup_same_game_reuse_keeps_installed_session_and_acceptance_lease() {
    use crate::modules::mutation::api::MutationCoordinator;
    use crate::modules::mutation::journal::OperationJournal;
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        DiskReconcileState, InitialRecoveryOutcome, InitialRecoveryReadiness,
    };
    use crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileScanScope;

    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("Mods");
    std::fs::create_dir(&root).expect("mods");
    let runtime = temp.path().join("d3dx.ini");
    let watcher = WatcherState::new();
    let (session, mut receiver, _) =
            replace_watcher(&watcher, &root, Some(&runtime), |session| {
                crate::modules::workspace::application::scanner::watcher::watch_mod_directory_with_runtime_config(
                    &root,
                    Some(&runtime),
                    watcher.suppressor.clone(),
                    session,
                )
            })
            .expect("startup watcher");
    let state = DiskReconcileState::new();
    state.begin_authority_session_with_coverage("game", &root, &session);
    let mut baseline = startup_result("game");
    state.record_result("game", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        0,
        &baseline,
        &[]
    ));
    let recovery = state.mark_initial_recovery_pending_for_root("game", &root, &runtime);
    state.finish_initial_recovery(
        "game",
        recovery,
        InitialRecoveryOutcome::Completed(Box::new(baseline.clone())),
    );
    let generation = state.begin_activation(Some("game".to_string()));
    let coordinator = MutationCoordinator::with_lock(
        crate::platform::fs::operation_lock::OperationLock::new(),
        Arc::new(OperationJournal::open(temp.path().join("journal.json"), 100).expect("journal")),
    );
    let reused = prepare_current_activation_reuse(
        &state,
        &watcher,
        &coordinator,
        "game",
        &root,
        &runtime,
        generation,
    )
    .expect("reuse installed startup coverage");
    assert_eq!(reused.session(), &session);
    assert_eq!(reused.activation().recovery_generation, recovery);
    assert_eq!(
        reused.result().reconcile_revision,
        baseline.reconcile_revision
    );
    assert_eq!(reused.result().scan_scope, DiskReconcileScanScope::None);
    assert_eq!(
        state.initial_recovery_readiness("game"),
        InitialRecoveryReadiness::Ready {
            generation: recovery
        }
    );
    assert!(
        coordinator
            .inner_lock()
            .try_acquire_for_reconcile()
            .is_none(),
        "publication owns the acceptance lease"
    );
    assert!(watcher.is_current_session(&session));
    drop(reused);
    assert!(
        watcher
            .inactive_watcher_session("game", &root, Some(&runtime))
            .is_none(),
        "the previous inactive-only gate would reject this installed startup watcher"
    );
    let foreground = coordinator
        .inner_lock()
        .acquire()
        .await
        .expect("foreground lease");
    assert!(prepare_current_activation_reuse(
        &state,
        &watcher,
        &coordinator,
        "game",
        &root,
        &runtime,
        generation
    )
    .is_none());
    assert_eq!(
        state
            .joinable_initial_recovery_binding("game", &root, &runtime)
            .map(|(generation, _)| generation),
        Some(recovery),
        "a completed physical owner remains joinable while foreground work holds acceptance"
    );
    drop(foreground);
    assert_created_event(&mut receiver, &root.join("during-reuse.ini")).await;

    assert!(prepare_current_activation_reuse(
        &state,
        &watcher,
        &coordinator,
        "game",
        &root,
        &temp.path().join("other.ini"),
        generation
    )
    .is_none());
    let newer = state.begin_activation(Some("game".to_string()));
    assert!(
        prepare_current_activation_reuse(
            &state,
            &watcher,
            &coordinator,
            "game",
            &root,
            &runtime,
            generation
        )
        .is_none(),
        "stale generation cannot reuse"
    );
    state.observe_authority_event(
        "game",
        session.generation(),
        &root,
        &[root.join("Changed")],
        false,
    );
    assert!(
        prepare_current_activation_reuse(
            &state,
            &watcher,
            &coordinator,
            "game",
            &root,
            &runtime,
            newer
        )
        .is_none(),
        "dirty evidence prevents reuse"
    );
    assert!(watcher.is_current_session(&session));
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        state
            .authority_event_generation("game", session.generation())
            .expect("observed"),
        &baseline,
        &[root.join("Changed").to_string_lossy().into_owned()]
    ));
    watcher.suppressor.mark_blanket_event_dropped(&session);
    assert!(
        prepare_current_activation_reuse(
            &state,
            &watcher,
            &coordinator,
            "game",
            &root,
            &runtime,
            newer
        )
        .is_none(),
        "suppressor repair cannot be hidden by current-session reuse"
    );
}

#[tokio::test]
async fn current_activation_reuse_rejects_replaced_root_and_missing_watcher() {
    use crate::modules::mutation::api::MutationCoordinator;
    use crate::modules::mutation::journal::OperationJournal;
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        DiskReconcileState, InitialRecoveryOutcome,
    };
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("Mods");
    std::fs::create_dir(&root).expect("mods");
    let runtime = temp.path().join("d3dx.ini");
    let watcher = WatcherState::new();
    let (session, _receiver, _) = replace_watcher(&watcher, &root, Some(&runtime), |session| {
            crate::modules::workspace::application::scanner::watcher::watch_mod_directory_with_runtime_config(
                &root,
                Some(&runtime),
                watcher.suppressor.clone(),
                session,
            )
        })
        .expect("watcher");
    let state = DiskReconcileState::new();
    state.begin_authority_session_with_coverage("game", &root, &session);
    let mut baseline = startup_result("game");
    state.record_result("game", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        0,
        &baseline,
        &[]
    ));
    let recovery = state.mark_initial_recovery_pending("game");
    let generation = state.begin_activation(Some("game".into()));
    let coordinator = MutationCoordinator::with_lock(
        crate::platform::fs::operation_lock::OperationLock::new(),
        Arc::new(OperationJournal::open(temp.path().join("journal.json"), 100).expect("journal")),
    );
    assert!(
        prepare_current_activation_reuse(
            &state,
            &watcher,
            &coordinator,
            "game",
            &root,
            &runtime,
            generation
        )
        .is_none(),
        "a clean snapshot without completed recovery cannot reuse"
    );
    state.finish_initial_recovery(
        "game",
        recovery,
        InitialRecoveryOutcome::Completed(Box::new(baseline)),
    );
    let installed = lock(&watcher.watcher).take().expect("installed");
    assert!(
        prepare_current_activation_reuse(
            &state,
            &watcher,
            &coordinator,
            "game",
            &root,
            &runtime,
            generation
        )
        .is_none(),
        "a published session without a native watcher cannot reuse"
    );
    *lock(&watcher.watcher) = Some(installed);
    std::fs::rename(&root, temp.path().join("RetiredMods")).expect("move original root");
    std::fs::create_dir(&root).expect("replacement root");
    assert!(
        prepare_current_activation_reuse(
            &state,
            &watcher,
            &coordinator,
            "game",
            &root,
            &runtime,
            generation
        )
        .is_none(),
        "same path cannot rebind a replacement physical root"
    );
    assert!(watcher.is_current_session(&session));
}

#[tokio::test]
async fn activation_ready_rechecks_actual_cache_after_reuse_capture() {
    use crate::modules::mutation::api::MutationCoordinator;
    use crate::modules::mutation::journal::OperationJournal;
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        DiskReconcileState, InitialRecoveryOutcome,
    };

    let temp = tempfile::tempdir().expect("root");
    let root = temp.path().join("Mods");
    std::fs::create_dir(&root).expect("mods");
    let runtime = temp.path().join("d3dx.ini");
    let watcher = WatcherState::new();
    let (session, _receiver, _) = replace_watcher(&watcher, &root, Some(&runtime), |session| {
            crate::modules::workspace::application::scanner::watcher::watch_mod_directory_with_runtime_config(
                &root, Some(&runtime), watcher.suppressor.clone(), session,
            )
        })
        .expect("watcher");
    let state = DiskReconcileState::new();
    state.begin_authority_session_with_coverage("game", &root, &session);
    let mut baseline = startup_result("game");
    state.record_result("game", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    let recovery = state.mark_initial_recovery_pending("game");
    state.finish_initial_recovery(
        "game",
        recovery,
        InitialRecoveryOutcome::Completed(Box::new(baseline)),
    );
    let activation = state.begin_activation(Some("game".into()));
    let coordinator = MutationCoordinator::with_lock(
        crate::platform::fs::operation_lock::OperationLock::new(),
        Arc::new(OperationJournal::open(temp.path().join("journal.json"), 100).expect("journal")),
    );
    let captured = prepare_current_activation_reuse(
        &state,
        &watcher,
        &coordinator,
        "game",
        &root,
        &runtime,
        activation,
    )
    .expect("captured reuse");
    let publication_allowed = || {
        activation_publication_allowed(captured.result(), || {
            activation_result_is_accepted(
                &state,
                watcher.suppressor.as_ref(),
                &coordinator,
                "game",
                &root,
                captured.session(),
                captured.result(),
            )
        })
    };
    assert!(publication_allowed());
    session
        .identity_cache_validity()
        .store(false, std::sync::atomic::Ordering::Release);
    assert!(watcher.is_current_session(captured.session()));
    assert!(coordinator
        .inner_lock()
        .try_acquire_for_reconcile()
        .is_none());
    assert!(
        !publication_allowed(),
        "Ready must reject invalidation of the actual captured resource under its held lease",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn superseded_activation_retry_preserves_dirty_plan_and_projects_receiver_events() {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        try_reconcile_disk_state_for_prewarm, AuthorityCatchUp, DiskReconcileContext,
        DiskReconcileRequest, DiskReconcileState,
    };
    use crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason;
    use crate::modules::settings::api::config::ConfigService;
    use crate::platform::fs::operation_lock::OperationLock;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("Mods");
    std::fs::create_dir_all(root.join("Alice")).expect("object root");
    let root = std::fs::canonicalize(&root).expect("canonical root");
    let db = init_test_db().await;
    insert_test_game(
        &db.pool,
        &TestGameFixture {
            id: "game",
            name: "Game",
            game_type: crate::modules::games::api::testing::domain::models::GameType::Gimi,
            path: temp.path().to_string_lossy().as_ref(),
            mods_path: Some(root.to_string_lossy().as_ref()),
        },
    )
    .await
    .expect("game");
    let config = ConfigService::new_for_test_async(db.pool.clone()).await;
    let state = Arc::new(DiskReconcileState::new());
    let watcher = WatcherState::new();
    let (session, mut receiver, _) = replace_watcher(&watcher, &root, None, |session| {
            let observed_state = state.clone();
            let observed_root = root.clone();
            let generation = session.generation();
            crate::modules::workspace::application::scanner::watcher::watch_mod_directory_with_runtime_config_and_observer(
                &root,
                None,
                watcher.suppressor.clone(),
                session,
                Some(Arc::new(move |paths, _, lost| {
                    observed_state.observe_authority_event(
                        "game",
                        generation,
                        &observed_root,
                        paths,
                        lost,
                    );
                })),
            )
        })
        .expect("watcher");
    state.begin_authority_session_with_coverage("game", &root, &session);
    let operation_lock = OperationLock::new();
    let context = DiskReconcileContext {
        pool: &db.pool,
        config: &config,
        state: state.as_ref(),
        watcher_suppressor: watcher.suppressor.clone(),
        operation_lock: &operation_lock,
        progress_reporter: None,
    };
    let baseline = try_reconcile_disk_state_for_prewarm(
        context.clone(),
        DiskReconcileRequest::manual(
            "game".into(),
            DiskReconcileReason::StartupBoot,
            Vec::new(),
            true,
        )
        .for_watcher_session(session.clone()),
    )
    .await
    .expect("baseline")
    .expect("baseline lease");
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        0,
        &baseline,
        &[]
    ));
    let recovery = state.mark_initial_recovery_pending("game");
    let generation = state.begin_activation(Some("game".into()));
    let mut duty = Some(WatcherActivation {
        activation_generation: generation,
        recovery_generation: recovery,
    });
    let mut activation_recovery_pending = true;
    let mut pending_catch_up = None;
    let mut retry_after = Some(tokio::time::Instant::now() + Duration::from_secs(30));
    let authority = WatcherAuthorityContext {
        state: &state,
        suppressor: watcher.suppressor.as_ref(),
        game_id: "game",
        mods_root: &root,
        session: &session,
    };
    assert!(!authority.retire_publication(
        &mut duty,
        &mut activation_recovery_pending,
        &mut pending_catch_up,
        &mut retry_after
    ));
    assert!(retry_after.is_some());
    state.observe_authority_event(
        "game",
        session.generation(),
        &root,
        &[root.join("Alice")],
        false,
    );
    pending_catch_up = pending_activation_catch_up_plan(
        &state,
        watcher.suppressor.as_ref(),
        "game",
        &root,
        &session,
    );
    state.begin_activation(Some("game".into()));
    assert!(authority.retire_publication(
        &mut duty,
        &mut activation_recovery_pending,
        &mut pending_catch_up,
        &mut retry_after
    ));
    assert!(duty.is_none());
    assert!(!activation_recovery_pending);
    assert!(
        retry_after.is_none(),
        "the obsolete publication-only timer must be cleared"
    );
    assert!(watcher.is_current_session(&session));
    let retained = pending_catch_up
        .take()
        .expect("dirty plan survives retirement");
    assert!(!retained.force_full);
    assert_eq!(
        retained.changed_paths,
        vec![root.join("Alice").to_string_lossy().into_owned()]
    );
    let repaired = try_reconcile_disk_state_for_prewarm(
        context.clone(),
        DiskReconcileRequest::manual(
            "game".into(),
            DiskReconcileReason::ManualRepair,
            retained.changed_paths.clone(),
            retained.force_full,
        )
        .for_watcher_session(session.clone()),
    )
    .await
    .expect("retained retry")
    .expect("retry lease");
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        retained.observed_generation,
        &repaired,
        &retained.changed_paths
    ));

    let new_mod = root.join("Alice/NewSkin");
    std::fs::create_dir(&new_mod).expect("new mod");
    let ini = new_mod.join("mod.ini");
    std::fs::write(&ini, "[TextureOverrideSkin]\nhash = deadbeef\n").expect("new ini");
    let batch = tokio::time::timeout(Duration::from_secs(3), async {
            let mut events = Vec::new();
            loop {
                let event = receiver.recv().await.expect("retained receiver");
                let observed_ini = matches!(&event, ModWatchEvent::Created(path) | ModWatchEvent::Modified(path) if Path::new(path) == ini);
                events.push(event);
                if observed_ini { break; }
            }
            while let Ok(event) = receiver.try_recv() { events.push(event); }
            events
        }).await.expect("new event must reach retained receiver");
    let paths =
        crate::modules::reconciliation::api::disk_reconcile::watcher_batch::collect_changed_paths(
            &batch,
        );
    let observed = state
        .authority_event_generation("game", session.generation())
        .expect("observed generation");
    let projected = try_reconcile_disk_state_for_prewarm(
        context,
        DiskReconcileRequest::watcher_batch("game".into(), &root, paths.clone(), &batch)
            .for_watcher_session(session.clone()),
    )
    .await
    .expect("receiver event reconcile")
    .expect("event lease");
    assert!(projected.reconcile_revision > repaired.reconcile_revision);
    assert!(state.mark_authority_reconciled(
        "game",
        &root,
        session.generation(),
        observed,
        &projected,
        &paths
    ));
    let mod_count = db.mod_count("game").await.expect("projected mods");
    assert_eq!(
        mod_count, 1,
        "native observation reaches disk projection after old activation retirement"
    );
    assert!(
        matches!(state.authority_catch_up("game", &root, session.generation()), AuthorityCatchUp::Clean { reconcile_revision, .. } if reconcile_revision == projected.reconcile_revision)
    );
}

#[tokio::test]
async fn slow_inactive_prewarm_does_not_block_activation() {
    let state =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        );
    let guard = state.activation_guard().await;
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let prewarm = tokio::time::timeout(
        INACTIVE_PREWARM_BUDGET,
        prewarm_without_activation_guard(guard, async move {
            started_tx.send(()).expect("activation waiter");
            std::future::pending::<()>().await;
        }),
    );
    let switch = async {
        started_rx.await.expect("prewarm should start");
        tokio::time::timeout(Duration::from_millis(100), state.activation_guard())
            .await
            .is_ok()
    };
    let (expired, switch_acquired_lease) = tokio::join!(prewarm, switch);
    assert!(expired.is_err());
    assert!(switch_acquired_lease);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inactive_watcher_takeover_keeps_a_buffered_debounce_event() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let state = WatcherState::new();
    let session = state.prepare_session(root);
    let (watcher, receiver) =
        build_real_watcher(&state, root, session.clone()).expect("install inactive watcher");
    state.install_inactive_watcher("game-1".to_string(), root, None, session, watcher, receiver);

    let changed = root.join("new-mod.ini");
    std::fs::write(&changed, "content").expect("write before takeover");
    let (adopted_session, watcher, mut receiver) = state
        .take_inactive_watcher_for_handoff("game-1", root, None)
        .expect("take over inactive watcher");
    state.publish_session(&adopted_session);
    *lock(&state.watcher) = Some(watcher);
    let expected = changed.to_string_lossy().to_string();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match receiver.recv().await {
                Some(ModWatchEvent::Created(path)) if path == expected => break,
                Some(_) => continue,
                None => panic!("adopted watcher event channel closed"),
            }
        }
    })
    .await
    .expect("buffered event should survive takeover");
}

#[tokio::test]
async fn clean_active_watcher_survives_inactive_handoff_without_prewarm() {
    use crate::modules::mutation::coordinator::MutationCoordinator;
    use crate::modules::mutation::journal::OperationJournal;
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        AuthorityCatchUp, DiskReconcileState, InitialRecoveryOutcome, InitialRecoveryReadiness,
    };
    use crate::modules::reconciliation::api::disk_reconcile::types::{
        DiskReconcileReason, DiskReconcileResult, DiskReconcileScanScope, DiskReconcileStatus,
    };

    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("Mods");
    std::fs::create_dir(&root).expect("mods root");
    let watcher = WatcherState::new();
    let old_session = watcher.begin_session(&root);
    let (active, _active_receiver) =
        build_real_watcher(&watcher, &root, old_session.clone()).expect("active watcher");
    *lock(&watcher.watcher) = Some(active);
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &root, old_session.generation());
    let mut baseline = DiskReconcileResult {
        game_id: "game-1".to_string(),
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
    };
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game-1",
        &root,
        old_session.generation(),
        0,
        &baseline,
        &[],
    ));
    let generation = state.mark_initial_recovery_pending("game-1");
    state.finish_initial_recovery(
        "game-1",
        generation,
        InitialRecoveryOutcome::Completed(Box::new(baseline.clone())),
    );
    let session = watcher.prepare_session_with_runtime_config(&root, None);
    let (inactive, receiver) =
        build_real_watcher(&watcher, &root, session.clone()).expect("inactive watcher");
    watcher.install_inactive_watcher(
        "game-1".to_string(),
        &root,
        None,
        session.clone(),
        inactive,
        receiver,
    );
    assert!(prepare_inactive_authority(
        &state,
        "game-1",
        &root,
        Some(old_session.generation()),
        &session,
    ));
    assert!(matches!(
        state.authority_catch_up("game-1", &root, session.generation()),
        AuthorityCatchUp::Clean { .. }
    ));

    assert!(
        tokio::time::timeout(INACTIVE_PREWARM_BUDGET, std::future::pending::<()>())
            .await
            .is_err()
    );
    watcher.invalidate_session();
    *lock(&watcher.watcher) = None;
    let (adopted_session, active, _receiver) = watcher
        .take_inactive_watcher_for_handoff("game-1", &root, None)
        .expect("revisit watcher");
    watcher.publish_session(&adopted_session);
    *lock(&watcher.watcher) = Some(active);
    let journal =
        Arc::new(OperationJournal::open(temp.path().join("journal.json"), 100).expect("journal"));
    let coordinator = MutationCoordinator::with_lock(
        crate::platform::fs::operation_lock::OperationLock::new(),
        journal,
    );
    let (activation, reused) = prepare_activation_recovery(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &root,
        &adopted_session,
        7,
    );
    assert_eq!(activation.recovery_generation, generation);
    assert_eq!(
        reused.expect("clean revisit").scan_scope,
        DiskReconcileScanScope::None
    );
    assert_eq!(
        state.initial_recovery_readiness("game-1"),
        InitialRecoveryReadiness::Ready { generation }
    );

    let mut prewarmed = baseline.clone();
    state.record_result("game-1", &mut prewarmed);
    let observed_generation = state
        .authority_event_generation("game-1", adopted_session.generation())
        .expect("covered session");
    let switching = state.activation_guard().await;
    let acceptance = accept_prewarm_result(
        &state,
        &watcher,
        &coordinator,
        || Some("game-1".to_string()),
        PrewarmAcceptance {
            game_id: "game-1",
            mods_root: &root,
            runtime_config_path: None,
            watcher_session: adopted_session.generation(),
            observed_generation,
            result: &prewarmed,
            changed_paths: &[],
        },
    );
    tokio::pin!(acceptance);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut acceptance)
            .await
            .is_err(),
        "prewarm acceptance must wait for an in-flight switch"
    );
    drop(switching);
    assert!(
        acceptance.await,
        "the adopted watcher still proves coverage"
    );
    assert!(matches!(
        state.authority_catch_up("game-1", &root, adopted_session.generation()),
        AuthorityCatchUp::Clean { reconcile_revision, .. }
            if reconcile_revision == prewarmed.reconcile_revision
    ));
}

#[tokio::test]
async fn cached_activation_ignores_other_game_lock_but_rejects_target_changes() {
    use crate::modules::mutation::coordinator::MutationCoordinator;
    use crate::modules::mutation::journal::{OperationJournal, OperationPlan, PlannedStep};
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState;
    use crate::modules::reconciliation::api::disk_reconcile::types::{
        DiskReconcileReason, DiskReconcileResult, DiskReconcileScanScope, DiskReconcileStatus,
    };

    let temp = tempfile::tempdir().expect("tempdir");
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).expect("mods root");
    let watcher = WatcherState::new();
    let session = watcher.begin_session(&mods_root);
    let state = DiskReconcileState::new();
    state.begin_authority_session("game-1", &mods_root, session.generation());
    let mut baseline = DiskReconcileResult {
        game_id: "game-1".to_string(),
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
    };
    state.record_result("game-1", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "game-1",
        &mods_root,
        session.generation(),
        0,
        &baseline,
        &[],
    ));
    let journal =
        Arc::new(OperationJournal::open(temp.path().join("journal.json"), 100).expect("journal"));
    let coordinator = MutationCoordinator::with_lock(
        crate::platform::fs::operation_lock::OperationLock::new(),
        journal.clone(),
    );
    let (startup_cached, changed_paths, force_full, _) = initial_watcher_recovery_plan(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
    );
    assert!(changed_paths.is_empty());
    assert!(
        !force_full,
        "clean startup handoff must not schedule a second scan"
    );
    assert_eq!(
        startup_cached.expect("clean startup projection").scan_scope,
        DiskReconcileScanScope::None
    );
    let ready_generation = state.mark_initial_recovery_pending("game-1");
    state.finish_initial_recovery(
            "game-1",
            ready_generation,
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Completed(
                Box::new(baseline.clone()),
            ),
        );
    let (activation, reused) = prepare_activation_recovery(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
        7,
    );
    assert_eq!(activation.recovery_generation, ready_generation);
    assert_eq!(
        reused.expect("clean activation").scan_scope,
        DiskReconcileScanScope::None
    );
    assert!(matches!(
        state.initial_recovery_readiness("game-1"),
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryReadiness::Ready { generation }
            if generation == ready_generation
    ));
    let cached = || {
        clean_cached_activation_result(
            &state,
            watcher.suppressor.as_ref(),
            &coordinator,
            "game-1",
            &mods_root,
            &session,
        )
    };
    assert_eq!(
        cached()
            .expect("clean startup session should reuse projection")
            .scan_scope,
        DiskReconcileScanScope::None
    );
    assert!(activation_result_is_accepted(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
        &baseline,
    ));
    assert!(initial_activation_waits_for_barrier(true, true, &baseline));
    let mut unavailable = baseline.clone();
    unavailable.status = DiskReconcileStatus::SourceUnavailable;
    assert!(
        !initial_activation_waits_for_barrier(true, true, &unavailable),
        "a genuinely unavailable source must still publish its diagnostic status"
    );
    assert!(try_clean_activation_recovery_result(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
    )
    .is_some());

    let guard = coordinator.inner_lock().acquire().await.expect("lock");
    assert!(
        try_clean_activation_recovery_result(
            &state,
            watcher.suppressor.as_ref(),
            &coordinator,
            "game-1",
            &mods_root,
            &session,
        )
        .is_none(),
        "background readiness polling must yield to a foreground operation"
    );
    assert!(
        cached().is_some(),
        "another game's operation must not invalidate this proof"
    );
    let (activation, reused) = prepare_activation_recovery(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
        8,
    );
    assert_eq!(
        reused.expect("clean target").scan_scope,
        DiskReconcileScanScope::None
    );
    assert!(matches!(
        state.initial_recovery_readiness("game-1"),
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryReadiness::Ready { generation }
            if generation == activation.recovery_generation && generation == ready_generation
    ));
    drop(guard);

    let target_lease = state
        .acquire_ready_mutation_lease("game-1", coordinator.inner_lock())
        .await
        .expect("target mutation lease");
    assert!(
        cached().is_none(),
        "target game lock must block cache reuse"
    );
    drop(target_lease);

    let old_path = mods_root.join("Old");
    let new_path = mods_root.join("New");
    std::fs::create_dir(&old_path).expect("old mod");
    let id = journal
        .plan_operation(OperationPlan::new(
            "workspace-switch",
            "game-1",
            vec![PlannedStep::rename(0, old_path.clone(), new_path.clone())],
        ))
        .expect("plan");
    journal.mark_applying(&id).expect("applying");
    std::fs::rename(&old_path, &new_path).expect("disk rename");
    journal.mark_step_applied(&id, 0).expect("applied step");
    journal.mark_disk_committed(&id).expect("disk receipt");
    assert!(cached().is_none());
    assert!(
        try_clean_activation_recovery_result(
            &state,
            watcher.suppressor.as_ref(),
            &coordinator,
            "game-1",
            &mods_root,
            &session,
        )
        .is_none(),
        "retry must not report Ready while disk commit is pending"
    );
    assert!(!activation_result_is_accepted(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
        &baseline,
    ));
    assert!(
        pending_watcher_catch_up_plan(&state, "game-1", &mods_root, session.generation(),)
            .is_none(),
        "pending commit must recheck the barrier without another disk scan"
    );
    journal.mark_db_committed(&id).expect("database projection");
    journal.complete(&id).expect("settled operation");
    assert!(
        try_clean_activation_recovery_result(
            &state,
            watcher.suppressor.as_ref(),
            &coordinator,
            "game-1",
            &mods_root,
            &session,
        )
        .is_some(),
        "a clean settled result can recover without a second scan"
    );
    let (stale_candidate, _guard) = try_clean_activation_recovery_result(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
    )
    .expect("candidate before a new watcher event");
    state.observe_authority_event(
        "game-1",
        session.generation(),
        &mods_root,
        &[mods_root.join("External")],
        false,
    );
    let recovery_generation = state.mark_initial_recovery_pending("game-1");
    assert!(!activation_publication_allowed(&stale_candidate, || {
        activation_result_is_accepted(
            &state,
            watcher.suppressor.as_ref(),
            &coordinator,
            "game-1",
            &mods_root,
            &session,
            &stale_candidate,
        )
    }));
    assert!(
        matches!(
            state.initial_recovery_readiness("game-1"),
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryReadiness::Syncing { generation }
                if generation == recovery_generation
        ),
        "rejected publication must not finish the recovery gate"
    );
    assert!(
        !activation_result_is_accepted(
            &state,
            watcher.suppressor.as_ref(),
            &coordinator,
            "game-1",
            &mods_root,
            &session,
            &stale_candidate,
        ),
        "a watcher event between candidate read and publication must prevent Ready"
    );
    assert!(pending_activation_catch_up_plan(
        &state,
        watcher.suppressor.as_ref(),
        "game-1",
        &mods_root,
        &session,
    )
    .is_some());
    drop(_guard);

    watcher.suppressor.mark_blanket_event_dropped(&session);
    assert!(cached().is_none());
    let repair_plan = pending_activation_catch_up_plan(
        &state,
        watcher.suppressor.as_ref(),
        "game-1",
        &mods_root,
        &session,
    )
    .expect("dropped watcher events require a full repair scan");
    assert!(repair_plan.force_full);
    assert!(
        try_clean_activation_recovery_result(
            &state,
            watcher.suppressor.as_ref(),
            &coordinator,
            "game-1",
            &mods_root,
            &session,
        )
        .is_none(),
        "retry must not report Ready while suppressor repair is pending"
    );
    assert!(!activation_result_is_accepted(
        &state,
        watcher.suppressor.as_ref(),
        &coordinator,
        "game-1",
        &mods_root,
        &session,
        &baseline,
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_starts_keep_the_latest_installed_session_delivering_events() {
    let first_dir = tempfile::tempdir().expect("first tempdir");
    let second_dir = tempfile::tempdir().expect("second tempdir");
    let first_root = first_dir.path().to_path_buf();
    let second_root = second_dir.path().to_path_buf();
    let state = Arc::new(WatcherState::new());
    let first_build_started = Arc::new(Barrier::new(2));
    let release_first_build = Arc::new(Barrier::new(2));
    let second_start_attempted = Arc::new(Barrier::new(2));

    let first_handle = {
        let state = state.clone();
        let root = first_root.clone();
        let started = first_build_started.clone();
        let release = release_first_build.clone();
        std::thread::spawn(move || {
            replace_watcher(&state, &root, None, |session| {
                started.wait();
                release.wait();
                build_real_watcher(&state, &root, session)
            })
        })
    };
    first_build_started.wait();

    let second_handle = {
        let state = state.clone();
        let root = second_root.clone();
        let attempted = second_start_attempted.clone();
        std::thread::spawn(move || {
            attempted.wait();
            replace_watcher(&state, &root, None, |session| {
                build_real_watcher(&state, &root, session)
            })
        })
    };
    second_start_attempted.wait();
    release_first_build.wait();

    let (first_session, _first_receiver, _) = first_handle
        .join()
        .expect("first start thread")
        .expect("first watcher start");
    let (second_session, mut second_receiver, _) = second_handle
        .join()
        .expect("second start thread")
        .expect("second watcher start");

    assert!(!state.is_current_session(&first_session));
    assert!(state.is_current_session(&second_session));
    assert_created_event(&mut second_receiver, &second_root.join("latest.ini")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_replacement_keeps_the_installed_session_delivering_events() {
    let original_dir = tempfile::tempdir().expect("original tempdir");
    let original_root = original_dir.path().to_path_buf();
    let state = Arc::new(WatcherState::new());
    let (original_session, mut original_receiver, _) =
        replace_watcher(&state, &original_root, None, |session| {
            build_real_watcher(&state, &original_root, session)
        })
        .expect("original watcher start");
    let failed_build_started = Arc::new(Barrier::new(2));
    let release_failed_build = Arc::new(Barrier::new(2));

    let failed_handle = {
        let state = state.clone();
        let started = failed_build_started.clone();
        let release = release_failed_build.clone();
        std::thread::spawn(move || {
            replace_watcher(&state, &PathBuf::from("missing-root"), None, |_session| {
                started.wait();
                release.wait();
                Err(ScannerError::Validation(
                    "injected watcher construction failure".to_string(),
                ))
            })
        })
    };
    failed_build_started.wait();
    release_failed_build.wait();
    let error = match failed_handle.join().expect("failed start thread") {
        Ok(_) => panic!("replacement should fail"),
        Err(error) => error,
    };

    assert!(matches!(error, ScannerError::Validation(_)));
    assert!(state.is_current_session(&original_session));
    assert_created_event(
        &mut original_receiver,
        &original_root.join("still-current.ini"),
    )
    .await;
}
