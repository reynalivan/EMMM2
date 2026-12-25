use super::{
    background_phase_for_reconcile_status, checked_resolution_path, clean_focus_snapshot,
    ensure_onboarding_handoff_if_applied, manual_reconcile_runtime_request,
    persist_pending_background_games, should_wait_for_initial_recovery,
};
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness;
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileReason, DiskReconcileResult, DiskReconcileScanScope, DiskReconcileStatus,
    OnboardingIndexingBackgroundPhase,
};
use crate::modules::system::api::app::post_apply::RuntimeSyncRequest;
use std::path::Path;

#[test]
fn onboarding_progress_recheck_has_a_new_owned_pass_id() {
    assert_eq!(
        super::onboarding_progress_run_id("session", "game", 0),
        "session:game"
    );
    assert_eq!(
        super::onboarding_progress_run_id("session", "game", 1),
        "session:game:1"
    );
    assert_eq!(
        super::onboarding_progress_run_id("session", "game", 2),
        "session:game:2"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inactive_source_rebind_preserves_active_session_and_native_receiver() {
    inactive_source_fixture(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inactive_source_cached_coverage_preserves_active_session_and_native_receiver() {
    inactive_source_fixture(false).await;
}

async fn inactive_source_fixture(rebind_root: bool) {
    use crate::modules::workspace::api::scanner::watcher::{
        watch_mod_directory_with_runtime_config, ModWatchEvent, WatcherState,
    };
    let temp = tempfile::tempdir().expect("temp");
    let active_root = temp.path().join("A/Mods");
    let old_root = temp.path().join("BOld/Mods");
    let new_root = temp.path().join("BNew/Mods");
    for root in [&active_root, &old_root, &new_root] {
        std::fs::create_dir_all(root).expect("root");
    }
    let runtime_a = active_root.parent().expect("importer").join("d3dx.ini");
    let runtime_old_b = old_root.parent().expect("importer").join("d3dx.ini");
    let runtime_new_b = new_root.parent().expect("importer").join("d3dx.ini");
    let target_root = if rebind_root { &new_root } else { &old_root };
    let target_runtime = if rebind_root {
        &runtime_new_b
    } else {
        &runtime_old_b
    };
    let factory_calls = std::sync::atomic::AtomicUsize::new(0);
    let watcher = WatcherState::new();
    let active_session =
        watcher.prepare_session_with_runtime_config(&active_root, Some(&runtime_a));
    let (active, mut receiver) = watch_mod_directory_with_runtime_config(
        &active_root,
        Some(&runtime_a),
        watcher.suppressor.clone(),
        active_session.clone(),
    )
    .expect("active A");
    watcher.publish_session(&active_session);
    *crate::shared::sync::lock(&watcher.watcher) = Some(active);
    let old_session = watcher.prepare_session_with_runtime_config(&old_root, Some(&runtime_old_b));
    let (old, old_receiver) = watch_mod_directory_with_runtime_config(
        &old_root,
        Some(&runtime_old_b),
        watcher.suppressor.clone(),
        old_session.clone(),
    )
    .expect("inactive B");
    let original_inactive_generation = old_session.generation();
    watcher.install_inactive_watcher(
        "B".into(),
        &old_root,
        Some(&runtime_old_b),
        old_session,
        old,
        old_receiver,
    );
    let state =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        );
    let _activation_guard = state.activation_guard().await;
    state.begin_authority_session_with_coverage("A", &active_root, &active_session);
    let mut baseline = source_baseline("A");
    state.record_result("A", &mut baseline);
    assert!(state.mark_authority_reconciled(
        "A",
        &active_root,
        active_session.generation(),
        0,
        &baseline,
        &[]
    ));
    super::restart_source_watcher(
        &watcher,
        Some("A"),
        super::SourceWatcherTarget {
            game_id: "B",
            mods_root: target_root,
            runtime_config_path: target_runtime,
        },
        |scope, target| {
            let watcher = &watcher;
            let state = &state;
            let factory_calls = &factory_calls;
            async move {
                assert!(matches!(scope, super::SourceWatcherScope::Inactive));
                if watcher
                    .inactive_watcher_session(
                        target.game_id,
                        target.mods_root,
                        Some(target.runtime_config_path),
                    )
                    .is_some()
                {
                    return Ok(());
                }
                factory_calls.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                let session = watcher.prepare_session_with_runtime_config(
                    target.mods_root,
                    Some(target.runtime_config_path),
                );
                let root = target.mods_root.to_path_buf();
                let runtime = target.runtime_config_path.to_path_buf();
                let suppressor = watcher.suppressor.clone();
                let candidate = session.clone();
                let (inactive, inactive_receiver) = tokio::task::spawn_blocking(move || {
                    watch_mod_directory_with_runtime_config(
                        &root,
                        Some(&runtime),
                        suppressor,
                        candidate,
                    )
                })
                .await
                .expect("registration task")?;
                state.begin_authority_session_with_coverage(
                    target.game_id,
                    target.mods_root,
                    &session,
                );
                watcher.install_inactive_watcher(
                    target.game_id.into(),
                    target.mods_root,
                    Some(target.runtime_config_path),
                    session,
                    inactive,
                    inactive_receiver,
                );
                Ok(())
            }
        },
    )
    .await
    .expect("source watcher rebind");
    assert!(
        watcher.is_current_session(&active_session),
        "inactive source repair must preserve the active session"
    );
    assert!(crate::shared::sync::lock(&watcher.watcher).is_some());
    assert!(matches!(state.authority_catch_up("A", &active_root, active_session.generation()), crate::modules::reconciliation::api::disk_reconcile::orchestrator::AuthorityCatchUp::Clean { .. }));
    let installed = watcher
        .inactive_watcher_session("B", target_root, Some(target_runtime))
        .expect("target root and native runtime parent are covered");
    if rebind_root {
        assert!(watcher
            .inactive_watcher_session("B", &old_root, Some(&runtime_old_b))
            .is_none());
        assert_ne!(installed, original_inactive_generation);
        assert_eq!(factory_calls.load(std::sync::atomic::Ordering::Acquire), 1);
    } else {
        assert_eq!(installed, original_inactive_generation);
        assert_eq!(factory_calls.load(std::sync::atomic::Ordering::Acquire), 0);
    }
    let event_path = active_root.join("still-active.ini");
    std::fs::write(&event_path, "[Constants]\n").expect("active event");
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let event = receiver
                .recv()
                .await
                .expect("active event receiver remains open");
            if matches!(event, ModWatchEvent::Created(path) if Path::new(&path) == event_path) {
                break;
            }
        }
    })
    .await
    .expect("active receiver observes after inactive rebind");
}

