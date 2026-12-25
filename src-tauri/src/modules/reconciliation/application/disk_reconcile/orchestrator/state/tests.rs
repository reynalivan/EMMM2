#[cfg(test)]
mod initial_recovery_tests {
    use super::super::{
        AuthorityCatchUp, DiskReconcileState, GameAuthorityState, InitialRecoveryClaim,
        InitialRecoveryOutcome, InitialRecoveryReadiness,
    };
    use crate::modules::reconciliation::application::disk_reconcile::types::{
        DiskReconcileReason, DiskReconcileResult, DiskReconcileScanScope, DiskReconcileStatus,
    };
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn workspace_gate_waits_until_initial_recovery_is_terminal() {
        let state = Arc::new(DiskReconcileState::new());
        let generation = state.mark_initial_recovery_pending("game");
        let waiting_state = Arc::clone(&state);
        let waiter =
            tokio::spawn(async move { waiting_state.claim_initial_recovery("game").await });
        let mut waiter = waiter;
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut waiter)
            .await
            .is_err());

        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Failed("disk unavailable".to_string()),
        );
        let claim = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("gate should open")
            .expect("waiter should complete");
        assert!(matches!(
            claim,
            InitialRecoveryClaim::Finished(InitialRecoveryOutcome::Failed(message))
                if message == "disk unavailable"
        ));
    }

    #[test]
    fn recovery_readiness_reports_pending_without_waiting_for_completion() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");

        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Syncing { generation }
        );
    }

    #[tokio::test]
    async fn bound_pending_owner_is_joined_without_claiming_another_run() {
        let temp = tempfile::tempdir().expect("root");
        let runtime = temp.path().join("d3dx.ini");
        let state = DiskReconcileState::new();
        let generation =
            state.mark_initial_recovery_pending_for_root("game", temp.path(), &runtime);
        assert!(state.initial_recovery_owner_matches_configuration(
            "game",
            generation,
            temp.path(),
            &runtime
        ));
        let (joined, binding) = state
            .joinable_initial_recovery_binding("game", temp.path(), &runtime)
            .expect("matching owner");
        assert_eq!(joined, generation);
        assert!(
            matches!(state.start_initial_recovery("game"), super::super::InitialRecoveryStart::Syncing { generation: current } if current == generation)
        );
        let waiting = state.wait_initial_recovery_generation("game", generation, &binding);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut waiting)
                .await
                .is_err()
        );
        assert!(state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Failed("source unavailable".into())
        ));
        assert!(
            matches!(waiting.await, Some(InitialRecoveryOutcome::Failed(message)) if message == "source unavailable")
        );
    }

    #[test]
    fn completed_binding_requires_live_authority_after_receiver_ends() {
        let temp = tempfile::tempdir().expect("mods");
        let late_path = temp.path().join("Late");
        std::fs::create_dir(&late_path).expect("scope");
        let scope = vec![late_path.to_string_lossy().into_owned()];
        let runtime = temp.path().join("d3dx.ini");
        let state = DiskReconcileState::new();
        state.begin_authority_session("game", temp.path(), 1);
        let mut baseline = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut baseline);
        assert!(state.mark_authority_reconciled("game", temp.path(), 1, 0, &baseline, &[]));
        let generation =
            state.mark_initial_recovery_pending_for_root("game", temp.path(), &runtime);
        assert!(state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(baseline.clone()))
        ));
        assert!(state
            .joinable_initial_recovery_binding("game", temp.path(), &runtime)
            .is_some());
        assert!(state.trusted_toggle_session_is_ready("game", temp.path(), &scope, 1));
        state.end_authority_session("game", 1, temp.path());
        assert!(!state.trusted_toggle_session_is_ready("game", temp.path(), &scope, 1));
        assert!(
            state
                .joinable_initial_recovery_binding("game", temp.path(), &runtime)
                .is_none(),
            "completed recovery cannot wait on a receiver that has ended"
        );
        state.observe_authority_event("game", 1, temp.path(), &[late_path], false);
        let observed = state
            .authority_event_generation("game", 1)
            .expect("session high-water mark retained");
        let mut repaired = baseline;
        state.record_result("game", &mut repaired);
        assert!(
            !state.mark_authority_reconciled("game", temp.path(), 1, observed, &repaired, &[]),
            "a late observation and full DB result cannot resurrect ended coverage"
        );
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        assert!(matches!(
            state.authority_catch_up("game", temp.path(), 1),
            AuthorityCatchUp::Full { .. }
        ));
        state.begin_authority_session("game", temp.path(), 2);
        assert!(state.mark_authority_reconciled("game", temp.path(), 2, 0, &repaired, &[]));
        assert!(state
            .joinable_initial_recovery_binding("game", temp.path(), &runtime)
            .is_some());
    }

    #[test]
    fn completed_binding_without_registered_authority_cannot_join() {
        let temp = tempfile::tempdir().expect("mods");
        let runtime = temp.path().join("d3dx.ini");
        let state = DiskReconcileState::new();
        let generation =
            state.mark_initial_recovery_pending_for_root("game", temp.path(), &runtime);
        assert!(
            state
                .joinable_initial_recovery_binding("game", temp.path(), &runtime)
                .is_some(),
            "the pending owner may join before native registration"
        );
        assert!(state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(recovery_result(
                DiskReconcileStatus::Applied
            )))
        ));
        assert!(
            state
                .joinable_initial_recovery_binding("game", temp.path(), &runtime)
                .is_none(),
            "an applied result alone does not prove live watcher coverage"
        );
    }

    #[tokio::test]
    async fn exact_pending_waiter_exits_on_reset_without_taking_run() {
        let temp = tempfile::tempdir().expect("root");
        let runtime = temp.path().join("d3dx.ini");
        let state = DiskReconcileState::new();
        let generation =
            state.mark_initial_recovery_pending_for_root("game", temp.path(), &runtime);
        let (_, binding) = state
            .joinable_initial_recovery_binding("game", temp.path(), &runtime)
            .expect("owner");
        let waiting = state.wait_initial_recovery_generation("game", generation, &binding);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut waiting)
                .await
                .is_err()
        );
        state.reset_initial_recovery("game");
        assert!(tokio::time::timeout(Duration::from_secs(1), &mut waiting)
            .await
            .expect("reset wake")
            .is_none());
        assert!(matches!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Unstarted { .. }
        ));
        assert!(!state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(recovery_result(
                DiskReconcileStatus::Applied
            )))
        ));
    }

    #[tokio::test]
    async fn revisioned_settings_snapshot_reads_while_activation_and_recovery_are_pending() {
        let db = crate::test_utils::init_test_db().await;
        let config =
            crate::modules::settings::api::config::ConfigService::new_for_test_async(db.pool).await;
        let state = DiskReconcileState::new();
        let _native_activation_guard = state.activation_guard().await;
        let generation = state.mark_initial_recovery_pending("game");
        let snapshot = config.get_settings();
        assert_eq!(snapshot.revision, config.get_settings().revision);
        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Syncing { generation }
        );
    }

    #[test]
    fn pending_owner_rejects_replaced_root_runtime_change_and_unbound_gate() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("Mods");
        std::fs::create_dir(&root).expect("mods");
        let runtime = temp.path().join("d3dx.ini");
        let state = DiskReconcileState::new();
        state.mark_initial_recovery_pending("game");
        assert!(state
            .joinable_initial_recovery_binding("game", &root, &runtime)
            .is_none());
        let generation = state.mark_initial_recovery_pending_for_root("game", &root, &runtime);
        assert!(state
            .joinable_initial_recovery_binding("game", &root, &temp.path().join("other.ini"))
            .is_none());
        std::fs::rename(&root, temp.path().join("RetiredMods")).expect("replace original");
        std::fs::create_dir(&root).expect("replacement");
        assert!(state
            .joinable_initial_recovery_binding("game", &root, &runtime)
            .is_none());
        assert!(!state.initial_recovery_generation_is_current("game", generation));
        assert!(
            !state.finish_initial_recovery(
                "game",
                generation,
                InitialRecoveryOutcome::Completed(Box::new(recovery_result(
                    DiskReconcileStatus::Applied
                )))
            ),
            "an old physical owner cannot complete a replacement root"
        );
    }

    #[tokio::test]
    async fn invalid_bound_owner_wakes_legacy_read_waiter_with_failure() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("Mods");
        std::fs::create_dir(&root).expect("mods");
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending_for_root(
            "game",
            &root,
            &temp.path().join("d3dx.ini"),
        );
        let waiting = state.claim_initial_recovery("game");
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut waiting)
                .await
                .is_err()
        );
        std::fs::rename(&root, temp.path().join("RetiredMods")).expect("move root");
        std::fs::create_dir(&root).expect("replacement root");
        assert!(!state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(recovery_result(
                DiskReconcileStatus::Applied
            )))
        ));
        let terminal = tokio::time::timeout(Duration::from_millis(100), &mut waiting)
            .await
            .expect("ownership loss must wake existing read waiters");
        assert!(matches!(
            terminal,
            InitialRecoveryClaim::Finished(InitialRecoveryOutcome::Failed(_))
        ));
        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Failed { generation }
        );
    }

    #[test]
    fn bound_owner_rejects_same_path_runtime_parent_replacement() {
        let temp = tempfile::tempdir().expect("temp");
        let mods_root = temp.path().join("Mods");
        let importer = temp.path().join("Importer");
        std::fs::create_dir(&mods_root).expect("mods");
        std::fs::create_dir(&importer).expect("importer");
        let runtime = importer.join("d3dx.ini");
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending_for_root("game", &mods_root, &runtime);
        assert!(state
            .joinable_initial_recovery_binding("game", &mods_root, &runtime)
            .is_some());
        std::fs::rename(&importer, temp.path().join("RetiredImporter"))
            .expect("replace runtime parent");
        std::fs::create_dir(&importer).expect("replacement importer");
        assert!(
            state
                .joinable_initial_recovery_binding("game", &mods_root, &runtime)
                .is_none(),
            "a lexical runtime path cannot prove replacement parent coverage"
        );
        assert!(!state.initial_recovery_generation_is_current("game", generation));
    }

    #[test]
    fn invalid_identity_cache_cannot_be_healed_by_database_repair_alone() {
        let temp = tempfile::tempdir().expect("mods");
        let state = DiskReconcileState::new();
        let watcher = crate::modules::workspace::api::scanner::watcher::WatcherState::new();
        let session = watcher.begin_session(temp.path());
        state.begin_authority_session_with_coverage("game", temp.path(), &session);
        let validity = session.identity_cache_validity();
        let mut baseline = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut baseline);
        assert!(state.mark_authority_reconciled("game", temp.path(), 1, 0, &baseline, &[]));
        let generation = state.mark_initial_recovery_pending_for_root(
            "game",
            temp.path(),
            &temp.path().join("d3dx.ini"),
        );
        assert!(state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(baseline.clone()))
        ));
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
        assert!(state
            .joinable_initial_recovery_binding("game", temp.path(), &temp.path().join("d3dx.ini"))
            .is_some());
        validity.store(false, Ordering::Release);
        assert!(
            state
                .joinable_initial_recovery_binding(
                    "game",
                    temp.path(),
                    &temp.path().join("d3dx.ini")
                )
                .is_none(),
            "invalid cache forces explicit watcher replacement on the next activation"
        );
        let mut repaired = baseline;
        state.record_result("game", &mut repaired);
        assert!(
            !state.mark_authority_reconciled("game", temp.path(), 1, 0, &repaired, &[]),
            "an applied full database scan cannot acknowledge a watcher cache hole"
        );
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        assert!(matches!(
            state.authority_catch_up("game", temp.path(), 1),
            AuthorityCatchUp::Full { .. }
        ));
        validity.store(true, Ordering::Release);
        assert!(state.mark_authority_reconciled("game", temp.path(), 1, 0, &repaired, &[]));
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
    }

    #[tokio::test]
    async fn reset_during_optional_settlement_cannot_publish_old_owner() {
        let temp = tempfile::tempdir().expect("mods");
        let runtime = temp.path().join("d3dx.ini");
        let state = DiskReconcileState::new();
        let generation =
            state.mark_initial_recovery_pending_for_root("game", temp.path(), &runtime);
        assert!(state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(recovery_result(
                DiskReconcileStatus::Applied
            )))
        ));
        let mut published = 0;
        assert!(state
            .with_initial_recovery_owner("game", generation, temp.path(), &runtime, || {
                published += 1
            })
            .is_some());
        let optional_settlement = async {
            tokio::task::yield_now().await;
            state.reset_initial_recovery("game");
        };
        optional_settlement.await;
        assert!(state
            .with_initial_recovery_owner("game", generation, temp.path(), &runtime, || {
                published += 1
            })
            .is_none());
        assert_eq!(published, 1);
    }

    #[tokio::test]
    async fn unmarked_game_is_claimed_for_disk_recovery() {
        let state = DiskReconcileState::new();
        let claim = state.claim_initial_recovery("game").await;
        assert!(matches!(claim, InitialRecoveryClaim::Run { generation: 1 }));
    }

    #[tokio::test]
    async fn reset_ignores_completion_from_an_older_activation() {
        let state = DiskReconcileState::new();
        let old_generation = state.mark_initial_recovery_pending("game");
        state.reset_initial_recovery("game");
        state.finish_initial_recovery(
            "game",
            old_generation,
            InitialRecoveryOutcome::Failed("stale failure".to_string()),
        );

        let claim = state.claim_initial_recovery("game").await;
        assert!(matches!(claim, InitialRecoveryClaim::Run { generation: 3 }));
    }

    fn recovery_result(status: DiskReconcileStatus) -> DiskReconcileResult {
        DiskReconcileResult {
            game_id: "game".to_string(),
            reconcile_revision: 0,
            reason: DiskReconcileReason::StartupBoot,
            status,
            scan_scope: DiskReconcileScanScope::Full,
            folder_conflicts: vec![],
            rename_confirmations: vec![],
            error_message: None,
            changed_roots: vec![],
            objects_changed: false,
            folders_changed: false,
            collections_changed: false,
            runtime_file_changed: false,
            thumbnail_roots: vec![],
            cleared_selection_paths: vec![],
            path_updates: vec![],
            collection_reference_impact: Default::default(),
            change_summary: Default::default(),
            pending_runtime_effects: Default::default(),
            warnings: vec![],
        }
    }

    fn trust_result(state: &DiskReconcileState, result: &DiskReconcileResult) {
        crate::shared::sync::lock(&state.authority).insert(
            "game".to_string(),
            GameAuthorityState {
                reconcile_revision: result.reconcile_revision,
                trusted: true,
                ..GameAuthorityState::default()
            },
        );
    }

    #[test]
    fn verified_onboarding_result_opens_mutation_gate_without_another_scan() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        result.reason = DiskReconcileReason::OnboardingCompleted;
        state.record_result("game", &mut result);
        trust_result(&state, &result);

        assert!(state.complete_verified_onboarding_recovery("game", generation, &result));
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
        assert!(state.ensure_core_recovery_allows_preflight("game").is_ok());
    }

    #[test]
    fn verified_onboarding_result_supersedes_an_older_pending_recovery() {
        let state = DiskReconcileState::new();
        let stale_generation = state.mark_initial_recovery_pending("game");
        let onboarding_generation = state.mark_initial_recovery_pending("game");
        assert!(!state.initial_recovery_generation_is_pending("game", stale_generation));
        assert!(state.initial_recovery_generation_is_pending("game", onboarding_generation));
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        result.reason = DiskReconcileReason::OnboardingCompleted;
        state.record_result("game", &mut result);
        trust_result(&state, &result);

        assert!(state.complete_verified_onboarding_recovery(
            "game",
            onboarding_generation,
            &result
        ));
        assert!(!state.initial_recovery_generation_is_pending("game", onboarding_generation));
        assert!(!state.finish_initial_recovery(
            "game",
            stale_generation,
            InitialRecoveryOutcome::Failed("stale recovery".to_string()),
        ));
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
    }

    #[test]
    fn running_recovery_cannot_finish_after_onboarding_takes_ownership() {
        let state = DiskReconcileState::new();
        let stale_generation = state.mark_initial_recovery_pending("game");
        let onboarding_generation = state.mark_initial_recovery_pending("game");
        let mut stale_result = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut stale_result);
        assert!(!state.finish_initial_recovery(
            "game",
            stale_generation,
            InitialRecoveryOutcome::Completed(Box::new(stale_result)),
        ));
        assert!(state.initial_recovery_generation_is_pending("game", onboarding_generation));

        let mut onboarding_result = recovery_result(DiskReconcileStatus::Applied);
        onboarding_result.reason = DiskReconcileReason::OnboardingCompleted;
        state.record_result("game", &mut onboarding_result);
        trust_result(&state, &onboarding_result);
        assert!(state.complete_verified_onboarding_recovery(
            "game",
            onboarding_generation,
            &onboarding_result,
        ));
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
    }

    #[test]
    fn later_unavailable_watcher_result_keeps_core_repair_preflight_open() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut initial = recovery_result(DiskReconcileStatus::Applied);
        initial.reason = DiskReconcileReason::OnboardingCompleted;
        state.record_result("game", &mut initial);
        trust_result(&state, &initial);
        assert!(state.complete_verified_onboarding_recovery("game", generation, &initial));

        let mut unavailable = recovery_result(DiskReconcileStatus::SourceUnavailable);
        state.record_result("game", &mut unavailable);
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        state
            .ensure_core_recovery_allows_preflight("game")
            .expect("a later watcher failure must not erase successful core indexing");

        let mut repaired = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut repaired);
        trust_result(&state, &repaired);
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
    }

    #[test]
    fn later_untrusted_watcher_result_blocks_rename_but_allows_repair() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut initial = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut initial);
        trust_result(&state, &initial);
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(initial)),
        );

        let mut untrusted = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut untrusted);
        state.reject_untrusted_reconcile("game", untrusted.reconcile_revision);
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        assert!(state.ensure_core_recovery_allows_preflight("game").is_ok());

        trust_result(&state, &untrusted);
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
    }

    #[test]
    fn onboarding_cannot_open_mutation_gate_for_stale_or_dirty_authority() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        result.reason = DiskReconcileReason::OnboardingCompleted;
        state.record_result("game", &mut result);
        assert!(!state.complete_verified_onboarding_recovery("game", generation, &result));

        trust_result(&state, &result);
        crate::shared::sync::lock(&state.authority)
            .get_mut("game")
            .expect("trusted game")
            .dirty_roots
            .insert(std::path::PathBuf::from("changed"));
        assert!(!state.complete_verified_onboarding_recovery("game", generation, &result));

        trust_result(&state, &result);
        let mut newer = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut newer);
        assert!(!state.complete_verified_onboarding_recovery("game", generation, &result));
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
    }

    #[test]
    fn only_applied_terminal_results_make_core_ready() {
        for status in [
            DiskReconcileStatus::Applied,
            DiskReconcileStatus::AppliedWithFolderConflicts,
            DiskReconcileStatus::SourceUnavailable,
            DiskReconcileStatus::NeedsRenameConfirmation,
        ] {
            let state = DiskReconcileState::new();
            let generation = state.mark_initial_recovery_pending("game");
            let mut result = recovery_result(status.clone());
            state.record_result("game", &mut result);
            if status.applied() {
                trust_result(&state, &result);
            }
            state.finish_initial_recovery(
                "game",
                generation,
                InitialRecoveryOutcome::Completed(Box::new(result)),
            );
            assert_eq!(
                state.initial_recovery_readiness("game")
                    == InitialRecoveryReadiness::Ready { generation },
                status.applied()
            );
            assert_eq!(
                state.ensure_core_ready_for_mutation("game").is_ok(),
                status.applied()
            );
        }
    }

    #[test]
    fn applied_projection_waits_for_authority_proof_before_allowing_mutations() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut result);
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(result.clone())),
        );
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        trust_result(&state, &result);
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());

        let mut next = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut next);
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        trust_result(&state, &next);
        assert!(state.ensure_core_ready_for_mutation("game").is_ok());
        crate::shared::sync::lock(&state.authority)
            .get_mut("game")
            .expect("trusted game")
            .dirty_roots
            .insert(std::path::PathBuf::from("external-change"));
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        trust_result(&state, &next);
        crate::shared::sync::lock(&state.authority)
            .get_mut("game")
            .expect("trusted game")
            .dropped_events = true;
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
    }

    #[test]
    fn unknown_pending_and_failed_core_recovery_reject_mutations() {
        let state = DiskReconcileState::new();
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        let generation = state.mark_initial_recovery_pending("game");
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Failed("disk unavailable".to_string()),
        );
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
    }

    #[test]
    fn indexed_toggle_scope_ignores_unrelated_dirty_roots_but_rejects_gaps_and_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Mods");
        std::fs::create_dir_all(root.join("Alice/Skin")).unwrap();
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        state.begin_authority_session("game", &root, 1);
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        result.scan_scope = DiskReconcileScanScope::Full;
        state.record_result("game", &mut result);
        assert!(state.mark_authority_reconciled("game", &root, 1, 0, &result, &[]));
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(result)),
        );
        let paths = vec![root.join("Alice/Skin").to_string_lossy().into_owned()];
        assert!(state.toggle_scope_is_ready("game", &root, &paths));
        state.observe_authority_event("game", 1, &root, &[root.join("Bob/Other")], false);
        assert!(state.toggle_scope_is_ready("game", &root, &paths));
        assert!(state.trusted_toggle_session_is_ready("game", &root, &paths, 1));
        assert!(!state.trusted_toggle_session_is_ready("game", &root, &paths, 2));
        assert!(state
            .trusted_internal_mutation_evidence("game", &root, 1)
            .is_none());
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Ready { generation }
        );
        state.observe_authority_event("game", 1, &root, &[root.join("Alice/Other")], false);
        assert!(!state.toggle_scope_is_ready("game", &root, &paths));
        assert!(!state.trusted_toggle_session_is_ready("game", &root, &paths, 1));
        state.invalidate_authority("game", &root);
        assert!(!state.toggle_scope_is_ready("game", &root, &paths));
        assert!(!state.trusted_toggle_session_is_ready("game", &root, &paths, 1));
        std::fs::rename(&root, temp.path().join("OriginalMods")).unwrap();
        std::fs::create_dir(&root).unwrap();
        assert!(state.ensure_indexed_root("game", &root).is_err());
        assert!(!state.trusted_toggle_session_is_ready("game", &root, &paths, 1));
    }

    #[tokio::test]
    async fn mutation_lease_rechecks_readiness_after_waiting_for_game_lock() {
        let state = Arc::new(DiskReconcileState::new());
        let generation = state.mark_initial_recovery_pending("game");
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut result);
        trust_result(&state, &result);
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(result)),
        );
        let game_guard = state.game_lock("game").lock_owned().await;
        let operation_lock = Arc::new(crate::platform::fs::operation_lock::OperationLock::new());
        let waiting_state = Arc::clone(&state);
        let waiting_lock = Arc::clone(&operation_lock);
        let mut waiter = tokio::spawn(async move {
            waiting_state
                .acquire_ready_mutation_lease("game", &waiting_lock)
                .await
        });
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut waiter)
            .await
            .is_err());
        state.mark_initial_recovery_pending("game");
        drop(game_guard);
        let result = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("waiting command should finish")
            .expect("waiting task should complete");
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn mutation_lease_rechecks_readiness_after_waiting_for_operation_lock() {
        let state = Arc::new(DiskReconcileState::new());
        let generation = state.mark_initial_recovery_pending("game");
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut result);
        trust_result(&state, &result);
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(result)),
        );
        let operation_lock = Arc::new(crate::platform::fs::operation_lock::OperationLock::new());
        let operation_guard = operation_lock.acquire().await.expect("operation lock");
        let waiting_state = Arc::clone(&state);
        let waiting_lock = Arc::clone(&operation_lock);
        let mut waiter = tokio::spawn(async move {
            waiting_state
                .acquire_ready_mutation_lease("game", &waiting_lock)
                .await
        });
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut waiter)
            .await
            .is_err());
        state.mark_initial_recovery_pending("game");
        drop(operation_guard);
        let result = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("waiting command should finish")
            .expect("waiting task should complete");
        assert!(result.is_err());
    }

    #[test]
    fn later_unavailable_reconcile_preserves_core_but_blocks_unverified_mutation() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut applied = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut applied);
        trust_result(&state, &applied);
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(applied)),
        );
        let mut unavailable = recovery_result(DiskReconcileStatus::SourceUnavailable);
        state.record_result("game", &mut unavailable);
        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Ready { generation }
        );
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
    }

    #[test]
    fn completed_core_and_latest_projection_have_independent_eligibility() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut applied = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut applied);
        let mut unavailable = recovery_result(DiskReconcileStatus::SourceUnavailable);
        state.record_result("game", &mut unavailable);

        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(applied)),
        );
        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Ready { generation }
        );
        assert!(state.ensure_core_ready_for_mutation("game").is_err());
    }

    #[test]
    fn failed_watcher_validation_revokes_only_its_own_result() {
        let state = DiskReconcileState::new();
        let generation = state.mark_initial_recovery_pending("game");
        let mut applied = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut applied);
        trust_result(&state, &applied);
        state.finish_initial_recovery(
            "game",
            generation,
            InitialRecoveryOutcome::Completed(Box::new(applied.clone())),
        );
        state.reject_untrusted_reconcile("game", applied.reconcile_revision);
        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Failed { generation }
        );

        let mut newer = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut newer);
        trust_result(&state, &newer);
        state.reject_untrusted_reconcile("game", applied.reconcile_revision);
        assert_eq!(
            state.initial_recovery_readiness("game"),
            InitialRecoveryReadiness::Ready { generation }
        );
    }

    #[test]
    fn overlapping_watcher_handoff_keeps_clean_and_dirty_evidence() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("Mods");
        std::fs::create_dir(&root).expect("mods root");
        let state = DiskReconcileState::new();
        let old_session = 1;
        let new_session = 2;
        state.begin_authority_session("game", &root, old_session);
        let mut result = recovery_result(DiskReconcileStatus::Applied);
        state.record_result("game", &mut result);
        assert!(state.mark_authority_reconciled("game", &root, old_session, 0, &result, &[],));

        assert!(state.handoff_authority_session("game", &root, old_session, new_session));
        assert!(matches!(
            state.authority_catch_up("game", &root, new_session),
            AuthorityCatchUp::Clean { reconcile_revision, .. }
                if reconcile_revision == result.reconcile_revision
        ));
        state.end_authority_session("game", old_session, &root);
        assert!(matches!(
            state.authority_catch_up("game", &root, new_session),
            AuthorityCatchUp::Clean { .. }
        ));
        let latest_session = new_session + 1;
        assert!(state.handoff_authority_session("game", &root, new_session, latest_session));
        state.end_authority_session("game", new_session, &root);
        assert!(matches!(
            state.authority_catch_up("game", &root, latest_session),
            AuthorityCatchUp::Clean { .. }
        ));
        let changed = root.join("Changed");
        state.observe_authority_event("game", latest_session, &root, &[changed], false);
        assert!(matches!(
            state.authority_catch_up("game", &root, latest_session),
            AuthorityCatchUp::Scoped { .. }
        ));
        state.observe_authority_event("game", old_session, &root, &[root.join("Late")], false);
        assert!(matches!(
            state.authority_catch_up("game", &root, latest_session),
            AuthorityCatchUp::Full { .. }
        ));
        assert!(!state.handoff_authority_session("game", &root, old_session, latest_session + 1));
        assert!(matches!(
            state.authority_catch_up("game", &root, latest_session),
            AuthorityCatchUp::Full { .. }
        ));
    }

    #[tokio::test]
    async fn activation_lease_serializes_recovery_and_rollback_ownership() {
        let state = Arc::new(DiskReconcileState::new());
        let first = state.activation_guard().await;
        let waiting_state = Arc::clone(&state);
        let mut second = tokio::spawn(async move {
            let _guard = waiting_state.activation_guard().await;
        });
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut second)
            .await
            .is_err());

        drop(first);
        tokio::time::timeout(Duration::from_secs(1), second)
            .await
            .expect("second activation should proceed after the first terminal result")
            .expect("activation waiter should complete");
    }

    #[test]
    fn newest_activation_intent_supersedes_an_earlier_selection() {
        let state = DiskReconcileState::new();
        let first = state.reserve_activation_intent();
        assert!(state.activation_intent_is_current(first));
        let second = state.reserve_activation_intent();
        assert!(!state.activation_intent_is_current(first));
        assert!(state.activation_intent_is_current(second));
    }

    #[tokio::test]
    async fn concurrent_activations_only_leave_the_latest_generation_authorized() {
        let _test_guard = super::super::activation_epoch_test_guard_async().await;
        let state = Arc::new(DiskReconcileState::new());
        let (first_started_tx, first_started) = tokio::sync::oneshot::channel();
        let (release_first_tx, release_first) = tokio::sync::oneshot::channel();
        let first_state = Arc::clone(&state);
        let first = tokio::spawn(async move {
            let guard = first_state.activation_guard().await;
            let generation = first_state.begin_activation(Some("game-a".to_string()));
            let authority = first_state
                .activation_authority_for("game-a")
                .expect("first activation should receive authority initially");
            first_started_tx
                .send(generation)
                .expect("first generation receiver should remain available");
            release_first
                .await
                .expect("first activation should be released");
            drop(guard);
            authority
        });
        let first_generation = first_started.await.expect("first activation should start");

        let (second_started_tx, second_started) = tokio::sync::oneshot::channel();
        let (release_second_tx, release_second) = tokio::sync::oneshot::channel();
        let second_state = Arc::clone(&state);
        let second = tokio::spawn(async move {
            let guard = second_state.activation_guard().await;
            let generation = second_state.begin_activation(Some("game-b".to_string()));
            let authority = second_state
                .activation_authority_for("game-b")
                .expect("second activation should receive authority initially");
            second_started_tx
                .send(generation)
                .expect("second generation receiver should remain available");
            release_second
                .await
                .expect("second activation should be released");
            drop(guard);
            authority
        });

        release_first_tx
            .send(())
            .expect("first activation should still be waiting");
        let second_generation = second_started
            .await
            .expect("second activation should start");

        let third_state = Arc::clone(&state);
        let third = tokio::spawn(async move {
            let _guard = third_state.activation_guard().await;
            let generation = third_state.begin_activation(Some("game-c".to_string()));
            let authority = third_state
                .activation_authority_for("game-c")
                .expect("third activation should receive authority initially");
            (generation, authority)
        });

        release_second_tx
            .send(())
            .expect("second activation should still be waiting");
        let (third_generation, third_authority) =
            third.await.expect("third activation task should complete");
        let first_authority = first.await.expect("first activation task should complete");
        let second_authority = second
            .await
            .expect("second activation task should complete");

        assert!(first_generation < second_generation);
        assert!(second_generation < third_generation);
        assert!(!state.activation_is_current(Some("game-a"), first_generation));
        assert!(!state.activation_is_current(Some("game-b"), second_generation));
        assert!(state.activation_is_current(Some("game-c"), third_generation));
        assert!(first_authority.with_current(|| ()).is_none());
        assert!(second_authority.with_current(|| ()).is_none());
        assert_eq!(
            third_authority.with_current(|| third_generation),
            Some(third_generation)
        );
    }

    #[test]
    fn activation_generation_rejects_stale_game_results() {
        let _test_guard = super::super::activation_epoch_test_guard();
        let state = DiskReconcileState::new();
        let first = state.begin_activation(Some("game-a".to_string()));
        let first_authority = state
            .activation_authority_for("game-a")
            .expect("current game should receive publication authority");
        let second = state.begin_activation(Some("game-b".to_string()));

        assert!(!state.activation_is_current(Some("game-a"), first));
        assert!(state.activation_is_current(Some("game-b"), second));
        assert!(first_authority.with_current(|| ()).is_none());
    }

    #[test]
    fn restoring_activation_after_a_failed_persist_revokes_the_failed_target() {
        let _test_guard = super::super::activation_epoch_test_guard();
        let state = DiskReconcileState::new();
        state.begin_activation(Some("game-a".to_string()));
        let failed_generation = state.begin_activation(Some("game-b".to_string()));
        state.begin_activation(Some("game-a".to_string()));

        assert!(state
            .activation_authority_for_generation("game-b", failed_generation)
            .is_none());
        assert!(state.activation_authority_for("game-a").is_some());
    }
}

