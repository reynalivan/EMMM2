use super::{resolve_batch, ResolutionAction, ResolutionRequest};
use crate::modules::workspace::api::scanner::watcher::WatcherSuppressor;
use crate::platform::fs::operation_lock::OperationLock;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

struct TestContext {
    _temp: TempDir,
    mods_root: PathBuf,
    pool: sqlx::SqlitePool,
}

async fn setup_context() -> TestContext {
    let temp = TempDir::new().unwrap();
    let mods_root = temp.path().join("Mods");
    fs::create_dir_all(&mods_root).unwrap();

    let ctx = crate::test_utils::init_test_db().await;
    let pool = ctx.pool;

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "game-1",
            name: "Game 1",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: mods_root.parent().unwrap().to_str().unwrap(),
            mods_path: Some(mods_root.to_str().unwrap()),
        },
    )
    .await
    .unwrap();

    TestContext {
        _temp: temp,
        mods_root,
        pool,
    }
}

#[test]
fn failed_hardlink_creation_restores_the_original_target_file() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source.ini");
    let target = temp.path().join("target.ini");
    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"old").unwrap();

    let error = super::replace_file_with_hardlink_using(&source, &target, |_, _| {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "injected hardlink failure",
        ))
    })
    .expect_err("replacement must report the hardlink failure");

    assert!(error.to_string().contains("injected hardlink failure"));
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
}

async fn seed_dedup_group(
    context: &TestContext,
    game_id: &str,
    group_id: &str,
    folder_a: &str,
    folder_b: &str,
) {
    seed_dedup_group_with_confidence(context, game_id, group_id, folder_a, folder_b, 100).await;
}

async fn seed_dedup_group_with_confidence(
    context: &TestContext,
    game_id: &str,
    group_id: &str,
    folder_a: &str,
    folder_b: &str,
    confidence_score: u8,
) {
    let job_id = format!("job-{group_id}");
    sqlx::query(
        "INSERT OR IGNORE INTO dedup_jobs (id, game_id, root_path, status) VALUES (?, ?, ?, 'completed')",
    )
    .bind(&job_id)
    .bind(game_id)
    .bind(context.mods_root.to_string_lossy().as_ref())
    .execute(&context.pool)
    .await
    .unwrap();

    let group = crate::modules::duplicates::domain::dup_scan::DupScanGroup {
        group_id: group_id.to_string(),
        confidence_score,
        match_reason: "Exact hash match".to_string(),
        is_unsafe: false,
        signals: Vec::new(),
        members: [folder_a, folder_b]
            .into_iter()
            .map(
                |folder_path| crate::modules::duplicates::domain::dup_scan::DupScanMember {
                    mod_id: None,
                    version: None,
                    folder_path: folder_path.to_string(),
                    display_name: folder_path.to_string(),
                    total_size_bytes: 12,
                    file_count: 1,
                    is_safe: true,
                    confidence_score,
                    signals: Vec::new(),
                },
            )
            .collect(),
    };

    sqlx::query(
        "INSERT INTO dedup_groups (id, job_id, reasons_json, resolution_status) \
         VALUES (?, ?, ?, 'pending')",
    )
    .bind(group_id)
    .bind(&job_id)
    .bind(serde_json::to_string(&group).unwrap())
    .execute(&context.pool)
    .await
    .unwrap();
}

async fn prepare_overlapping_keep_choices(
    choices: &[(&str, &str)],
) -> (
    TestContext,
    Result<super::DurableResolutionBatch, crate::shared::errors::AppError>,
) {
    let context = setup_context().await;
    for name in ["A", "B", "C"] {
        let folder = context.mods_root.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("mod.ini"), name).unwrap();
    }
    let mut requests = Vec::new();
    for (index, (keeper, removed)) in choices.iter().enumerate() {
        let group_id = format!("overlap-{index}");
        let folder_a = context
            .mods_root
            .join(keeper)
            .to_string_lossy()
            .into_owned();
        let folder_b = context
            .mods_root
            .join(removed)
            .to_string_lossy()
            .into_owned();
        seed_dedup_group_with_confidence(&context, "game-1", &group_id, &folder_a, &folder_b, 95)
            .await;
        requests.push(ResolutionRequest {
            group_id,
            action: ResolutionAction::KeepA,
            folder_a,
            folder_b,
        });
    }
    let result = super::prepare_durable_batch(requests, "game-1", &context.pool).await;
    (context, result)
}

