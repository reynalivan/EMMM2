use super::*;
use std::path::Path;

fn source_identity(path: &Path) -> String {
    crate::platform::fs::file_utils::filesystem_identity(path).expect("filesystem identity")
}

fn paired_rename() -> EventKind {
    EventKind::Modify(ModifyKind::Name(RenameMode::Both))
}

fn record_rename(
    suppressor: &WatcherSuppressor,
    session: &WatcherSession,
    old_path: &Path,
    new_path: &Path,
) -> TrustedWatcherMutationEvidence {
    suppressor.expect_rename_echoes(
        "game",
        session,
        [ExpectedRenameEcho {
            old_path: old_path.to_path_buf(),
            new_path: new_path.to_path_buf(),
            expected_identity: source_identity(old_path),
        }],
    )
}

fn dirty_observer() -> (UnprovenRenameObserver, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&count);
    (
        Arc::new(move |_, _| {
            observed.fetch_add(1, Ordering::Relaxed);
        }),
        count,
    )
}

#[test]
fn exact_rename_locations_do_not_alias_enabled_and_disabled_names() {
    assert_ne!(
        rename_location_key(Path::new("C:/Mods/Alice")),
        rename_location_key(Path::new("C:/Mods/DISABLED Alice"))
    );
    assert_eq!(
        rename_location_key(Path::new("C:\\Mods\\Alice")),
        rename_location_key(Path::new("c:/mods/alice"))
    );
}

#[test]
fn planned_echo_is_deferred_and_only_committed_after_disk_proof() {
    let temp = tempfile::tempdir().expect("tempdir");
    let old_path = temp.path().join("Alice");
    let new_path = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&old_path).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let evidence = record_rename(&suppressor, &session, &old_path, &new_path);
    let paths = vec![old_path.clone(), new_path.clone()];
    assert!(!suppressor.consume_expected_rename_echo("game", &session, &paired_rename(), &paths));
    let (observer, dirty) = dirty_observer();
    assert!(suppressor.observe_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &paths,
        observer
    ));
    assert_eq!(dirty.load(Ordering::Relaxed), 0);
    std::fs::rename(&old_path, &new_path).expect("rename");
    assert!(suppressor.commit_expected_rename_echoes(&evidence));
    assert_eq!(dirty.load(Ordering::Relaxed), 0);
    assert!(!suppressor.consume_expected_rename_echo("game", &session, &paired_rename(), &paths));
}

#[test]
fn abort_releases_early_echo_as_dirty_without_leaving_suppression() {
    let temp = tempfile::tempdir().expect("tempdir");
    let old_path = temp.path().join("Alice");
    let new_path = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&old_path).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    suppressor.begin_session(&session);
    let evidence = record_rename(&suppressor, &session, &old_path, &new_path);
    let paths = vec![old_path, new_path];
    let (observer, dirty) = dirty_observer();
    assert!(suppressor.observe_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &paths,
        observer
    ));
    suppressor.discard_expected_rename_echoes(&evidence);
    assert_eq!(dirty.load(Ordering::Relaxed), 1);
    assert!(suppressor.has_unrepaired_drops());
    assert!(!suppressor.consume_expected_rename_echo("game", &session, &paired_rename(), &paths));
}

#[test]
fn unexecuted_plan_cannot_be_promoted_to_commit() {
    let temp = tempfile::tempdir().expect("tempdir");
    let old_path = temp.path().join("Alice");
    let new_path = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&old_path).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let evidence = record_rename(&suppressor, &session, &old_path, &new_path);
    assert!(!suppressor.commit_expected_rename_echoes(&evidence));
}

#[test]
fn reordered_split_reverse_echoes_are_consumed_once() {
    let temp = tempfile::tempdir().expect("tempdir");
    let enabled = temp.path().join("Alice");
    let disabled = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&enabled).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let first = record_rename(&suppressor, &session, &enabled, &disabled);
    std::fs::rename(&enabled, &disabled).expect("disable");
    assert!(suppressor.commit_expected_rename_echoes(&first));
    let second = record_rename(&suppressor, &session, &disabled, &enabled);
    std::fs::rename(&disabled, &enabled).expect("enable");
    assert!(suppressor.commit_expected_rename_echoes(&second));
    for (mode, path) in [
        (RenameMode::To, &enabled),
        (RenameMode::From, &enabled),
        (RenameMode::To, &disabled),
        (RenameMode::From, &disabled),
    ] {
        assert!(suppressor.consume_expected_rename_echo(
            "game",
            &session,
            &EventKind::Modify(ModifyKind::Name(mode)),
            std::slice::from_ref(path)
        ));
    }
    assert!(!suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[enabled, disabled]
    ));
}

