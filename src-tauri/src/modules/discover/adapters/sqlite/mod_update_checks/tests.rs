use super::*;

#[test]
fn matches_toggled_relative_and_absolute_mod_paths() {
    let root = Path::new(r"C:\Games\GIMI\Mods");
    let abs_enabled = normalize_mod_match_key(r"C:\Games\GIMI\Mods\Ayaka\MySkin", Some(root));
    let rel_disabled = normalize_mod_match_key("Ayaka/DISABLED MySkin", Some(root));
    assert_eq!(abs_enabled, "ayaka/myskin");
    assert_eq!(rel_disabled, "ayaka/myskin");
    assert_eq!(abs_enabled, rel_disabled);
}

#[tokio::test]
async fn rewrite_mod_gb_link_paths_preserves_unlinked_tombstones_and_swaps() {
    use crate::modules::games::api::domain::models::GameType;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    let ctx = init_test_db().await;
    insert_test_game(
        &ctx.pool,
        &TestGameFixture {
            id: "game-1",
            name: "GIMI",
            game_type: GameType::Gimi,
            path: "E:/Games/GIMI/GIMI.exe",
            mods_path: Some("E:/Mods"),
        },
    )
    .await
    .expect("game seed");

    mark_mod_gb_unlinked(&ctx.pool, "game-1", "ayaka/first", None)
        .await
        .expect("seed unlinked tombstone");
    upsert_mod_gb_link(
        &ctx.pool,
        "game-1",
        "ayaka/second",
        9002,
        Some(55),
        Some("https://gamebanana.com/mods/9002"),
        "manual",
    )
    .await
    .expect("seed manual link");

    let mut tx = ctx.pool.begin().await.expect("begin tx");
    rewrite_mod_gb_link_paths_batch_tx(
        &mut tx,
        "game-1",
        &[
            ("ayaka/first".to_string(), "ayaka/second".to_string()),
            ("ayaka/second".to_string(), "ayaka/first".to_string()),
        ],
    )
    .await
    .expect("batch swap");
    tx.commit().await.expect("commit");

    let first = get_mod_gb_link(&ctx.pool, "game-1", "ayaka/first")
        .await
        .expect("query first")
        .expect("first present");
    assert_eq!(first.source, "manual");
    assert_eq!(first.gb_item_id, Some(9002));

    let second = get_mod_gb_link(&ctx.pool, "game-1", "ayaka/second")
        .await
        .expect("query second");
    assert!(
        second.is_none(),
        "unlinked tombstone is hidden by get_mod_gb_link"
    );

    let second_effective =
        get_effective_mod_gb_link(&ctx.pool, "game-1", "ayaka/second", None, None)
            .await
            .expect("query second effective");
    assert!(matches!(second_effective, EffectiveModLinkLookup::Unlinked));
}

