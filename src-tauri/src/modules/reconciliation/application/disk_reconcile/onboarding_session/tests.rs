use super::*;

fn game_config(id: &str, mod_path: std::path::PathBuf) -> GameConfig {
    GameConfig {
        id: id.to_string(),
        name: id.to_string(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        instance_path: mod_path.clone(),
        mod_path,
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
    }
}

#[test]
fn preparation_progress_rejects_late_ordinals_and_phases() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&reports);
    let reporter = OnboardingSnapshotProgressReporter::new(
        "session".to_string(),
        "game".to_string(),
        Arc::new(AtomicU64::new(0)),
        1,
        Arc::new(move |progress| crate::shared::sync::lock(&captured).push(progress)),
    );
    reporter.emit(
        OnboardingIndexingSnapshotPhase::Classifying,
        2,
        3,
        8,
        None,
        true,
    );
    reporter.emit(
        OnboardingIndexingSnapshotPhase::Classifying,
        1,
        3,
        4,
        None,
        true,
    );
    reporter.emit(
        OnboardingIndexingSnapshotPhase::Metadata,
        0,
        3,
        0,
        None,
        true,
    );
    reporter.emit(OnboardingIndexingSnapshotPhase::Ready, 3, 3, 12, None, true);
    reporter.emit(
        OnboardingIndexingSnapshotPhase::Classifying,
        3,
        3,
        12,
        None,
        true,
    );
    reporter.emit(OnboardingIndexingSnapshotPhase::Ready, 3, 3, 12, None, true);
    let reports = crate::shared::sync::lock(&reports);
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].completed_roots, 2);
    assert_eq!(reports[1].completed_games, 1);
}

#[tokio::test]
async fn scheduled_expiration_keeps_a_foreground_snapshot_alive() {
    let temp = tempfile::tempdir().expect("fixture");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![game_config("game", temp.path().to_path_buf())])
        .await
        .expect("session");
    let snapshot = store
        .consume(&session.session_id, "game")
        .await
        .expect("snapshot");
    let cancelled = Arc::clone(
        &crate::shared::sync::lock(&store.sessions)
            .get(&session.session_id)
            .expect("session retained")
            .cancelled,
    );
    store.schedule_expiration(
        session.session_id.clone(),
        Duration::from_millis(1),
        Arc::clone(&cancelled),
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(crate::shared::sync::lock(&store.sessions).contains_key(&session.session_id));
    assert!(!cancelled.load(Ordering::Acquire));
    drop(snapshot);
    store.cancel(&session.session_id).expect("cleanup");
}

#[tokio::test]
async fn expired_idle_session_cannot_be_resurrected_by_an_application_owner() {
    let temp = tempfile::tempdir().expect("fixture");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![game_config("game", temp.path().to_path_buf())])
        .await
        .expect("session");
    crate::shared::sync::lock(&store.sessions)
        .get_mut(&session.session_id)
        .expect("session")
        .created_at = Instant::now() - SESSION_TTL;
    assert!(store.hold_for_application(&session.session_id).is_none());
    assert!(matches!(
        store.consume(&session.session_id, "game").await,
        Err(AppError::Cancelled)
    ));
}

#[tokio::test]
async fn explicit_cancel_still_invalidates_a_foreground_owner() {
    let temp = tempfile::tempdir().expect("fixture");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![game_config("game", temp.path().to_path_buf())])
        .await
        .expect("session");
    let owner = store
        .hold_for_application(&session.session_id)
        .expect("owner");
    let snapshot = store
        .consume(&session.session_id, "game")
        .await
        .expect("snapshot");
    store.cancel(&session.session_id).expect("cancel");
    assert!(matches!(
        owner.ensure_not_cancelled(),
        Err(AppError::Cancelled)
    ));
    drop(snapshot);
    drop(owner);
    assert!(!crate::shared::sync::lock(&store.sessions).contains_key(&session.session_id));
}