#[test]
fn intermediate_path_replacement_is_never_swallowed_as_internal_echo() {
    let temp = tempfile::tempdir().expect("tempdir");
    let enabled = temp.path().join("Alice");
    let disabled = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&enabled).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let first = record_rename(&suppressor, &session, &enabled, &disabled);
    std::fs::rename(&enabled, &disabled).expect("disable");
    assert!(suppressor.commit_expected_rename_echoes(&first));
    let second = record_rename(&suppressor, &session, &disabled, &enabled);
    std::fs::rename(&disabled, &enabled).expect("enable");
    assert!(suppressor.commit_expected_rename_echoes(&second));
    std::fs::create_dir(&disabled).expect("external different identity");
    assert!(!suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[enabled, disabled]
    ));
}

#[test]
fn replaced_root_cannot_consume_old_session_evidence() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("Mods");
    let old_path = root.join("Alice");
    let new_path = root.join("DISABLED Alice");
    std::fs::create_dir_all(&old_path).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, &root, None);
    let evidence = record_rename(&suppressor, &session, &old_path, &new_path);
    std::fs::rename(&old_path, &new_path).expect("rename");
    assert!(suppressor.commit_expected_rename_echoes(&evidence));
    std::fs::rename(&root, temp.path().join("Previous Mods")).expect("replace root");
    std::fs::create_dir(&root).expect("new root");
    assert!(!suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[old_path, new_path]
    ));
}

#[test]
fn expiry_and_capacity_loss_request_repair_instead_of_silent_drop() {
    let temp = tempfile::tempdir().expect("tempdir");
    let old_path = temp.path().join("Alice");
    let new_path = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&old_path).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    suppressor.begin_session(&session);
    record_rename(&suppressor, &session, &old_path, &new_path);
    let (observer, dirty) = dirty_observer();
    assert!(suppressor.observe_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[old_path.clone(), new_path.clone()],
        observer
    ));
    lock(&suppressor.expected_rename_echoes).edges[0].expires_at = Instant::now();
    expire_edges(&suppressor.expected_rename_echoes, &suppressor.repair);
    assert_eq!(dirty.load(Ordering::Relaxed), 1);
    assert!(suppressor.has_unrepaired_drops());
    suppressor.expect_rename_echoes(
        "game",
        &session,
        (0..=MAX_EXPECTED_RENAME_EDGES).map(|_| ExpectedRenameEcho {
            old_path: old_path.clone(),
            new_path: new_path.clone(),
            expected_identity: "identity".to_string(),
        }),
    );
    assert!(lock(&suppressor.expected_rename_echoes).edges.is_empty());
}

#[test]
fn committed_scoped_echoes_swallow_events_across_debounce_tail_while_sync_guard_drops() {
    let temp = tempfile::tempdir().expect("tempdir");
    let file_path = temp.path().join("Alice/Skin/preview_custom.png");
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let other_session = WatcherSession::new_with_runtime_config(2, temp.path(), None);

    let guard = suppressor.suppress_paths([&file_path]);
    assert!(suppressor.is_path_suppressed(&file_path));
    assert!(suppressor.is_scoped_echo_suppressed(&session, &file_path));
    drop(guard);

    assert!(!suppressor.is_path_suppressed(&file_path));
    assert!(
        !suppressor.are_all_paths_committed_scoped_echo(&session, std::slice::from_ref(&file_path))
    );

    suppressor.commit_scoped_echoes(&session, std::slice::from_ref(&file_path));
    assert!(!suppressor.is_path_suppressed(&file_path));
    assert!(suppressor.is_scoped_echo_suppressed(&session, &file_path));
    assert!(
        suppressor.are_all_paths_committed_scoped_echo(&session, std::slice::from_ref(&file_path))
    );
    assert!(!suppressor.is_scoped_echo_suppressed(&other_session, &file_path));
}

