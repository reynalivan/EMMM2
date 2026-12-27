use super::*;

#[test]
fn trusted_bulk_scope_accepts_guard_canonical_paths_without_weakening_containment() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("Blue");
    std::fs::create_dir(&source).unwrap();
    let old_path = std::fs::canonicalize(&source).unwrap();
    let expected_identity =
        crate::platform::fs::file_utils::filesystem_identity(&old_path).unwrap();
    let mut step = bulk::PreparedToggleStep {
        sequence: 0,
        new_path: old_path.parent().unwrap().join("DISABLED Blue"),
        old_path,
        expected_identity,
    };
    assert!(trusted_bulk_toggle_scope(
        std::slice::from_ref(&step),
        temp.path()
    ));
    assert!(!trusted_bulk_toggle_scope(
        std::slice::from_ref(&step),
        &temp.path().join("Other")
    ));
    step.new_path = step.old_path.parent().unwrap().join("Green");
    assert!(!trusted_bulk_toggle_scope(
        std::slice::from_ref(&step),
        temp.path()
    ));
    step.new_path = step.old_path.parent().unwrap().join("Other/DISABLED Blue");
    assert!(!trusted_bulk_toggle_scope(&[step], temp.path()));
    assert!(!trusted_bulk_toggle_scope(&[], temp.path()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn bulk_toggle_source_binding_rejects_same_relative_path_in_other_root() {
    use crate::modules::settings::api::config::GameConfig;

    let pool = crate::test_utils::init_test_db().await.pool;
    let temp = tempfile::tempdir().unwrap();
    let first_root = temp.path().join("First");
    let second_root = temp.path().join("Second");
    std::fs::create_dir_all(first_root.join("DISABLED Blue")).unwrap();
    std::fs::create_dir_all(second_root.join("DISABLED Blue")).unwrap();
    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    let first_game = GameConfig {
        id: "game-1".into(),
        name: "Test Game".into(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        instance_path: first_root.clone(),
        mod_path: first_root.clone(),
        ready_to_move_path: None,
        launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
        game_exe: Some(first_root.join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    };
    let mut second_game = first_game.clone();
    second_game.id = "game-2".into();
    second_game.instance_path = second_root.clone();
    second_game.mod_path = second_root;
    settings.games.extend([first_game, second_game]);
    config.save_settings(settings).unwrap();
    let (validated, failures) = crate::platform::fs::guard::validate_mod_toggle_paths(
        &config,
        "game-1",
        &["DISABLED Blue".into()],
    )
    .unwrap();
    assert!(failures.is_empty());

    assert!(validate_bulk_toggle_source_bindings(&config, "game-2", &validated, None).is_err());
    assert!(first_root.join("DISABLED Blue").exists());
}

#[test]
fn disk_receipt_rejects_replacement_target_and_recreated_source() {
    let temp = tempfile::tempdir().unwrap();
    let old_path = temp.path().join("DISABLED Blue");
    let new_path = temp.path().join("Blue");
    let parked = temp.path().join("parked");
    std::fs::create_dir(&old_path).unwrap();
    let expected_identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            &old_path,
        )
        .unwrap();
    let steps = vec![bulk::PreparedToggleStep {
        sequence: 0,
        old_path: old_path.clone(),
        new_path: new_path.clone(),
        expected_identity,
    }];
    std::fs::rename(&old_path, &new_path).unwrap();
    assert!(verify_bulk_toggle_disk_receipt(&steps, &[0]).is_ok());
    std::fs::create_dir(&old_path).unwrap();
    assert!(verify_bulk_toggle_disk_receipt(&steps, &[0]).is_err());
    std::fs::remove_dir(&old_path).unwrap();
    std::fs::rename(&new_path, &parked).unwrap();
    std::fs::create_dir(&new_path).unwrap();
    assert!(verify_bulk_toggle_disk_receipt(&steps, &[0]).is_err());
    assert!(parked.exists());
}

#[test]
fn superseded_bulk_items_are_unprocessed_without_claiming_storage_success() {
    let result = bulk::BulkResult::new(vec!["E:/Mods/Bob".into()], Vec::new());
    let result = settle_superseded_bulk_items(result, 2, 1);
    assert_eq!(result.success, ["E:/Mods/Bob"]);
    assert!(result.cancelled);
    assert_eq!(result.processed_count, 1);
    assert_eq!(result.unprocessed_count, 1);
}

#[test]
fn chunk_results_keep_all_commits_and_latest_disk_revision() {
    let mut aggregate = bulk::BulkResult::new(Vec::new(), Vec::new());
    let mut first = bulk::BulkResult::new(vec!["E:/Mods/A".into()], Vec::new());
    first.disk_revision = Some(3);
    let mut second = bulk::BulkResult::new(vec!["E:/Mods/B".into()], Vec::new());
    second.disk_revision = Some(5);
    merge_toggle_chunk_result(&mut aggregate, first);
    merge_toggle_chunk_result(&mut aggregate, second);
    assert_eq!(aggregate.success, ["E:/Mods/A", "E:/Mods/B"]);
    assert_eq!(aggregate.disk_revision, Some(5));
}

#[test]
fn a_newer_single_intent_removes_only_its_folder_from_a_bulk_chunk() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("A");
    let second = temp.path().join("B");
    let disabled = temp.path().join("DISABLED A");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let coordinator = MutationCoordinator::unconfigured();
    let paths = vec![
        first.to_string_lossy().into_owned(),
        second.to_string_lossy().into_owned(),
    ];
    let bulk = coordinator.admit_intents(
        "game",
        Some(1),
        paths.iter().cloned().map(IntentTarget::ModPath),
    );
    std::fs::rename(&first, &disabled).unwrap();
    coordinator.admit_intents(
        "game",
        Some(2),
        [IntentTarget::ModPath(
            disabled.to_string_lossy().into_owned(),
        )],
    );
    assert_eq!(
        current_toggle_paths(&bulk, "game", &paths),
        [second.to_string_lossy().into_owned()]
    );
}

#[test]
fn oversized_bulk_requests_are_rejected_before_registration_or_io() {
    let paths = vec!["mod".to_string(); MAX_BULK_PATHS + 1];
    assert!(matches!(
        validate_bulk_size(&paths),
        Err(AppError::Validation(_))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn snapshot_guard_rejects_a_replacement_that_occurs_while_waiting_for_the_game_lock() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let selected_path = temp_dir.path().join("Selected");
    let original_path = temp_dir.path().join("Original");
    std::fs::create_dir(&selected_path).expect("selected folder");
    let expected_identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            &selected_path,
        )
        .expect("filesystem identity");
    let expected = vec![(
        selected_path.to_string_lossy().into_owned(),
        expected_identity,
    )];
    let state = Arc::new(
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        ),
    );
    let blocker = state.game_lock("game-1").lock_owned().await;
    let waiting_state = Arc::clone(&state);
    let waiter = tokio::spawn(async move {
        acquire_snapshot_game_guard(&waiting_state, "game-1", Some(&expected))
            .await
            .map(drop)
    });

    std::fs::rename(&selected_path, &original_path).expect("move original folder");
    std::fs::create_dir(&selected_path).expect("replacement folder");
    drop(blocker);

    let error = waiter
        .await
        .expect("guard task")
        .expect_err("replacement must expire snapshot");
    assert!(matches!(error, AppError::ExplorerSnapshotExpired));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn folder_conflicts_become_per_item_failures_without_dropping_safe_paths() {
    use crate::modules::reconciliation::api::disk_reconcile::types::{
        FolderNameConflictCandidate, FolderNameConflictGroup,
    };
    use crate::modules::settings::api::config::GameConfig;

    let pool = crate::test_utils::init_test_db().await.pool;
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let mods_root = temp_dir.path().join("Mods");
    let conflicted = mods_root.join("DISABLED Conflict");
    let safe = mods_root.join("DISABLED Safe");
    std::fs::create_dir_all(&conflicted).expect("conflicted folder");
    std::fs::create_dir_all(&safe).expect("safe folder");

    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "game-1".to_string(),
        name: "Test Game".to_string(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        instance_path: mods_root.clone(),
        mod_path: mods_root.clone(),
        ready_to_move_path: None,
        launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
        game_exe: Some(mods_root.join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    });
    config.save_settings(settings).expect("save settings");

    let requested = vec!["DISABLED Conflict".to_string(), "DISABLED Safe".to_string()];
    let validated = crate::platform::fs::guard::validate_paths(&config, "game-1", &requested)
        .expect("paths should validate");
    let conflicts = vec![FolderNameConflictGroup {
        group_id: "conflict".to_string(),
        identity: "conflict".to_string(),
        display_name: "Conflict".to_string(),
        candidates: vec![FolderNameConflictCandidate {
            path: conflicted
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            folder_name: "DISABLED Conflict".to_string(),
            base_name: "Conflict".to_string(),
            is_enabled: false,
        }],
    }];

    let (safe_paths, failures) = partition_toggle_paths(validated, &conflicts, false);

    assert_eq!(safe_paths.len(), 1);
    assert_eq!(safe_paths[0].original(), "DISABLED Safe");
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].path, "DISABLED Conflict");

    let validated = crate::platform::fs::guard::validate_paths(&config, "game-1", &requested)
        .expect("paths still validate");
    let (safe_paths, failures) = partition_toggle_paths(validated, &conflicts, true);
    assert_eq!(
        safe_paths.len(),
        2,
        "physically bound toggles reach actual destination validation"
    );
    assert!(
        failures.is_empty(),
        "logical conflict groups must not block a free destination"
    );
}

#[test]
fn bulk_receipt_rebases_selected_identity_and_descendants_without_dropping_other_targets() {
    use crate::modules::workspace::api::domain::workspace::WorkspacePathRewrite;
    let root = std::path::PathBuf::from("Mods");
    let old = root.join("A");
    let new = root.join("DISABLED A");
    let unrelated = root.join("B");
    let result = rebase_toggle_identities(
        vec![
            (old.to_string_lossy().into_owned(), "physical-a".into()),
            (
                old.join("Child").to_string_lossy().into_owned(),
                "physical-child".into(),
            ),
            (
                unrelated.to_string_lossy().into_owned(),
                "physical-b".into(),
            ),
        ],
        &[WorkspacePathRewrite {
            old_path: old.to_string_lossy().into_owned(),
            new_path: new.to_string_lossy().into_owned(),
        }],
    );
    assert_eq!(
        result,
        vec![
            (new.to_string_lossy().into_owned(), "physical-a".into()),
            (
                new.join("Child").to_string_lossy().into_owned(),
                "physical-child".into()
            ),
            (
                unrelated.to_string_lossy().into_owned(),
                "physical-b".into()
            ),
        ]
    );
}

#[test]
fn bulk_cancel_targets_only_the_requested_operation() {
    let state = BulkCancelState::new();
    let first = state.register("first").expect("first operation");
    let second = state.register("second").expect("second operation");

    state.cancel("second");

    assert!(!first.flag().load(Ordering::SeqCst));
    assert!(second.flag().load(Ordering::SeqCst));
    drop(second);
    let replacement = state.register("second").expect("reused operation ID");
    assert!(!replacement.flag().load(Ordering::SeqCst));
}

#[test]
fn bulk_cancel_rejects_colons_and_oversized_ids_and_accepts_generated_disable_object_id() {
    let state = BulkCancelState::new();
    assert!(state.register("disable-object-mods:obj-1").is_err());
    assert!(state.register(&"a".repeat(129)).is_err());

    let generated = format!("disable-object-{}", uuid::Uuid::new_v4().simple());
    let guard = state
        .register(&generated)
        .expect("generated disable-object id must be accepted");
    assert!(!guard.flag().load(Ordering::SeqCst));
}

#[test]
fn preflight_failures_do_not_change_execution_progress_totals() {
    let mut result = bulk::BulkResult::new(vec!["done".to_string()], Vec::new())
        .with_execution_state(true, 1, 3);
    append_preflight_failures(
        &mut result,
        vec![bulk::BulkActionError {
            path: "missing".to_string(),
            error: AppError::Io("Mod folder is no longer available".to_string()),
        }],
    );

    assert_eq!(result.processed_count, 1);
    assert_eq!(result.unprocessed_count, 2);
    assert_eq!(result.failures.len(), 1);
}

#[test]
fn physical_selection_keys_keep_enabled_and_disabled_conflict_candidates_distinct() {
    assert_ne!(
        physical_path_key(std::path::Path::new("C:/Mods/DISABLED Blue")),
        physical_path_key(std::path::Path::new("C:/Mods/Blue")),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn bulk_toggle_deduplicates_aliases_and_rejects_nested_targets() {
    use crate::modules::settings::api::config::GameConfig;

    let pool = crate::test_utils::init_test_db().await.pool;
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let mods_root = temp_dir.path().join("Mods");
    let parent = mods_root.join("Parent");
    let child = parent.join("Child");
    let sibling = mods_root.join("Sibling");
    std::fs::create_dir_all(&child).expect("nested folders");
    std::fs::create_dir_all(&sibling).expect("sibling folder");

    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "game-1".to_string(),
        name: "Test Game".to_string(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        instance_path: mods_root.clone(),
        mod_path: mods_root.clone(),
        ready_to_move_path: None,
        launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
        game_exe: Some(mods_root.join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    });
    config.save_settings(settings).expect("save settings");

    let aliases = vec![
        "Sibling".to_string(),
        sibling
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    ];
    let (validated, failures) =
        crate::platform::fs::guard::validate_mod_toggle_paths(&config, "game-1", &aliases)
            .expect("aliases stay inside the root");
    let (safe, overlaps) = normalize_toggle_paths(validated);
    assert!(failures.is_empty());
    assert!(overlaps.is_empty());
    assert_eq!(safe.len(), 1, "canonical aliases execute only once");

    let nested = vec!["Parent".to_string(), "Parent/Child".to_string()];
    let (validated, failures) =
        crate::platform::fs::guard::validate_mod_toggle_paths(&config, "game-1", &nested)
            .expect("nested paths are individually contained");
    let (safe, overlaps) = normalize_toggle_paths(validated);
    assert!(failures.is_empty());
    assert!(safe.is_empty());
    assert_eq!(
        overlaps
            .iter()
            .map(|failure| failure.path.as_str())
            .collect::<Vec<_>>(),
        vec!["Parent", "Parent/Child"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn collect_enabled_object_mod_paths_ignores_system_disabled_and_missing_dirs() {
    let pool = crate::test_utils::init_test_db().await.pool;
    let temp = tempfile::tempdir().unwrap();
    let mods_root = temp.path();

    let enabled_dir = mods_root.join("Raiden").join("CoolSkin");
    let disabled_dir = mods_root.join("Raiden").join("DISABLED AltSkin");
    let system_dir = mods_root.join("Raiden").join(".preset");
    let disabled_status_dir = mods_root.join("Raiden").join("DisabledStatus");
    std::fs::create_dir_all(&enabled_dir).unwrap();
    std::fs::create_dir_all(&disabled_dir).unwrap();
    std::fs::create_dir_all(&system_dir).unwrap();
    std::fs::create_dir_all(&disabled_status_dir).unwrap();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "game-1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: &mods_root.to_string_lossy(),
            mods_path: Some(&mods_root.to_string_lossy()),
        },
    )
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO objects (id, game_id, name, folder_path, object_type) VALUES ('obj-1', 'game-1', 'Raiden', 'Raiden', 'Character')",
    )
    .execute(&pool)
    .await
    .unwrap();

    for (id, actual_name, folder_path, key, status) in [
        (
            "m1",
            "CoolSkin",
            "Raiden/CoolSkin",
            "raiden/coolskin",
            1_i64,
        ),
        (
            "m2",
            "DISABLED AltSkin",
            "Raiden/DISABLED AltSkin",
            "raiden/disabled altskin",
            1_i64,
        ),
        ("m3", ".preset", "Raiden/.preset", "raiden/.preset", 1_i64),
        (
            "m4",
            "MissingOnDisk",
            "Raiden/MissingOnDisk",
            "raiden/missingondisk",
            1_i64,
        ),
        (
            "m5",
            "DisabledStatus",
            "Raiden/DisabledStatus",
            "raiden/disabledstatus",
            0_i64,
        ),
    ] {
        sqlx::query(
            "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status) VALUES (?, 'game-1', 'obj-1', ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(actual_name)
        .bind(folder_path)
        .bind(key)
        .bind(status)
        .execute(&pool)
        .await
        .unwrap();
    }

    let collected = collect_enabled_object_mod_paths(&pool, mods_root, "game-1", "obj-1")
        .await
        .expect("collect enabled object mods");

    assert_eq!(
        collected
            .into_iter()
            .map(std::path::PathBuf::from)
            .collect::<Vec<_>>(),
        vec![enabled_dir]
    );
}
