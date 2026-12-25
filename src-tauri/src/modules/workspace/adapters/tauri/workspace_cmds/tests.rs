use super::*;

#[tokio::test]
async fn object_switch_rejects_listing_identity_replaced_during_game_lock_wait() {
    use crate::modules::games::api::domain::models::GameType;
    use crate::modules::workspace::domain::workspace::{
        WorkspaceSwitchOriginSurface, WorkspaceSwitchResolution, WorkspaceSwitchTarget,
        WorkspaceSwitchTargetKind,
    };
    use crate::test_utils::{
        insert_test_game, insert_test_object, TestGameFixture, TestObjectFixture,
    };
    let pool = crate::test_utils::init_test_db().await.pool;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let original = root.join("Alice");
    std::fs::create_dir_all(&original).unwrap();
    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "game",
            name: "Game",
            game_type: GameType::Gimi,
            path: temp.path().to_str().unwrap(),
            mods_path: root.to_str(),
        },
    )
    .await
    .unwrap();
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "alice",
            game_id: "game",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    let config = ConfigService::new_for_test_async(pool.clone()).await;
    let expected = crate::platform::fs::file_utils::filesystem_identity(&original).unwrap();
    let request = WorkspaceSwitchRequest::Single(WorkspaceSwitchInput {
        game_id: "game".into(),
        target: WorkspaceSwitchTarget {
            kind: WorkspaceSwitchTargetKind::ObjectId,
            value: "alice".into(),
            expected_identity: Some(expected),
        },
        desired_enabled: false,
        resolution: WorkspaceSwitchResolution::Normal,
        enable_disabled_ancestors: false,
        parent_enable_confirmation: None,
        origin_surface: WorkspaceSwitchOriginSurface::ObjectList,
    });
    let coordinator = MutationCoordinator::unconfigured();
    let ownership = request
        .capture_object_ownership(&config, &pool)
        .await
        .unwrap()
        .unwrap();
    let admission = coordinator.admit_intents("game", Some(1), request.intent_targets());
    let state =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        );
    let blocker = state.game_lock("game").lock_owned().await;
    let held_original = root.join("Original Alice");
    std::fs::rename(&original, &held_original).unwrap();
    std::fs::create_dir(&original).unwrap();
    std::fs::write(original.join("foreign-marker.txt"), b"replacement").unwrap();
    drop(blocker);
    let _game_guard = state.game_lock("game").lock_owned().await;
    assert!(
        ownership.validate_request(&request, &config).is_err(),
        "pre-wait ownership must reject before re-preparing the replacement"
    );
    let prepared = request.prepare(&config, &pool).await.unwrap();
    assert!(
        request
            .validate_admitted_target(&admission, &prepared)
            .is_err(),
        "queued object request must not bind a replacement folder"
    );
    assert!(original.join("foreign-marker.txt").is_file());
    assert!(held_original.is_dir());
    assert!(!root.join("DISABLED Alice").exists());
    assert!(
        request
            .capture_object_ownership(&config, &pool)
            .await
            .is_err(),
        "a supplied old listing proof must reject before a fresh logical admission can bind"
    );
}