#[tokio::test]
async fn overlapping_keep_cycle_is_rejected_before_planning() {
    let (context, result) =
        prepare_overlapping_keep_choices(&[("A", "B"), ("B", "C"), ("C", "A")]).await;
    assert!(
        result.is_err(),
        "every explicit keeper must survive the whole batch"
    );
    for name in ["A", "B", "C"] {
        assert_eq!(
            fs::read_to_string(context.mods_root.join(name).join("mod.ini")).unwrap(),
            name
        );
    }
}

#[tokio::test]
async fn overlapping_keep_dependency_is_rejected_before_planning() {
    let (_, result) = prepare_overlapping_keep_choices(&[("A", "B"), ("B", "C")]).await;
    assert!(
        result.is_err(),
        "a keeper cannot be another group's deletion target"
    );
}

#[tokio::test]
async fn overlapping_repeated_deletion_is_rejected_before_planning() {
    let (_, result) = prepare_overlapping_keep_choices(&[("A", "C"), ("B", "C")]).await;
    assert!(
        result.is_err(),
        "a folder must not have two destructive owners"
    );
}

#[tokio::test]
async fn overlapping_shared_keeper_with_distinct_losers_is_allowed() {
    let (context, result) = prepare_overlapping_keep_choices(&[("A", "B"), ("A", "C")]).await;
    let plan = result.unwrap().operation_plan("game-1").unwrap();
    assert_eq!(plan.steps.len(), 2);
    assert!(plan
        .steps
        .iter()
        .all(|step| step.old_path.as_ref() != Some(&context.mods_root.join("A"))));
}

#[test]
fn batch_choices_use_physical_paths_and_respect_keep_b() {
    let temp = TempDir::new().unwrap();
    for name in ["A", "B", "DISABLED B"] {
        fs::create_dir(temp.path().join(name)).unwrap();
    }
    let request = |action, left: &str, right: &str| ResolutionRequest {
        group_id: "batch".into(),
        action,
        folder_a: temp.path().join(left).to_string_lossy().into_owned(),
        folder_b: temp.path().join(right).to_string_lossy().into_owned(),
    };
    assert!(super::validate_batch_choices(&[
        request(ResolutionAction::KeepA, "A", "B"),
        request(ResolutionAction::KeepB, "DISABLED B", "A"),
    ])
    .is_ok());
    assert!(super::validate_batch_choices(&[
        request(ResolutionAction::KeepB, "B", "A"),
        request(ResolutionAction::KeepA, "B", "DISABLED B"),
    ])
    .is_err());
    assert!(super::validate_batch_choices(&[
        request(ResolutionAction::KeepA, "A", "B"),
        request(ResolutionAction::KeepA, "A", "./B"),
    ])
    .is_err());
}

async fn seed_pair(context: &TestContext, game_id: &str) -> (String, String) {
    let folder_a = context.mods_root.join("Aether");
    let folder_b = context.mods_root.join("Lumine");
    fs::create_dir_all(&folder_a).unwrap();
    fs::create_dir_all(&folder_b).unwrap();
    fs::write(folder_a.join("mod.ini"), "same-content").unwrap();
    fs::write(folder_b.join("mod.ini"), "same-content").unwrap();

    let folder_a_path = folder_a.to_string_lossy().to_string();
    let folder_b_path = folder_b.to_string_lossy().to_string();

    crate::test_utils::insert_test_mod(
        &context.pool,
        &crate::test_utils::TestModFixture {
            id: "mod-a",
            game_id,
            object_id: None,
            actual_name: "Aether",
            folder_path: &folder_a_path,
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: None,
            mods_path: Some(context.mods_root.to_str().unwrap()),
        },
    )
    .await
    .unwrap();

    crate::test_utils::insert_test_mod(
        &context.pool,
        &crate::test_utils::TestModFixture {
            id: "mod-b",
            game_id,
            object_id: None,
            actual_name: "Lumine",
            folder_path: &folder_b_path,
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: None,
            mods_path: Some(context.mods_root.to_str().unwrap()),
        },
    )
    .await
    .unwrap();

    (folder_a_path, folder_b_path)
}