#[cfg(test)]
mod runtime_effect_retry_tests {
    use super::super::{DiskReconcileState, RuntimeSyncReply};
    use crate::modules::reconciliation::application::disk_reconcile::types::PendingRuntimeEffects;
    use tokio::sync::oneshot::{self, error::TryRecvError};

    #[test]
    fn overwritten_pending_reply_receives_superseded() {
        let state = DiskReconcileState::new();
        let (first_reply, mut first_waiter) = oneshot::channel();
        let first = state.enqueue_runtime_sync_with_reply(
            "game",
            "first",
            Some(1),
            None,
            Some(first_reply),
        );
        let (second_reply, mut second_waiter) = oneshot::channel();
        let second = state.enqueue_runtime_sync_with_reply(
            "game",
            "second",
            Some(2),
            None,
            Some(second_reply),
        );

        assert!(matches!(
            first_waiter.try_recv(),
            Ok(RuntimeSyncReply::Superseded)
        ));
        assert!(matches!(second_waiter.try_recv(), Err(TryRecvError::Empty)));
        assert!(first.start_worker);
        assert!(!second.start_worker);
        let mut job = state
            .claim_latest_runtime_sync("game")
            .expect("winning queued request");
        assert_eq!(job.generation, second.generation);
        assert_eq!(job.publication_revision, Some(2));
        job.reply
            .take()
            .expect("winning request retains its reply")
            .send(RuntimeSyncReply::Completed(Err(
                crate::shared::errors::AppError::Io("fixture failure".to_string()),
            )))
            .expect("winning waiter remains available");
        assert!(matches!(
            second_waiter.try_recv(),
            Ok(RuntimeSyncReply::Completed(Err(crate::shared::errors::AppError::Io(error)))) if error == "fixture failure"
        ));
        assert!(state.finish_runtime_sync("game", job.generation));
    }