#[tokio::test]
async fn queued_object_batch_keeps_pre_wait_ownership_without_ui_proof() {
    use crate::modules::games::api::domain::models::GameType;
    use crate::test_utils::{
        insert_test_game, insert_test_object, TestGameFixture, TestObjectFixture,
    };
    let pool = crate::test_utils::init_test_db().await.pool;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    for name in ["Alice", "Bob"] {
        std::fs::create_dir_all(root.join(name)).unwrap();
    }
    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "game",
            name: "Game",
            game_type: GameType::Gimi,
            path: temp.path().to_str().unwrap(),
            mods_path: root.to_str(),
        },
    )
    .await
    .unwrap();
    for (id, name) in [("alice", "Alice"), ("bob", "Bob")] {
        insert_test_object(
            &pool,
            &TestObjectFixture {
                id,
                game_id: "game",
                name,
                folder_path: name,
                object_type: "Character",
            },
        )
        .await
        .unwrap();
    }
    let config = std::sync::Arc::new(ConfigService::new_for_test_async(pool.clone()).await);
    let mut request = WorkspaceSwitchRequest::ObjectBatch {
        game_id: "game".into(),
        object_ids: vec!["alice".into(), "bob".into()],
        desired_enabled: false,
    };
    let ownership = request
        .capture_object_ownership(&config, &pool)
        .await
        .unwrap()
        .unwrap();
    let coordinator = MutationCoordinator::unconfigured();
    let admission = coordinator.admit_intents("game", Some(1), request.intent_targets());
    let state = std::sync::Arc::new(
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        ),
    );
    let blocker = state.game_lock("game").lock_owned().await;
    let waiting_state = std::sync::Arc::clone(&state);
    let waiting_config = std::sync::Arc::clone(&config);
    let waiting_pool = pool.clone();
    let waiting_request = request.clone();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let waiter = tokio::spawn(async move {
        started_tx.send(()).unwrap();
        let _guard = waiting_state.game_lock("game").lock_owned().await;
        let validation = ownership.validate_request(&waiting_request, &waiting_config);
        if validation.is_ok() {
            waiting_request
                .prepare(&waiting_config, &waiting_pool)
                .await
                .unwrap();
        }
        (ownership, validation)
    });
    started_rx.await.unwrap();
    std::fs::rename(root.join("Alice"), root.join("Original Alice")).unwrap();
    std::fs::create_dir(root.join("Alice")).unwrap();
    std::fs::write(root.join("Alice/foreign-marker.txt"), b"replacement").unwrap();
    drop(blocker);
    let (ownership, validation) = waiter.await.unwrap();
    assert!(
        validation.is_err(),
        "bare DB object cards must preserve ownership captured before the queue wait"
    );
    coordinator.admit_intents("game", Some(2), [IntentTarget::ObjectId("alice".into())]);
    assert!(request.retain_current_objects(&admission));
    ownership.validate_request(&request, &config).unwrap();
    let prepared = request.prepare(&config, &pool).await.unwrap();
    ownership.validate_prepared(&prepared).unwrap();
    let crate::modules::workspace::application::workspace::switch::PreparedWorkspaceSwitch::Objects(
        objects,
    ) = prepared
    else {
        panic!("object batch");
    };
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].object_id(), "bob");
    objects[0]
        .execute_with_retry(&WatcherState::new())
        .await
        .unwrap();
    assert!(root.join("DISABLED Bob").is_dir());
    ownership.validate_request(&request, &config).unwrap();
    if let WorkspaceSwitchRequest::ObjectBatch {
        desired_enabled, ..
    } = &mut request
    {
        *desired_enabled = true;
    }
    let enabled_plan = request.prepare(&config, &pool).await.unwrap();
    ownership.validate_prepared(&enabled_plan).unwrap();
    let crate::modules::workspace::application::workspace::switch::PreparedWorkspaceSwitch::Objects(
        enabled_objects,
    ) = enabled_plan
    else {
        panic!("object batch");
    };
    enabled_objects[0]
        .execute_with_retry(&WatcherState::new())
        .await
        .unwrap();
    assert!(
        root.join("Bob").is_dir(),
        "same-identity prefix renames remain valid for the latest intent"
    );
    assert!(root.join("Alice/foreign-marker.txt").is_file());
    assert!(root.join("Original Alice").is_dir());
    assert!(!root.join("DISABLED Alice").exists());
}

#[test]
fn superseded_object_batch_preserves_unrelated_participants() {
    let coordinator = MutationCoordinator::unconfigured();
    let admission = coordinator.admit_intents(
        "game",
        Some(1),
        [
            IntentTarget::ObjectId("A".into()),
            IntentTarget::ObjectId("B".into()),
        ],
    );
    coordinator.admit_intents("game", Some(2), [IntentTarget::ObjectId("A".into())]);
    let mut request = WorkspaceSwitchRequest::ObjectBatch {
        game_id: "game".into(),
        object_ids: vec!["A".into(), "B".into()],
        desired_enabled: true,
    };
    assert!(request.retain_current_objects(&admission));
    let WorkspaceSwitchRequest::ObjectBatch { object_ids, .. } = request else {
        panic!("batch expected")
    };
    assert_eq!(object_ids, ["B"]);
}