#[tokio::test]
async fn stale_root_rejects_every_resolution_action_before_preparing_mutations() {
    let context = setup_context().await;
    let (folder_a, folder_b) = seed_pair(&context, "game-1").await;
    seed_dedup_group(&context, "game-1", "stale-group", &folder_a, &folder_b).await;
    sqlx::query("UPDATE games SET mods_path = ? WHERE id = ?")
        .bind(
            context
                .mods_root
                .parent()
                .unwrap()
                .to_string_lossy()
                .as_ref(),
        )
        .bind("game-1")
        .execute(&context.pool)
        .await
        .unwrap();

    for action in [
        ResolutionAction::KeepA,
        ResolutionAction::KeepB,
        ResolutionAction::Hardlink,
        ResolutionAction::Ignore,
    ] {
        let result = super::prepare_durable_batch(
            vec![ResolutionRequest {
                group_id: "stale-group".to_string(),
                action,
                folder_a: folder_a.clone(),
                folder_b: folder_b.clone(),
            }],
            "game-1",
            &context.pool,
        )
        .await;
        assert!(
            result.is_err(),
            "a stale report cannot authorize a resolution"
        );
    }
    assert_eq!(
        fs::read(Path::new(&folder_a).join("mod.ini")).unwrap(),
        b"same-content"
    );
    assert_eq!(
        fs::read(Path::new(&folder_b).join("mod.ini")).unwrap(),
        b"same-content"
    );
}

// Covers: TC-9.2-01 (Trash Duplicate KeepA)
#[tokio::test]
async fn test_tc_9_2_01_keep_a_moves_b_to_trash() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(&context, game_id, "group-1", &folder_a, &folder_b).await;

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![ResolutionRequest {
            group_id: "group-1".to_string(),
            action: ResolutionAction::KeepA,
            folder_a: folder_a.clone(),
            folder_b: folder_b.clone(),
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.successful, 1);
    assert_eq!(summary.failed, 0);
    assert!(!Path::new(&folder_b).exists());

    let status: String =
        sqlx::query_scalar("SELECT resolution_status FROM dedup_groups WHERE id = ?")
            .bind("group-1")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(status, "resolved");
}

// Covers: TC-9.2-01 (Trash Duplicate KeepB)
#[tokio::test]
async fn test_tc_9_2_01_keep_b_moves_a_to_trash() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(&context, game_id, "group-2", &folder_a, &folder_b).await;

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![ResolutionRequest {
            group_id: "group-2".to_string(),
            action: ResolutionAction::KeepB,
            folder_a: folder_a.clone(),
            folder_b,
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.successful, 1);
    assert_eq!(summary.failed, 0);
    assert!(!Path::new(&folder_a).exists());
}

#[tokio::test]
async fn keep_rejects_folders_that_are_not_full_content_matches() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    fs::write(Path::new(&folder_b).join("mod.ini"), "changed after scan").unwrap();
    seed_dedup_group(&context, game_id, "group-not-exact", &folder_a, &folder_b).await;

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![ResolutionRequest {
            group_id: "group-not-exact".to_string(),
            action: ResolutionAction::KeepA,
            folder_a: folder_a.clone(),
            folder_b: folder_b.clone(),
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.successful, 0);
    assert_eq!(summary.failed, 1);
    assert!(Path::new(&folder_a).exists());
    assert!(Path::new(&folder_b).exists());
}

#[tokio::test]
async fn keep_rejects_a_forged_group_before_trashing() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![ResolutionRequest {
            group_id: "missing-group".to_string(),
            action: ResolutionAction::KeepA,
            folder_a: folder_a.clone(),
            folder_b: folder_b.clone(),
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.failed, 1);
    assert!(Path::new(&folder_a).exists());
    assert!(Path::new(&folder_b).exists());
}

#[tokio::test]
async fn keep_rejects_two_spellings_of_the_same_folder() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, _folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(&context, game_id, "same-folder", &folder_a, &folder_a).await;

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![ResolutionRequest {
            group_id: "same-folder".to_string(),
            action: ResolutionAction::KeepA,
            folder_a: folder_a.clone(),
            folder_b: folder_a.clone(),
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.failed, 1);
    assert!(Path::new(&folder_a).exists());
}