#[test]
fn stitched_echo_after_observed_half_finishes_evidence_before_expiry() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("Alice");
    let target = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&source).unwrap();
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    suppressor.begin_session(&session);
    let evidence = record_rename(&suppressor, &session, &source, &target);
    let (observer, dirty) = dirty_observer();
    assert!(suppressor.observe_expected_rename_echo(
        "game",
        &session,
        &EventKind::Modify(ModifyKind::Name(RenameMode::From)),
        std::slice::from_ref(&source),
        observer.clone()
    ));
    std::fs::rename(&source, &target).unwrap();
    assert!(suppressor.commit_expected_rename_echoes(&evidence));
    assert!(suppressor.observe_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[source, target],
        observer
    ));
    lock(&suppressor.expected_rename_echoes).edges[0].expires_at = Instant::now();
    expire_edges(&suppressor.expected_rename_echoes, &suppressor.repair);
    assert_eq!(dirty.load(Ordering::Relaxed), 0);
    assert!(
        !suppressor.has_unrepaired_drops(),
        "both rename halves were observed with committed native proof"
    );
}

#[test]
fn child_and_parent_in_one_receipt_verify_folded_endpoints() {
    let temp = tempfile::tempdir().expect("tempdir");
    let parent = temp.path().join("A");
    let moved_parent = temp.path().join("DISABLED A");
    let old_child = parent.join("DISABLED X");
    let new_child = parent.join("X");
    std::fs::create_dir_all(&old_child).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let evidence = suppressor.expect_rename_echoes(
        "game",
        &session,
        [
            ExpectedRenameEcho {
                old_path: old_child.clone(),
                new_path: new_child.clone(),
                expected_identity: source_identity(&old_child),
            },
            ExpectedRenameEcho {
                old_path: parent.clone(),
                new_path: moved_parent.clone(),
                expected_identity: source_identity(&parent),
            },
        ],
    );
    std::fs::rename(&old_child, &new_child).expect("child rename");
    std::fs::rename(&parent, &moved_parent).expect("parent rename");
    assert!(suppressor.commit_expected_rename_echoes(&evidence));
    assert!(suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[old_child, new_child]
    ));
}

#[test]
fn child_echo_does_not_use_foreign_game_or_session_parent_evidence() {
    for foreign_session in [false, true] {
        let temp = tempfile::tempdir().expect("tempdir");
        let parent = temp.path().join("A");
        let moved_parent = temp.path().join("DISABLED A");
        let old_child = parent.join("DISABLED X");
        let new_child = parent.join("X");
        std::fs::create_dir_all(&old_child).expect("source");
        let suppressor = WatcherSuppressor::new(false);
        let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
        let child = record_rename(&suppressor, &session, &old_child, &new_child);
        std::fs::rename(&old_child, &new_child).expect("child rename");
        assert!(suppressor.commit_expected_rename_echoes(&child));
        let other = WatcherSession::new_with_runtime_config(2, temp.path(), None);
        let ancestor = suppressor.expect_rename_echoes(
            if foreign_session {
                "game"
            } else {
                "other-game"
            },
            if foreign_session { &other } else { &session },
            [ExpectedRenameEcho {
                old_path: parent.clone(),
                new_path: moved_parent.clone(),
                expected_identity: source_identity(&parent),
            }],
        );
        std::fs::rename(&parent, &moved_parent).expect("foreign parent rename");
        assert!(suppressor.commit_expected_rename_echoes(&ancestor));
        assert!(!suppressor.consume_expected_rename_echo(
            "game",
            &session,
            &paired_rename(),
            &[old_child, new_child]
        ));
    }
}

#[test]
fn child_echo_rejects_replaced_ancestor_even_if_child_identity_is_preserved() {
    let temp = tempfile::tempdir().expect("tempdir");
    let parent = temp.path().join("A");
    let moved_parent = temp.path().join("DISABLED A");
    let old_child = parent.join("DISABLED X");
    let new_child = parent.join("X");
    std::fs::create_dir_all(&old_child).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let child = record_rename(&suppressor, &session, &old_child, &new_child);
    std::fs::rename(&old_child, &new_child).expect("child rename");
    assert!(suppressor.commit_expected_rename_echoes(&child));
    let ancestor = record_rename(&suppressor, &session, &parent, &moved_parent);
    std::fs::rename(&parent, &moved_parent).expect("parent rename");
    assert!(suppressor.commit_expected_rename_echoes(&ancestor));
    let previous_parent = temp.path().join("Previous A");
    std::fs::rename(&moved_parent, &previous_parent).expect("external replace");
    std::fs::create_dir(&moved_parent).expect("replacement ancestor");
    std::fs::rename(previous_parent.join("X"), moved_parent.join("X"))
        .expect("preserve child identity");
    assert!(!suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[old_child, new_child]
    ));
}