    #[test]
    fn claimed_reply_remains_owned_by_job_when_successor_is_enqueued() {
        let state = DiskReconcileState::new();
        let (first_reply, mut first_waiter) = oneshot::channel();
        let first = state.enqueue_runtime_sync_with_reply(
            "game",
            "first",
            Some(1),
            None,
            Some(first_reply),
        );
        let mut first_job = state
            .claim_latest_runtime_sync("game")
            .expect("first claimed job");
        let (second_reply, mut second_waiter) = oneshot::channel();
        let second = state.enqueue_runtime_sync_with_reply(
            "game",
            "second",
            Some(2),
            None,
            Some(second_reply),
        );

        assert!(matches!(first_waiter.try_recv(), Err(TryRecvError::Empty)));
        assert!(matches!(second_waiter.try_recv(), Err(TryRecvError::Empty)));
        assert!(!state.finish_runtime_sync("game", first.generation));
        assert!(!second.start_worker);
        first_job
            .reply
            .take()
            .expect("claimed reply stays with its job")
            .send(RuntimeSyncReply::Superseded)
            .expect("claimed job controls its waiter settlement");
        assert!(matches!(
            first_waiter.try_recv(),
            Ok(RuntimeSyncReply::Superseded)
        ));
        assert!(matches!(second_waiter.try_recv(), Err(TryRecvError::Empty)));
        let mut second_job = state
            .claim_latest_runtime_sync("game")
            .expect("successor queued job");
        assert_eq!(second_job.generation, second.generation);
        second_job
            .reply
            .take()
            .expect("successor retains a distinct sender")
            .send(RuntimeSyncReply::Completed(Err(
                crate::shared::errors::AppError::Io("successor failure".to_string()),
            )))
            .expect("successor waiter remains available");
        assert!(matches!(
            second_waiter.try_recv(),
            Ok(RuntimeSyncReply::Completed(Err(crate::shared::errors::AppError::Io(error)))) if error == "successor failure"
        ));
        assert!(state.finish_runtime_sync("game", second_job.generation));
    }