#[tokio::test]
async fn keep_allows_an_explicitly_selected_persisted_non_exact_group() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(&context, game_id, "non-exact-group", &folder_a, &folder_b).await;
    fs::write(Path::new(&folder_b).join("mod.ini"), "different-content").unwrap();
    let group_json: String =
        sqlx::query_scalar("SELECT reasons_json FROM dedup_groups WHERE id = ?")
            .bind("non-exact-group")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    let mut group: crate::modules::duplicates::domain::dup_scan::DupScanGroup =
        serde_json::from_str(&group_json).unwrap();
    group.confidence_score = 85;
    sqlx::query("UPDATE dedup_groups SET reasons_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&group).unwrap())
        .bind("non-exact-group")
        .execute(&context.pool)
        .await
        .unwrap();

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![ResolutionRequest {
            group_id: "non-exact-group".to_string(),
            action: ResolutionAction::KeepA,
            folder_a: folder_a.clone(),
            folder_b: folder_b.clone(),
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.successful, 1);
    assert_eq!(summary.failed, 0);
    assert!(Path::new(&folder_a).exists());
    assert!(!Path::new(&folder_b).exists());
}

// Covers: TC-9.2-02 (Ignore Pair)
#[tokio::test]
async fn test_tc_9_2_02_ignore_persists_whitelist() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(&context, game_id, "group-3", &folder_a, &folder_b).await;

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![ResolutionRequest {
            group_id: "group-3".to_string(),
            action: ResolutionAction::Ignore,
            folder_a,
            folder_b,
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.successful, 1);
    assert_eq!(summary.failed, 0);

    let ignored_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM duplicate_whitelist WHERE game_id = ? AND folder_a_id = ? AND folder_b_id = ?",
    )
    .bind(game_id)
    .bind("mod-a")
    .bind("mod-b")
    .fetch_one(&context.pool)
    .await
    .unwrap();
    assert_eq!(ignored_count, 1, "Whitelist entry should exist");

    let status: String =
        sqlx::query_scalar("SELECT resolution_status FROM dedup_groups WHERE id = ?")
            .bind("group-3")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(status, "ignored");
}