#[test]
fn child_echo_follows_committed_ancestor_rename() {
    let temp = tempfile::tempdir().expect("tempdir");
    let parent = temp.path().join("A");
    let moved_parent = temp.path().join("DISABLED A");
    let old_child = parent.join("DISABLED X");
    let new_child = parent.join("X");
    std::fs::create_dir_all(&old_child).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let child = record_rename(&suppressor, &session, &old_child, &new_child);
    std::fs::rename(&old_child, &new_child).expect("child rename");
    assert!(suppressor.commit_expected_rename_echoes(&child));
    let ancestor = record_rename(&suppressor, &session, &parent, &moved_parent);
    std::fs::rename(&parent, &moved_parent).expect("parent rename");
    assert!(suppressor.commit_expected_rename_echoes(&ancestor));
    assert!(suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[old_child, new_child]
    ));
}

#[test]
fn child_echo_folds_reverse_ancestor_and_successor_child_renames() {
    let temp = tempfile::tempdir().expect("tempdir");
    let parent = temp.path().join("A");
    let moved_parent = temp.path().join("DISABLED A");
    let old_child = parent.join("DISABLED X");
    let new_child = parent.join("X");
    std::fs::create_dir_all(&old_child).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let mut paths = Vec::new();
    for (old_path, new_path) in [
        (old_child.clone(), new_child.clone()),
        (parent.clone(), moved_parent.clone()),
        (moved_parent.join("X"), moved_parent.join("DISABLED X")),
        (moved_parent.clone(), parent.clone()),
    ] {
        let evidence = record_rename(&suppressor, &session, &old_path, &new_path);
        std::fs::rename(&old_path, &new_path).expect("rename");
        assert!(suppressor.commit_expected_rename_echoes(&evidence));
        paths.push([old_path, new_path]);
    }
    for echo in paths {
        assert!(suppressor.consume_expected_rename_echo("game", &session, &paired_rename(), &echo));
    }
}

#[test]
fn child_echo_waits_for_planned_ancestor_and_rejects_parent_reoccupation() {
    let temp = tempfile::tempdir().expect("tempdir");
    let parent = temp.path().join("A");
    let moved_parent = temp.path().join("DISABLED A");
    let old_child = parent.join("DISABLED X");
    let new_child = parent.join("X");
    std::fs::create_dir_all(&old_child).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let child = record_rename(&suppressor, &session, &old_child, &new_child);
    std::fs::rename(&old_child, &new_child).expect("child rename");
    assert!(suppressor.commit_expected_rename_echoes(&child));
    let ancestor = record_rename(&suppressor, &session, &parent, &moved_parent);
    std::fs::rename(&parent, &moved_parent).expect("parent rename");
    let (observer, dirty) = dirty_observer();
    assert!(suppressor.observe_expected_rename_echo(
        "game",
        &session,
        &EventKind::Modify(ModifyKind::Name(RenameMode::From)),
        std::slice::from_ref(&old_child),
        observer
    ));
    assert_eq!(dirty.load(Ordering::Relaxed), 0);
    assert!(suppressor.commit_expected_rename_echoes(&ancestor));
    assert_eq!(dirty.load(Ordering::Relaxed), 0);
    // Consumed parent evidence remains needed by an outstanding child half.
    assert!(suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired_rename(),
        &[parent.clone(), moved_parent]
    ));
    suppressor
        .mark_rename_echoes_reconciled_through(&session, suppressor.expected_echo_watermark());
    assert!(lock(&suppressor.expected_rename_echoes)
        .edges
        .iter()
        .any(|edge| edge.belongs_to(&ancestor)));
    std::fs::create_dir(&parent).expect("external replacement parent");
    assert!(!suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &EventKind::Modify(ModifyKind::Name(RenameMode::To)),
        &[new_child]
    ));
}