#[tokio::test]
async fn last_foreground_owner_starts_a_new_idle_ttl() {
    let temp = tempfile::tempdir().expect("fixture");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![game_config("game", temp.path().to_path_buf())])
        .await
        .expect("session");
    let owner = store
        .hold_for_application(&session.session_id)
        .expect("owner");
    let snapshot = store
        .consume(&session.session_id, "game")
        .await
        .expect("snapshot");
    crate::shared::sync::lock(&store.sessions)
        .get_mut(&session.session_id)
        .expect("session")
        .created_at = Instant::now() - SESSION_TTL;
    drop(snapshot);
    store.purge_expired();
    assert!(crate::shared::sync::lock(&store.sessions).contains_key(&session.session_id));
    drop(owner);
    store.purge_expired();
    assert!(crate::shared::sync::lock(&store.sessions).contains_key(&session.session_id));
    crate::shared::sync::lock(&store.sessions)
        .get_mut(&session.session_id)
        .expect("idle session")
        .created_at = Instant::now() - SESSION_TTL;
    store.purge_expired();
    assert!(!crate::shared::sync::lock(&store.sessions).contains_key(&session.session_id));
}

#[test]
fn preparation_progress_reports_phase_transitions_and_throttles_heartbeats() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let captured_reports = Arc::clone(&reports);
    let reporter = OnboardingSnapshotProgressReporter::new(
        "session".to_string(),
        "game".to_string(),
        Arc::new(AtomicU64::new(0)),
        1,
        Arc::new(move |progress| {
            crate::shared::sync::lock(&captured_reports).push(progress);
        }),
    );

    reporter.report_discovery(OnboardingDiscoveryProgress {
        phase: OnboardingDiscoveryPhase::Metadata,
        completed_roots: 0,
        total_roots: 2,
        folders_classified: 0,
        current_root: None,
        is_terminal: false,
    });
    reporter.report_discovery(OnboardingDiscoveryProgress {
        phase: OnboardingDiscoveryPhase::Metadata,
        completed_roots: 1,
        total_roots: 2,
        folders_classified: 0,
        current_root: Some("Alice".to_string()),
        is_terminal: false,
    });
    reporter.report_discovery(OnboardingDiscoveryProgress {
        phase: OnboardingDiscoveryPhase::Classifying,
        completed_roots: 0,
        total_roots: 2,
        folders_classified: 0,
        current_root: None,
        is_terminal: false,
    });
    reporter.emit(OnboardingIndexingSnapshotPhase::Ready, 2, 2, 4, None, true);

    let reports = crate::shared::sync::lock(&reports);
    assert_eq!(reports.len(), 3);
    assert_eq!(
        reports
            .iter()
            .map(|report| report.phase.clone())
            .collect::<Vec<_>>(),
        vec![
            OnboardingIndexingSnapshotPhase::Metadata,
            OnboardingIndexingSnapshotPhase::Classifying,
            OnboardingIndexingSnapshotPhase::Ready,
        ]
    );
    assert_eq!(reports[1].completed_roots, 0);
    assert_eq!(reports[2].completed_games, 1);
}

#[test]
fn background_status_only_counts_games_after_their_projection_is_applied() {
    let store = OnboardingIndexingSessionStore::new();
    crate::shared::sync::lock(&store.background_statuses).insert(
        "session".to_string(),
        OnboardingIndexingBackgroundStatus {
            session_id: "session".to_string(),
            completed_games: 0,
            total_games: 2,
            games: vec![
                OnboardingIndexingBackgroundGameStatus {
                    game_id: "first".to_string(),
                    phase: OnboardingIndexingBackgroundPhase::Queued,
                },
                OnboardingIndexingBackgroundGameStatus {
                    game_id: "second".to_string(),
                    phase: OnboardingIndexingBackgroundPhase::Queued,
                },
            ],
        },
    );

    let prepared = store
        .record_snapshot_progress(&OnboardingIndexingSnapshotProgress {
            session_id: "session".to_string(),
            game_id: "first".to_string(),
            phase: OnboardingIndexingSnapshotPhase::Ready,
            completed_games: 1,
            total_games: 2,
            completed_roots: 1,
            total_roots: 1,
            folders_classified: 1,
            current_root: None,
            elapsed_ms: 1,
        })
        .expect("prepared progress should update the background status");
    assert_eq!(prepared.completed_games, 0);
    assert_eq!(
        prepared.games[0].phase,
        OnboardingIndexingBackgroundPhase::Prepared
    );

    let applying = store
        .set_background_phase(
            "session",
            "first",
            OnboardingIndexingBackgroundPhase::Applying,
        )
        .expect("applying phase should update the background status");
    assert_eq!(applying.completed_games, 0);

    let ready = store
        .set_background_phase("session", "first", OnboardingIndexingBackgroundPhase::Ready)
        .expect("ready phase should update the background status");
    assert_eq!(ready.completed_games, 1);
    assert_eq!(
        ready.games[1].phase,
        OnboardingIndexingBackgroundPhase::Queued
    );
}