#[test]
fn storage_outcome_verifies_the_final_identity_after_chained_renames() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("DISABLED Blue");
    let middle = temp.path().join("Blue");
    let final_path = temp.path().join("DISABLED Blue Again");
    std::fs::create_dir(&first).unwrap();
    let identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            &first,
        )
        .unwrap();
    let scope = crate::modules::workspace::application::workspace::switch::WorkspaceMutationScope {
        renames: vec![
            crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
                sequence: 0,
                old_path: first.clone(),
                new_path: middle.clone(),
                identity_path: first.clone(),
                expected_identity: Some(identity.clone()),
            },
            crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
                sequence: 1,
                old_path: middle.clone(),
                new_path: final_path.clone(),
                identity_path: first.clone(),
                expected_identity: Some(identity),
            },
        ],
        changed_paths: Vec::new(),
        owning_roots: Vec::new(),
        touched_object_ids: Vec::new(),
    };
    std::fs::rename(&first, &middle).unwrap();
    std::fs::rename(&middle, &final_path).unwrap();
    verify_switch_storage_outcome(&scope).unwrap();
    std::fs::rename(&final_path, &middle).unwrap();
    assert!(verify_switch_storage_outcome(&scope).is_err());
}

use crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryReadiness;

#[test]
fn pending_recovery_maps_to_syncing_workspace_runtime() {
    assert_eq!(
        workspace_recovery_status(InitialRecoveryReadiness::Syncing { generation: 7 }, true),
        crate::modules::workspace::domain::workspace::WorkspaceRecoveryStatus::Syncing
    );
}

#[test]
fn completed_index_does_not_lock_workspace_during_repairable_watcher_drift() {
    use crate::modules::workspace::domain::workspace::WorkspaceRecoveryStatus;

    assert_eq!(
        workspace_recovery_status(InitialRecoveryReadiness::Failed { generation: 7 }, true),
        WorkspaceRecoveryStatus::Ready
    );
    assert_eq!(
        workspace_recovery_status(InitialRecoveryReadiness::Failed { generation: 7 }, false),
        WorkspaceRecoveryStatus::Failed
    );
}

#[test]
fn trusted_scope_accepts_identity_preserving_toggle_batches() {
    let temp = tempfile::tempdir().expect("tempdir");
    let old_path = temp.path().join("DISABLED Blue");
    let new_path = temp.path().join("Blue");
    let second_old_path = temp.path().join("DISABLED Red");
    let second_new_path = temp.path().join("Red");
    std::fs::create_dir(&old_path).expect("source folder");
    std::fs::create_dir(&second_old_path).expect("second source folder");
    let scope = crate::modules::workspace::application::workspace::switch::WorkspaceMutationScope {
            renames: vec![
                crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
                    sequence: 0,
                    old_path: old_path.clone(),
                    new_path: new_path.clone(),
                    identity_path: old_path.clone(),
                    expected_identity: crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(&old_path),
                },
                crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
                    sequence: 1,
                    old_path: second_old_path.clone(),
                    new_path: second_new_path.clone(),
                    identity_path: second_old_path.clone(),
                    expected_identity: crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(&second_old_path),
                },
            ],
            changed_paths: vec![
                old_path.to_string_lossy().into_owned(),
                new_path.to_string_lossy().into_owned(),
                second_old_path.to_string_lossy().into_owned(),
                second_new_path.to_string_lossy().into_owned(),
            ],
            owning_roots: vec![
                "DISABLED Blue".to_string(),
                "Blue".to_string(),
                "DISABLED Red".to_string(),
                "Red".to_string(),
            ],
            touched_object_ids: Vec::new(),
        };
    assert!(trusted_toggle_scope(&scope, temp.path()));
}

#[test]
fn first_leaf_toggle_uses_storage_fast_path_without_watcher_authority() {
    let temp = tempfile::tempdir().expect("tempdir");
    let old_path = temp.path().join("DISABLED Blue");
    let new_path = temp.path().join("Blue");
    std::fs::create_dir(&old_path).expect("source folder");
    let old_path = std::fs::canonicalize(&old_path).expect("guard-derived source spelling");
    let new_path = old_path
        .parent()
        .unwrap()
        .join(new_path.file_name().unwrap());
    let scope = crate::modules::workspace::application::workspace::switch::WorkspaceMutationScope {
            renames: vec![crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
                sequence: 0,
                old_path: old_path.clone(),
                new_path: new_path.clone(),
                identity_path: old_path.clone(),
                expected_identity: crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(&old_path),
            }],
            changed_paths: vec![
                old_path.to_string_lossy().into_owned(),
                new_path.to_string_lossy().into_owned(),
            ],
            owning_roots: vec!["DISABLED Blue".into(), "Blue".into()],
            touched_object_ids: Vec::new(),
        };
    assert!(direct_prefix_storage_fast_path(true, &scope, temp.path()));
    assert!(!direct_prefix_storage_fast_path(false, &scope, temp.path()));
}