#[test]
fn folded_reverse_rename_echo_completes_the_maximal_committed_chain() {
    for count in [2, 3, 4] {
        let temp = tempfile::tempdir().expect("tempdir");
        let enabled = temp.path().join("Alice");
        let disabled = temp.path().join("DISABLED Alice");
        std::fs::create_dir(&enabled).expect("source");
        let suppressor = WatcherSuppressor::new(false);
        let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
        suppressor.begin_session(&session);
        for index in 0..count {
            let (old_path, new_path) = if index % 2 == 0 {
                (&enabled, &disabled)
            } else {
                (&disabled, &enabled)
            };
            let evidence = record_rename(&suppressor, &session, old_path, new_path);
            std::fs::rename(old_path, new_path).expect("rename");
            assert!(suppressor.commit_expected_rename_echoes(&evidence));
        }
        let endpoint = if count % 2 == 0 { &enabled } else { &disabled };
        let (observer, dirty) = dirty_observer();
        assert!(
            suppressor.observe_expected_rename_echo(
                "game",
                &session,
                &paired_rename(),
                &[enabled.clone(), endpoint.clone()],
                observer,
            ),
            "folded {count}-edge observation"
        );
        {
            let mut ledger = lock(&suppressor.expected_rename_echoes);
            assert!(
                ledger.edges.iter().all(PendingRenameEcho::completed),
                "all {count} edges must be covered"
            );
            for edge in &mut ledger.edges {
                edge.expires_at = Instant::now();
            }
        }
        expire_edges(&suppressor.expected_rename_echoes, &suppressor.repair);
        assert!(!suppressor.has_unrepaired_drops());
        assert_eq!(dirty.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn folded_pending_reverse_echo_waits_for_commit_and_releases_abort() {
    for outcome in ["commit", "abort", "expire"] {
        let temp = tempfile::tempdir().expect("tempdir");
        let enabled = temp.path().join("Alice");
        let disabled = temp.path().join("DISABLED Alice");
        std::fs::create_dir(&enabled).expect("source");
        let suppressor = WatcherSuppressor::new(false);
        let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
        suppressor.begin_session(&session);
        let first = record_rename(&suppressor, &session, &enabled, &disabled);
        std::fs::rename(&enabled, &disabled).expect("disable");
        assert!(suppressor.commit_expected_rename_echoes(&first));
        let second = record_rename(&suppressor, &session, &disabled, &enabled);
        std::fs::rename(&disabled, &enabled).expect("enable before durable commit");
        let paths = [enabled.clone(), enabled.clone()];
        let (observer, dirty) = dirty_observer();
        assert!(suppressor.observe_expected_rename_echo(
            "game",
            &session,
            &paired_rename(),
            &paths,
            observer
        ));
        assert!(!suppressor.is_committed_rename_echo(&session, &paired_rename(), &paths));
        assert_eq!(dirty.load(Ordering::Relaxed), 0);
        if outcome == "commit" {
            assert!(suppressor.commit_expected_rename_echoes(&second));
        } else if outcome == "abort" {
            std::fs::rename(&enabled, &disabled).expect("rollback");
            suppressor.discard_expected_rename_echoes(&second);
        }
        for edge in &mut lock(&suppressor.expected_rename_echoes).edges {
            edge.expires_at = Instant::now();
        }
        expire_edges(&suppressor.expected_rename_echoes, &suppressor.repair);
        assert_eq!(suppressor.has_unrepaired_drops(), outcome != "commit");
        assert_eq!(dirty.load(Ordering::Relaxed) == 0, outcome == "commit");
    }
}

#[test]
fn folded_rename_rejects_replaced_discontinuous_and_foreign_chains() {
    for failure in ["replacement", "discontinuous", "foreign"] {
        let temp = tempfile::tempdir().expect("tempdir");
        let enabled = temp.path().join("Alice");
        let disabled = temp.path().join("DISABLED Alice");
        std::fs::create_dir(&enabled).expect("source");
        let suppressor = WatcherSuppressor::new(false);
        let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
        suppressor.begin_session(&session);
        for (old_path, new_path) in [(&enabled, &disabled), (&disabled, &enabled)] {
            let evidence = record_rename(&suppressor, &session, old_path, new_path);
            std::fs::rename(old_path, new_path).expect("rename");
            assert!(suppressor.commit_expected_rename_echoes(&evidence));
        }
        match failure {
            "replacement" => {
                std::fs::rename(&enabled, temp.path().join("OriginalAlice"))
                    .expect("move original");
                std::fs::create_dir(&enabled).expect("replacement");
            }
            "discontinuous" => {
                lock(&suppressor.expected_rename_echoes).edges[1].old_key =
                    rename_location_key(&temp.path().join("Untracked"))
            }
            "foreign" => lock(&suppressor.expected_rename_echoes).edges[1].game_id = "other".into(),
            _ => unreachable!(),
        }
        let (observer, _) = dirty_observer();
        assert!(
            !suppressor.observe_expected_rename_echo(
                "game",
                &session,
                &paired_rename(),
                &[enabled.clone(), enabled],
                observer,
            ),
            "must reject {failure}"
        );
        assert!(lock(&suppressor.expected_rename_echoes)
            .edges
            .iter()
            .all(|edge| !edge.completed()));
    }
}

#[test]
fn rapid_reverse_lineage_consumes_all_delayed_echoes_without_repair() {
    // This stresses lineage, not wall-clock expiry; parallel filesystem load can exceed the production TTL.
    const STRESS_ECHO_WINDOW: Duration = Duration::from_secs(300);
    let temp = tempfile::tempdir().expect("tempdir");
    let enabled = temp.path().join("Alice");
    let disabled = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&enabled).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    suppressor.begin_session(&session);
    let mut renames = Vec::new();
    for index in 0..1000 {
        let (old_path, new_path) = if index % 2 == 0 {
            (&enabled, &disabled)
        } else {
            (&disabled, &enabled)
        };
        let evidence = record_rename(&suppressor, &session, old_path, new_path);
        lock(&suppressor.expected_rename_echoes)
            .edges
            .last_mut()
            .expect("recorded stress echo")
            .expires_at = Instant::now() + STRESS_ECHO_WINDOW;
        std::fs::rename(old_path, new_path).expect("rename");
        assert!(suppressor.commit_expected_rename_echoes(&evidence));
        renames.push([old_path.clone(), new_path.clone()]);
    }
    for paths in renames {
        assert!(suppressor.consume_expected_rename_echo(
            "game",
            &session,
            &paired_rename(),
            &paths
        ));
    }
    assert!(enabled.is_dir());
    assert!(!disabled.exists());
    assert!(!suppressor.has_unrepaired_drops());
    suppressor
        .mark_rename_echoes_reconciled_through(&session, suppressor.expected_echo_watermark());
    assert!(lock(&suppressor.expected_rename_echoes).edges.is_empty());
}

#[test]
fn verified_watermark_preserves_newer_and_planned_evidence() {
    let temp = tempfile::tempdir().expect("tempdir");
    let enabled = temp.path().join("Alice");
    let disabled = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&enabled).expect("source");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let first = record_rename(&suppressor, &session, &enabled, &disabled);
    std::fs::rename(&enabled, &disabled).expect("disable");
    assert!(suppressor.commit_expected_rename_echoes(&first));
    let watermark = suppressor.expected_echo_watermark();
    let second = record_rename(&suppressor, &session, &disabled, &enabled);
    suppressor.mark_rename_echoes_reconciled_through(&session, watermark);
    let ledger = lock(&suppressor.expected_rename_echoes);
    assert_eq!(ledger.edges.len(), 2);
    assert!(ledger.edges[1].belongs_to(&second));
}

#[test]
fn releasing_one_guard_keeps_overlapping_and_duplicate_registrations_live() {
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let first = suppressor.suppress_paths([Path::new("C:/Mods/Alice"), Path::new("C:/Mods/Bob")]);
    let second =
        suppressor.suppress_paths([Path::new("C:/Mods/Alice/Blue"), Path::new("C:/Mods/Alice")]);

    drop(first);
    assert!(suppressor.is_path_suppressed(Path::new("C:/Mods/Alice/Blue/preview.png")));
    assert!(!suppressor.is_path_suppressed(Path::new("C:/Mods/Bob/mod.ini")));

    drop(second);
    assert!(!suppressor.is_path_suppressed(Path::new("C:/Mods/Alice/Blue/preview.png")));
}

#[test]
fn one_guard_collapses_duplicate_and_nested_paths() {
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let guard = suppressor.suppress_paths([
        Path::new("C:/Mods/Alice"),
        Path::new("C:/Mods/Alice"),
        Path::new("C:/Mods/Alice/Blue"),
    ]);

    assert!(suppressor.is_path_suppressed(Path::new("C:/Mods/Alice/Blue/preview.png")));
    drop(guard);
    assert!(!suppressor.is_path_suppressed(Path::new("C:/Mods/Alice/Blue/preview.png")));
}

#[test]
fn delayed_reverse_rename_echo_uses_latest_identity_endpoint() {
    let temp = tempfile::tempdir().expect("tempdir");
    let enabled = temp.path().join("Alice");
    let disabled = temp.path().join("DISABLED Alice");
    std::fs::create_dir(&enabled).expect("source");
    let identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            &enabled,
        )
        .expect("identity");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let first = suppressor.expect_rename_echoes(
        "game",
        &session,
        [ExpectedRenameEcho {
            old_path: enabled.clone(),
            new_path: disabled.clone(),
            expected_identity: identity.clone(),
        }],
    );
    std::fs::rename(&enabled, &disabled).expect("disable");
    assert!(suppressor.commit_expected_rename_echoes(&first));
    let second = suppressor.expect_rename_echoes(
        "game",
        &session,
        [ExpectedRenameEcho {
            old_path: disabled.clone(),
            new_path: enabled.clone(),
            expected_identity: identity,
        }],
    );
    std::fs::rename(&disabled, &enabled).expect("enable");
    assert!(suppressor.commit_expected_rename_echoes(&second));

    let paired = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
    assert!(suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired,
        &[enabled.clone(), disabled.clone()]
    ));
    assert!(suppressor.consume_expected_rename_echo(
        "game",
        &session,
        &paired,
        &[disabled, enabled]
    ));
}

