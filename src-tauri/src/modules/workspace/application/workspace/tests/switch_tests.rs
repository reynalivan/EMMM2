use super::{default_switch_refresh_scopes, resolve_mod_target_path, WorkspaceRefreshScope};
use crate::modules::games::domain::models::{GameType, ItemStatus};
use crate::test_utils::{
    insert_test_game, insert_test_mod, insert_test_object, TestGameFixture, TestModFixture,
    TestObjectFixture,
};

#[test]
fn switch_refresh_scopes_include_collections_for_unsaved_runtime_counts() {
    let scopes = default_switch_refresh_scopes();

    assert!(scopes.contains(&WorkspaceRefreshScope::Collections));
}

#[test]
fn switch_impact_rewrites_original_cache_path_to_resolved_path() {
    let impact = super::build_switch_impact(
        Some("Alice/DISABLED Blue Dress"),
        Some("Alice/Blue Dress"),
        &["Alice/Blue Dress".to_string()],
        &["o1".to_string()],
    );

    assert_eq!(impact.rewrites.len(), 1);
    assert_eq!(impact.rewrites[0].old_path, "Alice/DISABLED Blue Dress");
    assert_eq!(impact.rewrites[0].new_path, "Alice/Blue Dress");
}

#[tokio::test]
async fn resolves_stale_disabled_cache_path_to_enabled_disk_sibling() {
    let pool = crate::test_utils::init_test_db().await.pool;
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let mods_path = temp_dir.path().join("mods");
    let enabled_path = mods_path.join("Alice").join("Blue Dress");
    std::fs::create_dir_all(&enabled_path).expect("enabled mod folder should exist");

    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g_switch_resolve_enabled",
            name: "ZZZ",
            game_type: GameType::Gimi,
            path: "/game_switch_resolve_enabled",
            mods_path: Some(mods_path.to_str().unwrap()),
        },
    )
    .await
    .unwrap();
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "o_switch_resolve_enabled",
            game_id: "g_switch_resolve_enabled",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "m_switch_resolve_enabled",
            game_id: "g_switch_resolve_enabled",
            object_id: Some("o_switch_resolve_enabled"),
            actual_name: "Blue Dress",
            folder_path: "Alice/DISABLED Blue Dress",
            status: ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(mods_path.to_str().unwrap()),
        },
    )
    .await
    .unwrap();

    let stale_path = mods_path.join("Alice").join("DISABLED Blue Dress");
    let resolved = resolve_mod_target_path(
        &pool,
        "g_switch_resolve_enabled",
        &stale_path.to_string_lossy(),
        true,
    )
    .await
    .unwrap();

    assert_eq!(resolved.path, enabled_path.to_string_lossy());
    assert_eq!(
        resolved.changed_object_ids,
        vec!["o_switch_resolve_enabled".to_string()]
    );
}

#[tokio::test]
async fn resolves_stale_enabled_cache_path_to_disabled_disk_sibling() {
    let pool = crate::test_utils::init_test_db().await.pool;
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let mods_path = temp_dir.path().join("mods");
    let disabled_path = mods_path.join("Alice").join("DISABLED Blue Dress");
    std::fs::create_dir_all(&disabled_path).expect("disabled mod folder should exist");

    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g_switch_resolve_disabled",
            name: "ZZZ",
            game_type: GameType::Gimi,
            path: "/game_switch_resolve_disabled",
            mods_path: Some(mods_path.to_str().unwrap()),
        },
    )
    .await
    .unwrap();
    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "o_switch_resolve_disabled",
            game_id: "g_switch_resolve_disabled",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "m_switch_resolve_disabled",
            game_id: "g_switch_resolve_disabled",
            object_id: Some("o_switch_resolve_disabled"),
            actual_name: "Blue Dress",
            folder_path: "Alice/Blue Dress",
            status: ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(mods_path.to_str().unwrap()),
        },
    )
    .await
    .unwrap();

    let stale_path = mods_path.join("Alice").join("Blue Dress");
    let resolved = resolve_mod_target_path(
        &pool,
        "g_switch_resolve_disabled",
        &stale_path.to_string_lossy(),
        false,
    )
    .await
    .unwrap();

    assert_eq!(resolved.path, disabled_path.to_string_lossy());
    assert_eq!(
        resolved.changed_object_ids,
        vec!["o_switch_resolve_disabled".to_string()]
    );
}