#[tokio::test]
async fn activation_join_waits_for_the_background_projection() {
    let store = OnboardingIndexingSessionStore::new();
    crate::shared::sync::lock(&store.background_statuses).insert(
        "session".to_string(),
        OnboardingIndexingBackgroundStatus {
            session_id: "session".to_string(),
            completed_games: 0,
            total_games: 1,
            games: vec![OnboardingIndexingBackgroundGameStatus {
                game_id: "selected".to_string(),
                phase: OnboardingIndexingBackgroundPhase::Applying,
            }],
        },
    );
    let waiting = {
        let store = store.clone();
        tokio::spawn(async move { store.wait_for_background_claimed_game("selected").await })
    };
    let second_waiting = {
        let store = store.clone();
        tokio::spawn(async move { store.wait_for_background_claimed_game("selected").await })
    };
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    assert!(!second_waiting.is_finished());
    store
        .set_background_phase(
            "session",
            "selected",
            OnboardingIndexingBackgroundPhase::Ready,
        )
        .expect("background projection should finish");
    let phase = tokio::time::timeout(Duration::from_secs(1), waiting)
        .await
        .expect("activation join should wake")
        .expect("join task should succeed");
    assert_eq!(phase, Some(OnboardingIndexingBackgroundPhase::Ready));
    let second_phase = tokio::time::timeout(Duration::from_secs(1), second_waiting)
        .await
        .expect("all activation joins should wake")
        .expect("second join task should succeed");
    assert_eq!(second_phase, Some(OnboardingIndexingBackgroundPhase::Ready));
}

#[test]
fn unmapped_raw_watcher_paths_force_the_safe_fallback() {
    assert!(paths_contain_unmapped_path(
        &["E:/other/Mod.buf".to_string()],
        Path::new("E:/mods"),
    ));
}

#[test]
fn deep_asset_paths_are_accepted_for_scoped_rescan() {
    assert!(!paths_contain_unmapped_path(
        &["E:/mods/Alice/Blue/mesh.buf".to_string()],
        Path::new("E:/mods"),
    ));
}

#[tokio::test]
async fn raw_watcher_captures_deep_asset_changes_without_debounce() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let asset = temp.path().join("Alice").join("Blue").join("mesh.buf");
    std::fs::create_dir_all(asset.parent().expect("asset parent"))
        .expect("asset directory should be created");
    let watcher = RawOnboardingWatcher::start(temp.path()).expect("watcher should start");
    std::fs::write(&asset, b"asset").expect("asset should be written");

    let observed = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match watcher.take_changes() {
                Ok(paths) if !paths.is_empty() => return paths,
                Ok(_) => tokio::time::sleep(Duration::from_millis(10)).await,
                Err(()) => panic!("raw watcher requested unexpected full fallback"),
            }
        }
    })
    .await
    .expect("raw watcher should receive asset change");
    assert!(observed.iter().any(|path| path.ends_with("mesh.buf")));
}

#[tokio::test]
async fn session_streams_the_first_game_without_waiting_for_a_later_failure() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let first_mod = temp.path().join("first").join("Alice").join("Blue");
    std::fs::create_dir_all(&first_mod).expect("first mod folder should be created");
    std::fs::write(
        first_mod.join("mod.ini"),
        "[TextureOverrideTest]\nhash = abc\n",
    )
    .expect("first mod ini should be written");

    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![
            game_config("first", temp.path().join("first")),
            game_config("later", temp.path().join("missing")),
        ])
        .await
        .expect("session should start before later preparation runs");

    assert_eq!(
        crate::shared::sync::lock(&store.sessions)
            .get(&session.session_id)
            .expect("session should be registered")
            .games
            .len(),
        2
    );
    let first = tokio::time::timeout(
        Duration::from_secs(3),
        store.consume(&session.session_id, "first"),
    )
    .await
    .expect("first game should not wait for the later game")
    .expect("first game should prepare successfully");
    assert!(matches!(first, ConsumedOnboardingSnapshot::Snapshot(_)));

    let later = tokio::time::timeout(
        Duration::from_secs(3),
        store.consume(&session.session_id, "later"),
    )
    .await
    .expect("later game should resolve its own preparation");
    assert!(matches!(later, Err(AppError::Io(_))));
}