    #[test]
    fn cancelled_reply_receiver_does_not_cancel_queued_runtime_sync() {
        let state = DiskReconcileState::new();
        let (reply, waiter) = oneshot::channel();
        let queued = state.enqueue_runtime_sync_with_reply(
            "game",
            "cancelled waiter",
            Some(1),
            None,
            Some(reply),
        );
        drop(waiter);

        assert!(state.runtime_sync_is_current("game", queued.generation));
        assert!(!state.finish_runtime_sync("game", queued.generation));
        let mut job = state
            .claim_latest_runtime_sync("game")
            .expect("receiver cancellation keeps the job queued");
        assert_eq!(job.generation, queued.generation);
        assert_eq!(job.cause, "cancelled waiter");
        assert!(job
            .reply
            .take()
            .expect("queued sender remains owned")
            .send(RuntimeSyncReply::Superseded)
            .is_err());
        assert!(state.finish_runtime_sync("game", job.generation));
        assert!(
            state
                .enqueue_runtime_sync("game", "next", Some(2), None)
                .start_worker
        );
    }

    #[test]
    fn superseded_waiter_preserves_merged_effects_until_winning_finish() {
        let state = DiskReconcileState::new();
        let first_effects = state.stage_runtime_effects_for_settlement(
            "game",
            PendingRuntimeEffects {
                collections_dirty: true,
                overlay_refresh: false,
            },
        );
        let (first_reply, mut first_waiter) = oneshot::channel();
        let first = state.enqueue_runtime_sync_with_reply(
            "game",
            "collections",
            Some(1),
            None,
            Some(first_reply),
        );
        let merged_effects = state.stage_runtime_effects_for_settlement(
            "game",
            PendingRuntimeEffects {
                collections_dirty: false,
                overlay_refresh: true,
            },
        );
        let winner = state.enqueue_runtime_sync("game", "overlay", Some(2), None);
        let expected_pending = PendingRuntimeEffects {
            collections_dirty: true,
            overlay_refresh: true,
        };

        assert!(matches!(
            first_waiter.try_recv(),
            Ok(RuntimeSyncReply::Superseded)
        ));
        assert_eq!(merged_effects.pending, expected_pending);
        assert_eq!(
            state.acknowledge_runtime_effects("game", first_effects),
            expected_pending
        );
        assert!(!state.finish_runtime_sync("game", first.generation));
        assert!(!state.finish_runtime_sync("game", winner.generation));
        let winning_job = state
            .claim_latest_runtime_sync("game")
            .expect("merged successor remains queued");
        assert_eq!(winning_job.generation, winner.generation);
        assert!(winning_job.reply.is_none());
        assert!(state.finish_runtime_sync("game", winning_job.generation));
        assert_eq!(
            state.acknowledge_runtime_effects("game", merged_effects),
            PendingRuntimeEffects::default()
        );
        assert!(
            state
                .enqueue_runtime_sync("game", "next", Some(3), None)
                .start_worker
        );
    }