#[test]
fn partial_batch_keeps_echo_evidence_only_for_applied_renames() {
    let temp = tempfile::tempdir().expect("tempdir");
    let first_old = temp.path().join("DISABLED Alice");
    let first_new = temp.path().join("Alice");
    let second_old = temp.path().join("DISABLED Bob");
    let second_new = temp.path().join("Bob");
    std::fs::create_dir(&first_old).expect("first source");
    std::fs::create_dir(&second_old).expect("second source");
    let first_identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            &first_old,
        )
        .expect("first identity");
    let second_identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            &second_old,
        )
        .expect("second identity");
    let suppressor = WatcherSuppressor::new(false);
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    let evidence = suppressor.expect_rename_echoes(
        "game-1",
        &session,
        [
            ExpectedRenameEcho {
                old_path: first_old.clone(),
                new_path: first_new.clone(),
                expected_identity: first_identity,
            },
            ExpectedRenameEcho {
                old_path: second_old.clone(),
                new_path: second_new.clone(),
                expected_identity: second_identity,
            },
        ],
    );
    suppressor
        .retain_expected_rename_echoes(&evidence, [(first_old.as_path(), first_new.as_path())]);
    std::fs::rename(&first_old, &first_new).expect("first rename");
    std::fs::rename(&second_old, &second_new).expect("second rename");
    assert!(suppressor.commit_expected_rename_echoes(&evidence));
    let kind = EventKind::Modify(ModifyKind::Name(RenameMode::Both));

    assert!(suppressor.consume_expected_rename_echo(
        "game-1",
        &session,
        &kind,
        &[first_old, first_new],
    ));
    assert!(!suppressor.consume_expected_rename_echo(
        "game-1",
        &session,
        &kind,
        &[second_old, second_new],
    ));
}