#[tokio::test]
async fn background_snapshot_starts_only_after_handoff() {
    let temp = tempfile::tempdir().expect("tempdir");
    let first = temp.path().join("first");
    let later = temp.path().join("later");
    std::fs::create_dir(&first).expect("first root");
    std::fs::create_dir(&later).expect("later root");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![
            game_config("first", first),
            game_config("later", later),
        ])
        .await
        .expect("session");

    store
        .consume(&session.session_id, "first")
        .await
        .expect("first snapshot");
    assert!(crate::shared::sync::lock(&store.sessions)
        .get(&session.session_id)
        .and_then(|session| session.games.get("later"))
        .is_some_and(|game| game.start.is_some()));

    store
        .mark_background_started(&session.session_id, &["later".to_string()])
        .expect("background handoff");
    assert!(matches!(
        store.consume(&session.session_id, "later").await,
        Ok(ConsumedOnboardingSnapshot::Snapshot(_))
    ));
}

#[tokio::test]
async fn background_handoff_accepts_a_game_claimed_by_activation() {
    let temp = tempfile::tempdir().expect("tempdir");
    let first = temp.path().join("first");
    let selected = temp.path().join("selected");
    let later = temp.path().join("later");
    for root in [&first, &selected, &later] {
        std::fs::create_dir(root).expect("mods root");
    }
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![
            game_config("first", first),
            game_config("selected", selected),
            game_config("later", later),
        ])
        .await
        .expect("session");
    store
        .consume(&session.session_id, "first")
        .await
        .expect("first snapshot");
    let (claimed, claim_guard) = store
        .claim_for_activation("selected")
        .expect("activation claim");

    assert!(matches!(
        store.consume(&session.session_id, "selected").await,
        Err(AppError::Cancelled)
    ));
    store
        .mark_background_started(
            &session.session_id,
            &["selected".to_string(), "later".to_string()],
        )
        .expect("handoff retains activation-owned game");
    assert!(matches!(
        store.consume(&session.session_id, "later").await,
        Ok(ConsumedOnboardingSnapshot::Snapshot(_))
    ));
    assert!(matches!(
        claimed.resolve().await,
        Ok(ConsumedOnboardingSnapshot::Snapshot(_))
    ));
    drop(claim_guard);
}

#[test]
fn selected_game_takes_the_next_scan_batch() {
    let priority = ScanPriority::new(["first".to_string(), "second".to_string()]);
    priority.prefer("first");
    let first_batch = priority.acquire("first").expect("first batch");
    let second_priority = Arc::clone(&priority);
    let (sent, received) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _second_batch = second_priority.acquire("second").expect("second batch");
        sent.send(()).expect("signal selected game");
    });

    priority.prefer("second");
    drop(first_batch);
    received
        .recv_timeout(Duration::from_secs(3))
        .expect("selected game should take the next batch");
    worker.join().expect("scan worker should finish");
}

#[tokio::test]
async fn activation_claims_the_prepared_job_instead_of_preparing_again() {
    let temp = tempfile::tempdir().expect("tempdir");
    let first = temp.path().join("first");
    let selected = temp.path().join("selected");
    std::fs::create_dir(&first).expect("first root");
    std::fs::create_dir(&selected).expect("selected root");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![
            game_config("first", first),
            game_config("selected", selected),
        ])
        .await
        .expect("session");

    store.promote_game("selected");
    let (claimed, claim_guard) = store
        .claim_for_activation("selected")
        .expect("activation should own the pending scan");
    assert!(store.is_claimed_by_activation(&session.session_id, "selected"));
    assert!(matches!(
        store.consume(&session.session_id, "selected").await,
        Err(AppError::Cancelled)
    ));
    let resolved = tokio::time::timeout(Duration::from_secs(3), claimed.resolve())
        .await
        .expect("selected preparation should finish")
        .expect("selected snapshot");
    assert!(matches!(resolved, ConsumedOnboardingSnapshot::Snapshot(_)));
    drop(claim_guard);
    assert!(!store.is_claimed_by_activation(&session.session_id, "selected"));
}

#[tokio::test]
async fn all_background_waiters_resume_when_activation_claim_is_released() {
    let temp = tempfile::tempdir().expect("tempdir");
    let selected = temp.path().join("selected");
    std::fs::create_dir(&selected).expect("selected root");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin(vec![game_config("selected", selected)])
        .await
        .expect("session");
    let (_, claim_guard) = store
        .claim_for_activation("selected")
        .expect("activation claim");
    let first = {
        let store = store.clone();
        let session_id = session.session_id.clone();
        tokio::spawn(async move {
            store
                .wait_for_activation_claim(&session_id, "selected")
                .await;
        })
    };
    let second = {
        let store = store.clone();
        let session_id = session.session_id.clone();
        tokio::spawn(async move {
            store
                .wait_for_activation_claim(&session_id, "selected")
                .await;
        })
    };
    tokio::task::yield_now().await;
    assert!(!first.is_finished());
    assert!(!second.is_finished());
    drop(claim_guard);
    tokio::time::timeout(Duration::from_secs(1), first)
        .await
        .expect("first waiter should wake")
        .expect("first task should succeed");
    tokio::time::timeout(Duration::from_secs(1), second)
        .await
        .expect("second waiter should wake")
        .expect("second task should succeed");
}