fn source_baseline(game_id: &str) -> DiskReconcileResult {
    DiskReconcileResult {
        game_id: game_id.into(),
        reconcile_revision: 0,
        reason: DiskReconcileReason::ManualRepair,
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
fn clean_focus_snapshot_preserves_revision_without_replaying_changes() {
    let result = DiskReconcileResult {
        game_id: "game-1".to_string(),
        reconcile_revision: 7,
        reason: DiskReconcileReason::WatcherBatch,
        status: DiskReconcileStatus::Applied,
        scan_scope: DiskReconcileScanScope::Full,
        folder_conflicts: vec![],
        rename_confirmations: vec![],
        error_message: None,
        changed_roots: vec!["Alice".to_string()],
        objects_changed: true,
        folders_changed: true,
        collections_changed: true,
        runtime_file_changed: true,
        thumbnail_roots: vec!["Alice".to_string()],
        cleared_selection_paths: vec!["Alice".to_string()],
        path_updates: vec![],
        collection_reference_impact: Default::default(),
        change_summary: Default::default(),
        pending_runtime_effects: Default::default(),
        warnings: vec![],
    };
    let snapshot = clean_focus_snapshot(result, DiskReconcileReason::WindowRefocused);
    assert_eq!(snapshot.reconcile_revision, 7);
    assert_eq!(snapshot.reason, DiskReconcileReason::WindowRefocused);
    assert_eq!(snapshot.status, DiskReconcileStatus::Applied);
    assert_eq!(snapshot.scan_scope, DiskReconcileScanScope::None);
    assert!(snapshot.changed_roots.is_empty());
    assert!(!snapshot.objects_changed);
    assert!(!snapshot.folders_changed);
    assert!(!snapshot.collections_changed);
    assert!(!snapshot.runtime_file_changed);
    assert!(snapshot.thumbnail_roots.is_empty());
    assert!(snapshot.cleared_selection_paths.is_empty());
}
#[test]
fn rename_confirmation_paths_must_be_relative_and_contained() {
    let root = std::path::Path::new("E:/Mods");
    assert!(checked_resolution_path(root, "Alice/Blue").is_ok());
    assert!(checked_resolution_path(root, "../Outside").is_err());
    assert!(checked_resolution_path(root, "E:/Outside").is_err());
    assert!(checked_resolution_path(root, "Alice/../Outside").is_err());
}

#[test]
fn mods_entry_reuses_an_in_flight_initial_recovery() {
    assert!(should_wait_for_initial_recovery(
        &DiskReconcileReason::ModsViewEntered,
        InitialRecoveryReadiness::Syncing { generation: 1 },
    ));
    assert!(!should_wait_for_initial_recovery(
        &DiskReconcileReason::WatcherBatch,
        InitialRecoveryReadiness::Syncing { generation: 1 },
    ));
}

#[test]
fn manual_reconcile_keeps_known_roots_scoped_for_runtime() {
    use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope;
    assert!(matches!(
        manual_reconcile_runtime_request(
            DiskReconcileScanScope::Scoped,
            &["Character/Mod A".to_string()],
        ),
        RuntimeSyncRequest::ScopedRoots { .. }
    ));
    assert!(matches!(
        manual_reconcile_runtime_request(DiskReconcileScanScope::Scoped, &[]),
        RuntimeSyncRequest::Full
    ));
    assert!(matches!(
        manual_reconcile_runtime_request(
            DiskReconcileScanScope::Full,
            &["Character/Mod A".to_string()],
        ),
        RuntimeSyncRequest::Full
    ));
}

#[test]
fn onboarding_background_ready_requires_an_applied_reconcile_status() {
    for status in [
        DiskReconcileStatus::Applied,
        DiskReconcileStatus::AppliedWithFolderConflicts,
    ] {
        assert_eq!(
            background_phase_for_reconcile_status(&status),
            OnboardingIndexingBackgroundPhase::Ready
        );
    }
    for status in [
        DiskReconcileStatus::SourceUnavailable,
        DiskReconcileStatus::NeedsRenameConfirmation,
    ] {
        assert_eq!(
            background_phase_for_reconcile_status(&status),
            OnboardingIndexingBackgroundPhase::NeedsAttention
        );
    }
}

#[test]
fn applied_first_game_requires_watcher_handoff_before_onboarding_completes() {
    assert!(ensure_onboarding_handoff_if_applied(&DiskReconcileStatus::Applied, false).is_err());
    assert!(ensure_onboarding_handoff_if_applied(
        &DiskReconcileStatus::AppliedWithFolderConflicts,
        false,
    )
    .is_err());
    assert!(ensure_onboarding_handoff_if_applied(&DiskReconcileStatus::Applied, true).is_ok());
    assert!(
        ensure_onboarding_handoff_if_applied(&DiskReconcileStatus::SourceUnavailable, false,)
            .is_ok()
    );
}

#[tokio::test]
async fn ready_activation_is_not_resurrected_in_pending_background_games() {
    use crate::modules::reconciliation::application::disk_reconcile::onboarding_recovery::load_pending_game_ids;
    use crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore;
    use crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase;

    let temp = tempfile::tempdir().expect("tempdir");
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(temp.path().join("app.db"))
                .create_if_missing(true),
        )
        .await
        .expect("test database");
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("migrated database");
    let sessions = OnboardingIndexingSessionStore::new();
    let game_ids = vec!["already-ready".to_string(), "later".to_string()];
    let status = sessions
        .begin_resumed_background(&game_ids)
        .expect("background status");
    sessions
        .set_background_phase(
            &status.session_id,
            "already-ready",
            OnboardingIndexingBackgroundPhase::Ready,
        )
        .expect("activated game is ready");

    persist_pending_background_games(&pool, &sessions, &status.session_id, &game_ids)
        .await
        .expect("persist unfinished games");
    assert_eq!(
        load_pending_game_ids(&pool)
            .await
            .expect("load pending games"),
        vec!["later".to_string()]
    );
}