#[test]
fn path_suppression_guard_commits_scoped_tail_and_releases_live_guard_on_drop() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("ModA");
    std::fs::create_dir_all(&target).expect("mkdir");
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let session = WatcherSession::new_with_runtime_config(1, temp.path(), None);
    suppressor.begin_session(&session);

    let guard = suppressor.suppress_paths([&target]);
    assert!(suppressor.is_path_suppressed(&target));
    suppressor.commit_scoped_echoes(&session, [&target]);
    drop(guard);

    // Live registration is released immediately, while the committed debounce tail
    // continues swallowing echoes for the active session.
    assert!(!suppressor.is_path_suppressed(&target));
    assert!(suppressor.is_scoped_echo_suppressed(&session, &target.join("mod.ini")));
    assert!(suppressor.are_all_paths_committed_scoped_echo(&session, &[target.join("mod.ini")]));
}

#[test]
fn suppress_paths_handles_large_sibling_burst_in_linear_ancestor_time() {
    let temp = tempfile::tempdir().expect("tempdir");
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let paths: Vec<PathBuf> = (0..2500)
        .map(|i| temp.path().join(format!("Char_{i:04}")))
        .collect();
    let guard = suppressor.suppress_paths(&paths);
    assert!(suppressor.is_path_suppressed(&paths[0]));
    assert!(suppressor.is_path_suppressed(&paths[2499]));
    drop(guard);
    assert!(!suppressor.is_path_suppressed(&paths[0]));
}