#[tokio::test]
async fn session_carries_the_revision_captured_before_indexing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mods = temp.path().join("Mods");
    std::fs::create_dir(&mods).expect("mods root");
    let store = OnboardingIndexingSessionStore::new();
    let session = store
        .begin_with_progress_at_revision(vec![game_config("game", mods)], Some(7), |_| {})
        .await
        .expect("session");

    let consumed = store
        .consume(&session.session_id, "game")
        .await
        .expect("snapshot");
    match consumed {
        ConsumedOnboardingSnapshot::Snapshot(lease) => {
            assert_eq!(lease.journal_revision(), Some(7));
        }
        ConsumedOnboardingSnapshot::FullFallback => {
            panic!("unchanged root should keep snapshot")
        }
    }
}

#[tokio::test]
async fn scheduled_expiration_removes_orphaned_session() {
    let store = OnboardingIndexingSessionStore::new();
    let cancelled = Arc::new(AtomicBool::new(false));
    crate::shared::sync::lock(&store.sessions).insert(
        "expired".to_string(),
        OnboardingSession {
            created_at: Instant::now(),
            games: HashMap::new(),
            background_game_ids: BTreeSet::new(),
            cancelled: Arc::clone(&cancelled),
            background_started: false,
            active_work: 0,
            journal_revision: None,
            scan_priority: ScanPriority::new(Vec::new()),
        },
    );
    store.schedule_expiration(
        "expired".to_string(),
        Duration::from_millis(1),
        Arc::clone(&cancelled),
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!crate::shared::sync::lock(&store.sessions).contains_key("expired"));
    assert!(cancelled.load(Ordering::Acquire));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
#[ignore = "manual isolated first-index session/fused-discovery/apply benchmark"]
async fn benchmark_onboarding_session_parallelism() {
    use crate::modules::games::api::domain::models::GameType;
    use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
        reconcile_disk_state, DiskReconcileContext, DiskReconcileRequest, DiskReconcileState,
    };
    use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason;
    use crate::modules::settings::api::config::ConfigService;
    use crate::modules::workspace::api::scanner::watcher::WatcherSuppressor;
    use crate::platform::fs::operation_lock::OperationLock;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    const TOTAL_MODS: usize = 1_024;
    const REPEATS: usize = 5;
    for skewed in [false, true] {
        let fixture = tempfile::tempdir().expect("owned fixture");
        let root = fixture.path().join("Mods");
        for index in 0..TOTAL_MODS {
            let object = if !skewed {
                index / 64
            } else if index < 896 {
                0
            } else {
                1 + (index - 896) / 9
            };
            let path = root
                .join(format!("Object{object:02}"))
                .join(format!("Mod{index:04}"));
            std::fs::create_dir_all(path.join("Assets")).expect("directory");
            std::fs::write(
                path.join("mod.ini"),
                "[TextureOverrideFixture]\nhash = abc\n",
            )
            .expect("INI");
        }
        let reference = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::
                collect_onboarding_disk_discovery(&root).expect("reference").discovery;
        let reference_mods = reference
            .projection
            .mods
            .iter()
            .map(|entry| entry.folder_path.clone())
            .collect::<BTreeSet<_>>();
        assert_eq!(reference_mods.len(), TOTAL_MODS);
        for repeat in 0..REPEATS {
            let widths = if repeat % 2 == 0 {
                [1, 2, 4, 8]
            } else {
                [8, 4, 2, 1]
            };
            for width in widths {
                let db = init_test_db().await;
                insert_test_game(
                    &db.pool,
                    &TestGameFixture {
                        id: "benchmark",
                        name: "Benchmark",
                        game_type: GameType::Gimi,
                        path: fixture.path().to_string_lossy().as_ref(),
                        mods_path: Some(root.to_string_lossy().as_ref()),
                    },
                )
                .await
                .expect("seed game");
                let config = ConfigService::new_for_test(db.pool.clone());
                let state = DiskReconcileState::new();
                let operation_lock = OperationLock::new();
                let sessions = OnboardingIndexingSessionStore::new();
                let started = Instant::now();
                let session = sessions
                    .begin_with_parallelism(
                        vec![game_config("benchmark", root.clone())],
                        None,
                        |_| {},
                        NonZeroUsize::new(width).expect("width"),
                    )
                    .await
                    .expect("session");
                let prepared = sessions
                    .consume(&session.session_id, "benchmark")
                    .await
                    .expect("prepare");
                let preparation = started.elapsed();
                let ConsumedOnboardingSnapshot::Snapshot(lease) = prepared else {
                    panic!("unchanged owned fixture must retain its prepared discovery");
                };
                let discovery = lease.discovery();
                assert_eq!(
                    discovery
                        .census
                        .entries
                        .iter()
                        .map(|entry| (
                            &entry.folder_path,
                            &entry.folder_path_key,
                            &entry.raw_name,
                            &entry.absolute_path
                        ))
                        .collect::<Vec<_>>(),
                    reference
                        .census
                        .entries
                        .iter()
                        .map(|entry| (
                            &entry.folder_path,
                            &entry.folder_path_key,
                            &entry.raw_name,
                            &entry.absolute_path
                        ))
                        .collect::<Vec<_>>()
                );
                assert_eq!(
                    discovery
                        .projection
                        .mods
                        .iter()
                        .map(|entry| entry.folder_path.clone())
                        .collect::<BTreeSet<_>>(),
                    reference_mods
                );
                let apply_started = Instant::now();
                let result = reconcile_disk_state(
                    DiskReconcileContext {
                        pool: &db.pool,
                        config: &config,
                        state: &state,
                        watcher_suppressor: Arc::new(WatcherSuppressor::new(false)),
                        operation_lock: &operation_lock,
                        progress_reporter: None,
                    },
                    DiskReconcileRequest::manual(
                        "benchmark".to_string(),
                        DiskReconcileReason::OnboardingCompleted,
                        Vec::new(),
                        true,
                    )
                    .defer_overlay_sync()
                    .with_precomputed_discovery(discovery),
                )
                .await
                .expect("apply");
                let apply = apply_started.elapsed();
                assert!(result.status.applied());
                let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mods WHERE game_id = ?")
                    .bind("benchmark")
                    .fetch_one(&db.pool)
                    .await
                    .expect("mod count");
                assert_eq!(count, TOTAL_MODS as i64);
                eprintln!(
                    "onboarding_session_fused_apply skewed={skewed} repeat={repeat} width={width} preparation_wall_ms={} apply_wall_ms={} measured_total_wall_ms={} mods={count}",
                    preparation.as_millis(),
                    apply.as_millis(),
                    (preparation + apply).as_millis()
                );
                drop(lease);
                sessions
                    .cancel(&session.session_id)
                    .expect("owned session cleanup");
            }
        }
    }
}