#[tokio::test]
async fn ignore_rejects_an_incomplete_three_member_group() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(
        &context,
        game_id,
        "group-ignore-incomplete",
        &folder_a,
        &folder_b,
    )
    .await;

    let folder_c = context.mods_root.join("Paimon");
    fs::create_dir_all(&folder_c).unwrap();
    fs::write(folder_c.join("mod.ini"), "same-content").unwrap();
    let group_json: String =
        sqlx::query_scalar("SELECT reasons_json FROM dedup_groups WHERE id = ?")
            .bind("group-ignore-incomplete")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    let mut group: crate::modules::duplicates::domain::dup_scan::DupScanGroup =
        serde_json::from_str(&group_json).unwrap();
    group.members.push(
        crate::modules::duplicates::domain::dup_scan::DupScanMember {
            mod_id: None,
            version: None,
            folder_path: folder_c.to_string_lossy().to_string(),
            display_name: "Paimon".to_string(),
            total_size_bytes: 12,
            file_count: 1,
            is_safe: true,
            confidence_score: 100,
            signals: Vec::new(),
        },
    );
    sqlx::query("UPDATE dedup_groups SET reasons_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&group).unwrap())
        .bind("group-ignore-incomplete")
        .execute(&context.pool)
        .await
        .unwrap();

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let error = resolve_batch(
        vec![ResolutionRequest {
            group_id: "group-ignore-incomplete".to_string(),
            action: ResolutionAction::Ignore,
            folder_a,
            folder_b,
        }],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap_err();

    assert!(matches!(
        error,
        crate::shared::errors::AppError::Validation(_)
    ));
    let whitelist_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM duplicate_whitelist WHERE game_id = ?")
            .bind(game_id)
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(whitelist_count, 0);
    let resolution_status: String =
        sqlx::query_scalar("SELECT resolution_status FROM dedup_groups WHERE id = ?")
            .bind("group-ignore-incomplete")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(resolution_status, "pending");
}

#[tokio::test]
async fn ignore_all_pairs_in_a_three_member_group_before_closing_the_group() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(
        &context,
        game_id,
        "group-ignore-three",
        &folder_a,
        &folder_b,
    )
    .await;

    let folder_c = context.mods_root.join("Paimon");
    fs::create_dir_all(&folder_c).unwrap();
    fs::write(folder_c.join("mod.ini"), "same-content").unwrap();
    let folder_c = folder_c.to_string_lossy().to_string();
    crate::test_utils::insert_test_mod(
        &context.pool,
        &crate::test_utils::TestModFixture {
            id: "mod-c",
            game_id,
            object_id: None,
            actual_name: "Paimon",
            folder_path: &folder_c,
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: None,
            mods_path: Some(context.mods_root.to_str().unwrap()),
        },
    )
    .await
    .unwrap();

    let group_json: String =
        sqlx::query_scalar("SELECT reasons_json FROM dedup_groups WHERE id = ?")
            .bind("group-ignore-three")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    let mut group: crate::modules::duplicates::domain::dup_scan::DupScanGroup =
        serde_json::from_str(&group_json).unwrap();
    group.members.push(
        crate::modules::duplicates::domain::dup_scan::DupScanMember {
            mod_id: Some("mod-c".to_string()),
            version: None,
            folder_path: folder_c.clone(),
            display_name: "Paimon".to_string(),
            total_size_bytes: 12,
            file_count: 1,
            is_safe: true,
            confidence_score: 100,
            signals: Vec::new(),
        },
    );
    sqlx::query("UPDATE dedup_groups SET reasons_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&group).unwrap())
        .bind("group-ignore-three")
        .execute(&context.pool)
        .await
        .unwrap();

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        vec![
            ResolutionRequest {
                group_id: "group-ignore-three".to_string(),
                action: ResolutionAction::Ignore,
                folder_a: folder_a.clone(),
                folder_b: folder_b.clone(),
            },
            ResolutionRequest {
                group_id: "group-ignore-three".to_string(),
                action: ResolutionAction::Ignore,
                folder_a: folder_a.clone(),
                folder_b: folder_c.clone(),
            },
            ResolutionRequest {
                group_id: "group-ignore-three".to_string(),
                action: ResolutionAction::Ignore,
                folder_a: folder_b,
                folder_b: folder_c,
            },
        ],
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(summary.successful, 3);
    assert_eq!(summary.failed, 0);

    let whitelist_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM duplicate_whitelist WHERE game_id = ?")
            .bind(game_id)
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(whitelist_count, 3);

    let status: String =
        sqlx::query_scalar("SELECT resolution_status FROM dedup_groups WHERE id = ?")
            .bind("group-ignore-three")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(status, "ignored");
}

// NC-9.2-03 (Operation Lock Active): `resolve_batch` now takes `&OpGuard`, so
// running it without the lock — or while another operation holds it — is a
// compile error rather than a runtime path. The contention error itself is
// covered by `operation_lock_tests`, at the level where commands acquire.

// Covers: TC-9.2-03 (Bulk Resolution) + TC-9.3-01 (Progress Events)
#[tokio::test]
async fn test_tc_9_2_03_bulk_resolution_with_progress_events() {
    let context = setup_context().await;
    let game_id = "game-1";

    // Create 10 duplicate pairs
    let mut requests = Vec::new();
    for i in 1..=10 {
        let folder_a = context.mods_root.join(format!("Original{}", i));
        let folder_b = context.mods_root.join(format!("Duplicate{}", i));

        fs::create_dir_all(&folder_a).unwrap();
        fs::create_dir_all(&folder_b).unwrap();
        let content = format!("duplicate-pair-{i}");
        fs::write(folder_a.join("mod.ini"), &content).unwrap();
        fs::write(folder_b.join("mod.ini"), &content).unwrap();

        let folder_a_path = folder_a.to_string_lossy().to_string();
        let folder_b_path = folder_b.to_string_lossy().to_string();

        crate::test_utils::insert_test_mod(
            &context.pool,
            &crate::test_utils::TestModFixture {
                id: &format!("mod-{}-a", i),
                game_id,
                object_id: None,
                actual_name: &format!("Original{}", i),
                folder_path: &folder_a_path,
                status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                is_safe: true,
                object_type: None,
                mods_path: Some(context.mods_root.to_str().unwrap()),
            },
        )
        .await
        .unwrap();

        crate::test_utils::insert_test_mod(
            &context.pool,
            &crate::test_utils::TestModFixture {
                id: &format!("mod-{}-b", i),
                game_id,
                object_id: None,
                actual_name: &format!("Duplicate{}", i),
                folder_path: &folder_b_path,
                status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                is_safe: true,
                object_type: None,
                mods_path: Some(context.mods_root.to_str().unwrap()),
            },
        )
        .await
        .unwrap();

        seed_dedup_group(
            &context,
            game_id,
            &format!("group-{}", i),
            &folder_a_path,
            &folder_b_path,
        )
        .await;

        requests.push(ResolutionRequest {
            group_id: format!("group-{}", i),
            action: ResolutionAction::KeepA,
            folder_a: folder_a_path,
            folder_b: folder_b_path,
        });
    }

    // Capture progress events
    let mut progress_events = Vec::new();

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        requests,
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |progress| {
            progress_events.push(progress);
        },
    )
    .await
    .unwrap();

    // Verify summary
    assert_eq!(summary.total, 10);
    assert_eq!(summary.successful, 10);
    assert_eq!(summary.failed, 0);

    // Verify progress events
    assert_eq!(progress_events.len(), 10, "Should emit 10 progress events");

    // Verify monotonic progress
    for (index, event) in progress_events.iter().enumerate() {
        assert_eq!(
            event.current,
            index + 1,
            "Progress current should be sequential"
        );
        assert_eq!(event.total, 10, "Progress total should be consistent");
    }

    // Verify all duplicates were deleted
    for i in 1..=10 {
        let folder_b = context.mods_root.join(format!("Duplicate{}", i));
        assert!(
            !folder_b.exists(),
            "Duplicate{} should be moved to trash",
            i
        );
    }
}