#[tokio::test]
async fn execute_with_outcome_rolls_back_failing_child_batch_before_parent_batch() {
    use super::{PreparedModSwitch, PreparedWorkspaceExecutionError};
    use crate::modules::library::application::mods::bulk::prepare_bulk_toggle;

    let tmp = tempfile::tempdir().unwrap();
    let disabled_parent = tmp.path().join("DISABLED Parent");
    let enabled_parent = tmp.path().join("Parent");
    let child_one_disabled = enabled_parent.join("DISABLED Child1");
    let child_one_enabled = enabled_parent.join("Child1");
    let child_two_disabled = enabled_parent.join("DISABLED Child2");

    std::fs::create_dir_all(&disabled_parent).unwrap();
    let parent_batch = prepare_bulk_toggle(std::slice::from_ref(&disabled_parent), true);

    std::fs::create_dir_all(&child_one_disabled).unwrap();
    std::fs::create_dir_all(&child_two_disabled).unwrap();
    let child_batch = prepare_bulk_toggle(&[child_one_disabled.clone(), child_two_disabled], true);
    std::fs::remove_dir_all(&enabled_parent).unwrap();
    std::fs::create_dir_all(disabled_parent.join("DISABLED Child1")).unwrap();

    let prepared = PreparedModSwitch {
        target_path: child_one_disabled.to_string_lossy().into_owned(),
        final_target_path: child_one_enabled.to_string_lossy().into_owned(),
        changed_object_ids: Vec::new(),
        duplicates: Vec::new(),
        batches: vec![parent_batch, child_batch],
        logical_rewrites: Vec::new(),
    };
    let watcher = crate::modules::workspace::application::scanner::watcher::WatcherState::new();

    let err = prepared
        .execute_batches(None, &watcher)
        .await
        .expect_err("second step in child batch does not exist and must trigger rollback");

    assert!(
        matches!(err, PreparedWorkspaceExecutionError::Apply(_)),
        "LIFO rollback must restore child before parent without Compensation error, got: {err:?}"
    );
    assert!(
        disabled_parent.is_dir(),
        "parent must be restored to DISABLED"
    );
    assert!(
        disabled_parent.join("DISABLED Child1").is_dir(),
        "child must be restored to DISABLED under restored parent"
    );
}

#[tokio::test]
async fn prepare_workspace_switch_rejects_configured_mods_root() {
    let context = crate::test_utils::init_test_db().await;
    let pool = &context.pool;
    let temp = tempfile::TempDir::new().unwrap();
    let mods_root = temp.path().join("Mods");
    std::fs::create_dir_all(&mods_root).unwrap();
    let game_path_str = temp.path().to_string_lossy().into_owned();
    let mods_root_str = mods_root.to_string_lossy().into_owned();

    insert_test_game(
        pool,
        &TestGameFixture {
            id: "g-root",
            name: "RootTest",
            game_type: GameType::Gimi,
            path: &game_path_str,
            mods_path: Some(&mods_root_str),
        },
    )
    .await
    .unwrap();
    let config =
        crate::modules::settings::application::config::ConfigService::new_for_test_async(
            pool.clone(),
        )
        .await;

    let input = super::WorkspaceSwitchInput {
        game_id: "g-root".to_string(),
        target: crate::modules::workspace::domain::workspace::WorkspaceSwitchTarget {
            kind: super::WorkspaceSwitchTargetKind::ModPath,
            value: mods_root_str,
            expected_identity: None,
        },
        desired_enabled: false,
        resolution: super::WorkspaceSwitchResolution::Normal,
        enable_disabled_ancestors: false,
        parent_enable_confirmation: None,
        origin_surface:
            crate::modules::workspace::domain::workspace::WorkspaceSwitchOriginSurface::FolderGrid,
    };

    let err = super::prepare_switch(&input, &config, pool)
        .await
        .expect_err("mods_root itself must never be a switch target");
    assert!(matches!(err, crate::shared::errors::AppError::Security(_)));
}