#[tokio::test]
async fn scheduled_expiration_keeps_a_started_background_session_alive() {
    let store = OnboardingIndexingSessionStore::new();
    let cancelled = Arc::new(AtomicBool::new(false));
    crate::shared::sync::lock(&store.sessions).insert(
        "background".to_string(),
        OnboardingSession {
            created_at: Instant::now(),
            games: HashMap::new(),
            background_game_ids: BTreeSet::new(),
            cancelled: Arc::clone(&cancelled),
            background_started: true,
            active_work: 0,
            journal_revision: None,
            scan_priority: ScanPriority::new(Vec::new()),
        },
    );
    crate::shared::sync::lock(&store.background_statuses).insert(
        "background".to_string(),
        OnboardingIndexingBackgroundStatus {
            session_id: "background".to_string(),
            completed_games: 0,
            total_games: 1,
            games: vec![OnboardingIndexingBackgroundGameStatus {
                game_id: "later-game".to_string(),
                phase: OnboardingIndexingBackgroundPhase::Preparing,
            }],
        },
    );

    store.schedule_expiration(
        "background".to_string(),
        Duration::from_millis(1),
        Arc::clone(&cancelled),
    );
    tokio::time::sleep(Duration::from_millis(20)).await;

    assert!(crate::shared::sync::lock(&store.sessions).contains_key("background"));
    assert!(crate::shared::sync::lock(&store.background_statuses).contains_key("background"));
    assert!(!cancelled.load(Ordering::Acquire));
}