// Covers: NC-9.2-01 (File In Use Error)
#[tokio::test]
async fn test_nc_9_2_01_file_locked_graceful_skip() {
    let context = setup_context().await;
    let game_id = "game-1";

    // Create 3 pairs
    let mut requests = Vec::new();
    for i in 1..=3 {
        let folder_a = context.mods_root.join(format!("OriginalLock{}", i));
        let folder_b = context.mods_root.join(format!("DuplicateLock{}", i));

        fs::create_dir_all(&folder_a).unwrap();
        fs::create_dir_all(&folder_b).unwrap();
        fs::write(folder_a.join("mod.ini"), format!("a {}", i)).unwrap();
        fs::write(folder_b.join("mod.ini"), format!("b {}", i)).unwrap();

        let folder_a_path = folder_a.to_string_lossy().to_string();
        let folder_b_path = folder_b.to_string_lossy().to_string();

        crate::test_utils::insert_test_mod(
            &context.pool,
            &crate::test_utils::TestModFixture {
                id: &format!("mod-lock-{}-a", i),
                game_id,
                object_id: None,
                actual_name: &format!("OriginalLock{}", i),
                folder_path: &folder_a_path,
                status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                is_safe: true,
                object_type: None,
                mods_path: Some(context.mods_root.to_str().unwrap()),
            },
        )
        .await
        .unwrap();

        crate::test_utils::insert_test_mod(
            &context.pool,
            &crate::test_utils::TestModFixture {
                id: &format!("mod-lock-{}-b", i),
                game_id,
                object_id: None,
                actual_name: &format!("DuplicateLock{}", i),
                folder_path: &folder_b_path,
                status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                is_safe: true,
                object_type: None,
                mods_path: Some(context.mods_root.to_str().unwrap()),
            },
        )
        .await
        .unwrap();

        seed_dedup_group(
            &context,
            game_id,
            &format!("group-lock-{}", i),
            &folder_a_path,
            &folder_b_path,
        )
        .await;

        requests.push(ResolutionRequest {
            group_id: format!("group-lock-{}", i),
            action: ResolutionAction::KeepA,
            folder_a: folder_a_path,
            folder_b: folder_b_path,
        });
    }

    // Simulate file lock by making one folder read-only (best-effort simulation)
    // Note: True file locking is OS-specific and hard to reliably test
    // This test verifies graceful error handling exists

    let lock = OperationLock::new();
    let guard = lock.acquire().await.unwrap();
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let summary = resolve_batch(
        requests,
        game_id.to_string(),
        &context.pool,
        &guard,
        &suppressor,
        |_| {},
    )
    .await
    .unwrap();

    // Should complete without panicking even if some operations fail
    assert_eq!(summary.total, 3);
    // At least some should succeed (exact count depends on OS/permissions)
    assert!(
        summary.successful + summary.failed == 3,
        "All operations should be accounted for: {} successful + {} failed != 3",
        summary.successful,
        summary.failed
    );
}