    #[test]
    fn runtime_effect_intent_persists_and_merges_until_acknowledged() {
        let state = DiskReconcileState::new();

        let first = state.stage_runtime_effects(
            "game",
            PendingRuntimeEffects {
                collections_dirty: true,
                overlay_refresh: false,
            },
        );
        assert!(first.collections_dirty);
        assert!(!first.overlay_refresh);

        let retry = state.stage_runtime_effects_for_settlement(
            "game",
            PendingRuntimeEffects {
                collections_dirty: false,
                overlay_refresh: true,
            },
        );
        assert!(retry.pending.collections_dirty);
        assert!(retry.pending.overlay_refresh);

        state.acknowledge_runtime_effects("game", retry);
        assert_eq!(
            state.stage_runtime_effects("game", PendingRuntimeEffects::default()),
            PendingRuntimeEffects::default()
        );
    }

    #[test]
    fn runtime_sync_queue_is_single_flight_and_latest_wins() {
        let state = DiskReconcileState::new();
        let first = state.enqueue_runtime_sync("game", "first", Some(1), None);
        let second = state.enqueue_runtime_sync("game", "second", Some(2), None);

        assert!(first.start_worker);
        assert!(!second.start_worker);
        assert!(second.generation > first.generation);
        let claimed = state
            .claim_latest_runtime_sync("game")
            .expect("latest request should be queued");
        assert_eq!(claimed.generation, second.generation);
        assert_eq!(claimed.cause, "second");
        assert_eq!(claimed.publication_revision, Some(2));
        assert!(state.finish_runtime_sync("game", claimed.generation));
    }

    #[test]
    fn older_runtime_sync_cannot_finish_a_newer_generation() {
        let state = DiskReconcileState::new();
        let first = state.enqueue_runtime_sync("game", "first", Some(1), None);
        let first_job = state
            .claim_latest_runtime_sync("game")
            .expect("first request should be claimed");
        let second = state.enqueue_runtime_sync("game", "second", Some(2), None);

        assert!(!state.runtime_sync_is_current("game", first_job.generation));
        assert!(state.runtime_sync_is_current("game", second.generation));
        assert!(!state.finish_runtime_sync("game", first_job.generation));
        let second_job = state
            .claim_latest_runtime_sync("game")
            .expect("newer request should remain queued");
        assert_eq!(second_job.generation, second.generation);
        assert!(state.finish_runtime_sync("game", second_job.generation));
        assert!(first.generation < second.generation);
    }
}