#[tokio::test]
async fn rewrite_dependent_mod_ids_migrates_mod_update_checks_even_on_conflict() {
    use crate::modules::games::api::domain::models::{GameType, ItemStatus};
    use crate::test_utils::{
        init_test_db, insert_test_game, insert_test_mod, TestGameFixture, TestModFixture,
    };

    let ctx = init_test_db().await;
    insert_test_game(
        &ctx.pool,
        &TestGameFixture {
            id: "game-1",
            name: "GIMI",
            game_type: GameType::Gimi,
            path: "E:/Games/GIMI/GIMI.exe",
            mods_path: Some("E:/Mods"),
        },
    )
    .await
    .expect("game seed");
    insert_test_mod(
        &ctx.pool,
        &TestModFixture {
            id: "mod-old",
            game_id: "game-1",
            object_id: None,
            actual_name: "Old",
            folder_path: "Ayaka/Old",
            status: ItemStatus::Enabled,
            is_safe: true,
            object_type: None,
            mods_path: Some("E:/Mods"),
        },
    )
    .await
    .expect("old mod");
    insert_test_mod(
        &ctx.pool,
        &TestModFixture {
            id: "mod-new",
            game_id: "game-1",
            object_id: None,
            actual_name: "New",
            folder_path: "Ayaka/New",
            status: ItemStatus::Enabled,
            is_safe: true,
            object_type: None,
            mods_path: Some("E:/Mods"),
        },
    )
    .await
    .expect("new mod");

    let empty_diff = ModUpdateDiffDto::default();
    upsert_mod_update_check(
        &ctx.pool,
        &UpsertModUpdateRow {
            mod_id: "mod-old",
            game_id: "game-1",
            gb_item_id: 7001,
            local_file_id: Some(11),
            local_file_md5: Some("abc"),
            local_date_added: Some(1700),
            local_version: Some("1.0"),
            remote_date_modified: Some(1800),
            remote_version: Some("2.0"),
            diff: &empty_diff,
            status: ModUpdateStatus::Available,
            confidence: ModUpdateConfidence::FileHash,
            last_checked_at: "2026-12-20T00:00:00Z",
            last_error: None,
        },
    )
    .await
    .expect("seed old check");
    upsert_mod_update_check(
        &ctx.pool,
        &UpsertModUpdateRow {
            mod_id: "mod-new",
            game_id: "game-1",
            gb_item_id: 9999,
            local_file_id: None,
            local_file_md5: None,
            local_date_added: None,
            local_version: None,
            remote_date_modified: None,
            remote_version: None,
            diff: &empty_diff,
            status: ModUpdateStatus::UpToDate,
            confidence: ModUpdateConfidence::TimestampOnly,
            last_checked_at: "2026-12-19T00:00:00Z",
            last_error: None,
        },
    )
    .await
    .expect("seed stale conflicting new check");

    let mut tx = ctx.pool.begin().await.expect("begin tx");
    crate::modules::library::api::sqlite::mods::defer_foreign_keys_tx(&mut tx)
        .await
        .expect("defer fks");
    crate::modules::library::api::sqlite::mods::rewrite_dependent_mod_ids_tx(
        &mut tx, "mod-old", "mod-new",
    )
    .await
    .expect("rewrite ids");
    tx.commit().await.expect("commit");

    let migrated_item = get_mod_update_gb_item(&ctx.pool, "mod-new")
        .await
        .expect("query migrated");
    assert_eq!(migrated_item, Some(("game-1".to_string(), 7001)));
}

#[tokio::test]
async fn dropped_archive_md5_updates_only_existing_check_rows() {
    use crate::modules::games::api::domain::models::{GameType, ItemStatus};
    use crate::test_utils::{
        init_test_db, insert_test_game, insert_test_mod, TestGameFixture, TestModFixture,
    };

    let ctx = init_test_db().await;
    insert_test_game(
        &ctx.pool,
        &TestGameFixture {
            id: "game-1",
            name: "GIMI",
            game_type: GameType::Gimi,
            path: "E:/Games/GIMI/GIMI.exe",
            mods_path: Some("E:/Mods"),
        },
    )
    .await
    .expect("game seed");
    insert_test_mod(
        &ctx.pool,
        &TestModFixture {
            id: "mod-linked",
            game_id: "game-1",
            object_id: None,
            actual_name: "Linked",
            folder_path: "Ayaka/Linked",
            status: ItemStatus::Enabled,
            is_safe: true,
            object_type: None,
            mods_path: Some("E:/Mods"),
        },
    )
    .await
    .expect("linked mod");

    assert!(!has_mod_update_check(&ctx.pool, "missing-mod")
        .await
        .expect("check missing"));
    assert!(
        !set_dropped_archive_md5(&ctx.pool, "missing-mod", "900150983cd24fb0d6963f7d28e17f72")
            .await
            .expect("update missing")
    );

    let empty_diff = ModUpdateDiffDto::default();
    upsert_mod_update_check(
        &ctx.pool,
        &UpsertModUpdateRow {
            mod_id: "mod-linked",
            game_id: "game-1",
            gb_item_id: 7002,
            local_file_id: None,
            local_file_md5: None,
            local_date_added: None,
            local_version: None,
            remote_date_modified: None,
            remote_version: None,
            diff: &empty_diff,
            status: ModUpdateStatus::UpToDate,
            confidence: ModUpdateConfidence::TimestampOnly,
            last_checked_at: "2026-12-20T00:00:00Z",
            last_error: None,
        },
    )
    .await
    .expect("seed check");

    assert!(has_mod_update_check(&ctx.pool, "mod-linked")
        .await
        .expect("check linked"));
    assert!(
        set_dropped_archive_md5(&ctx.pool, "mod-linked", "900150983cd24fb0d6963f7d28e17f72")
            .await
            .expect("update linked")
    );
    let stored: Option<String> =
        sqlx::query_scalar("SELECT dropped_archive_md5 FROM mod_update_checks WHERE mod_id = ?")
            .bind("mod-linked")
            .fetch_one(&ctx.pool)
            .await
            .expect("read digest");
    assert_eq!(stored.as_deref(), Some("900150983cd24fb0d6963f7d28e17f72"));
}