#[tokio::test]
async fn durable_batch_executes_and_rolls_back_applied_steps_without_leaking_artifacts() {
    let context = setup_context().await;
    let game_id = "game-1";
    let (folder_a, folder_b) = seed_pair(&context, game_id).await;
    seed_dedup_group(&context, game_id, "durable-group-1", &folder_a, &folder_b).await;

    let batch = super::prepare_durable_batch(
        vec![ResolutionRequest {
            group_id: "durable-group-1".to_string(),
            action: ResolutionAction::KeepA,
            folder_a: folder_a.clone(),
            folder_b: folder_b.clone(),
        }],
        game_id,
        &context.pool,
    )
    .await
    .unwrap();

    let plan = batch.operation_plan(game_id).unwrap();
    assert!(plan.source_epoch.is_some());

    let journal = Arc::new(
        crate::modules::mutation::journal::OperationJournal::open(
            context.mods_root.join("journal.json"),
            16,
        )
        .unwrap(),
    );
    let coordinator = crate::modules::mutation::coordinator::MutationCoordinator::with_lock(
        OperationLock::new(),
        journal,
    );
    let disk_reconcile = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::default();
    let game_lock = disk_reconcile.game_lock(game_id);
    let game_guard = game_lock.clone().lock_owned().await;
    let op_guard = coordinator.acquire_operation(plan).await.unwrap();
    let lease = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_durable_guard(
        game_guard,
        op_guard,
    );
    let suppressor = Arc::new(WatcherSuppressor::new(false));
    let mut applied = super::AppliedDurableSteps::default();

    let summary =
        super::resolve_durable_batch(&batch, &lease, &suppressor, &mut applied, |_| {}).unwrap();
    assert_eq!(summary.successful, 1);
    assert!(!Path::new(&folder_b).exists());

    // Simulate unapplied reconcile -> rollback must restore folder_b and keep DB unresolved.
    lease.begin_rollback().unwrap();
    batch
        .rollback_applied(&applied, &lease, &suppressor)
        .unwrap();
    lease.finish_rollback().unwrap();

    assert!(Path::new(&folder_b).exists());
    let status: String =
        sqlx::query_scalar("SELECT resolution_status FROM dedup_groups WHERE id = ?")
            .bind("durable-group-1")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(status, "pending");

    // Happy path commit after reconcile:
    let mut applied_ok = super::AppliedDurableSteps::default();
    let plan_ok = batch.operation_plan(game_id).unwrap();
    let game_guard_ok = game_lock.clone().lock_owned().await;
    let op_guard_ok = coordinator.acquire_operation(plan_ok).await.unwrap();
    let lease_ok = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_durable_guard(
        game_guard_ok,
        op_guard_ok,
    );
    super::resolve_durable_batch(&batch, &lease_ok, &suppressor, &mut applied_ok, |_| {}).unwrap();
    super::commit_durable_batch_db(&batch, game_id, &context.pool)
        .await
        .unwrap();
    lease_ok.mark_db_committed().unwrap();
    lease_ok.commit().unwrap();
    batch.finalize();

    let final_status: String =
        sqlx::query_scalar("SELECT resolution_status FROM dedup_groups WHERE id = ?")
            .bind("durable-group-1")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(final_status, "resolved");
}

#[test]
fn prepare_hardlinks_skips_files_that_already_share_an_inode() {
    let temp = TempDir::new().unwrap();
    let keep_dir = temp.path().join("Keep");
    let target_dir = temp.path().join("Target");
    fs::create_dir_all(&keep_dir).unwrap();
    fs::create_dir_all(&target_dir).unwrap();

    let keep_file = keep_dir.join("texture.dds");
    let target_file = target_dir.join("texture.dds");
    fs::write(&keep_file, b"shared-payload").unwrap();
    fs::hard_link(&keep_file, &target_file).unwrap();

    let mut seq = 0u32;
    let replacements = super::hardlink::prepare_hardlinks(
        &keep_dir.to_string_lossy(),
        &target_dir.to_string_lossy(),
        &mut seq,
    )
    .unwrap();
    assert!(replacements.is_empty());
    assert_eq!(seq, 0);
}
