//! Characterization tests for `download_service` — they pin the behaviour that
//! exists today (including the quirks), not an idealized contract.

use super::*;
use crate::modules::browser::adapters::sqlite::browser;
use crate::test_utils::init_test_db;

#[tokio::test]
async fn cancel_download_does_not_overwrite_finished_download_or_delete_file() {
    let db = init_test_db().await.pool;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("finished.zip");
    std::fs::write(&file, b"completed mod").unwrap();
    let id = create_download(
        &db,
        "game-1",
        None,
        "finished.zip",
        "https://example.test/finished.zip",
        &file.to_string_lossy(),
    )
    .await
    .unwrap();
    browser::update_status(&db, &id, "finished", Some(13), Some(13), None, None, None)
        .await
        .unwrap();

    cancel_download(&db, &id, Some(true)).await.unwrap();
    let status: String = sqlx::query_scalar("SELECT status FROM browser_downloads WHERE id = ?")
        .bind(&id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(status, "finished");
    assert!(file.exists());
}

#[tokio::test]
async fn uncommitted_native_staging_cannot_be_deleted_through_stale_history() {
    let db = init_test_db().await.pool;
    let dir = tempfile::tempdir().unwrap();
    let file = dir
        .path()
        .join(format!("{NATIVE_DOWNLOAD_TEMP_PREFIX}raced.part"));
    std::fs::write(&file, b"unrelated recreated staging").unwrap();
    let id = create_download(
        &db,
        "game-1",
        None,
        "pack.zip",
        "https://example.test/pack.zip",
        &file.to_string_lossy(),
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE browser_downloads SET tab_label = 'native-test', status = 'failed' WHERE id = ?",
    )
    .bind(&id)
    .execute(&db)
    .await
    .unwrap();
    assert!(delete_download(&db, &id, true).await.is_err());
    assert!(rename_download(&db, &id, "renamed.zip").await.is_err());
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"unrelated recreated staging"
    );
    delete_download(&db, &id, false).await.unwrap();
}

#[test]
fn rollback_preserves_a_recreated_original_download() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original.zip");
    let renamed = dir.path().join("renamed.zip");
    std::fs::write(&original, b"intervening file").unwrap();
    std::fs::write(&renamed, b"download payload").unwrap();

    assert!(rollback_download_rename(&renamed, &original).is_err());
    assert_eq!(std::fs::read(&original).unwrap(), b"intervening file");
    assert_eq!(std::fs::read(&renamed).unwrap(), b"download payload");
}

#[tokio::test]
async fn closed_native_download_rejects_delayed_resumable_status() {
    let db = init_test_db().await.pool;
    let id = create_download(
        &db,
        "game-1",
        None,
        "pack.zip",
        "https://example.com/pack.zip",
        "C:/dl/pack.zip",
    )
    .await
    .unwrap();
    assert!(update_native_status(
        &db,
        &id,
        "in_progress",
        Some(0),
        Some(100),
        None,
        None,
        true
    )
    .await
    .unwrap());
    assert!(update_native_status(
        &db,
        &id,
        "failed",
        None,
        None,
        Some("The source tab was closed"),
        None,
        false
    )
    .await
    .unwrap());
    assert!(!update_native_status(
        &db,
        &id,
        "in_progress",
        Some(10),
        Some(100),
        None,
        None,
        true
    )
    .await
    .unwrap());
    let row = list_downloads(&db, "game-1").await.unwrap().remove(0);
    assert_eq!(row.status, "failed");
    assert_eq!(row.can_resume, Some(false));
    assert_eq!(row.bytes_received, 0);
    assert!(row.finished_at.is_some());
}

#[tokio::test]
async fn completion_persists_final_counters_without_a_progress_sample() {
    let db = init_test_db().await.pool;
    let id = create_download(
        &db,
        "game-1",
        None,
        "pack.zip",
        "https://example.com/pack.zip",
        "C:/dl/pack.zip",
    )
    .await
    .unwrap();
    update_status(&db, &id, "in_progress", Some(0), Some(0), None, None)
        .await
        .unwrap();
    complete_download_record(&db, &id, "C:/dl/pack.zip", 123)
        .await
        .unwrap();
    let row = list_downloads(&db, "game-1").await.unwrap().remove(0);
    assert_eq!(row.status, "finished");
    assert_eq!(row.bytes_received, 123);
    assert_eq!(row.bytes_total, Some(123));
}

async fn status_of(db: &SqlitePool, id: &str) -> Option<String> {
    list_downloads(db, "game-1")
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.id == id)
        .map(|d| d.status)
}

#[tokio::test]
async fn native_completion_cannot_be_overwritten_by_late_startup_status() {
    let db = init_test_db().await.pool;
    let id = create_download(
        &db,
        "game-1",
        None,
        "pack.zip",
        "https://example.com/pack.zip",
        "C:/dl/pack.zip",
    )
    .await
    .unwrap();
    update_native_status(
        &db,
        &id,
        "finished",
        Some(100),
        Some(100),
        None,
        None,
        false,
    )
    .await
    .unwrap();
    update_native_status(
        &db,
        &id,
        "in_progress",
        Some(0),
        Some(100),
        None,
        None,
        true,
    )
    .await
    .unwrap();
    let row = list_downloads(&db, "game-1").await.unwrap().remove(0);
    assert_eq!(row.status, "finished");
    assert_eq!(row.bytes_received, 100);
    assert_eq!(row.can_resume, Some(false));
}

#[tokio::test]
async fn native_resume_clears_the_previous_failure_timestamp() {
    let db = init_test_db().await.pool;
    let id = create_download(
        &db,
        "game-1",
        None,
        "pack.zip",
        "https://example.com/pack.zip",
        "C:/dl/pack.zip",
    )
    .await
    .unwrap();
    update_native_status(
        &db,
        &id,
        "failed",
        Some(10),
        Some(100),
        Some("interrupted"),
        None,
        true,
    )
    .await
    .unwrap();
    update_native_status(
        &db,
        &id,
        "in_progress",
        Some(10),
        Some(100),
        None,
        None,
        true,
    )
    .await
    .unwrap();
    let row = list_downloads(&db, "game-1").await.unwrap().remove(0);
    assert_eq!(row.status, "in_progress");
    assert!(row.finished_at.is_none());
    assert!(row.error_msg.is_none());
}

#[tokio::test]
async fn retention_does_not_remove_a_still_resumable_native_operation() {
    let db = init_test_db().await.pool;
    let id = create_download(
        &db,
        "game-1",
        None,
        "pack.zip",
        "https://example.com/pack.zip",
        "C:/dl/pack.zip",
    )
    .await
    .unwrap();
    update_native_status(
        &db,
        &id,
        "failed",
        Some(10),
        Some(100),
        Some("interrupted"),
        None,
        true,
    )
    .await
    .unwrap();
    sqlx::query("UPDATE browser_downloads SET finished_at = '2020-01-01T00:00:00' WHERE id = ?")
        .bind(&id)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(clear_old_downloads(&db).await.unwrap(), 0);
    assert_eq!(status_of(&db, &id).await.as_deref(), Some("failed"));
}

#[tokio::test]
async fn create_download_lands_as_requested_row_in_the_listing() {
    let db = init_test_db().await.pool;

    let id = create_download(
        &db,
        "game-1",
        Some("sess-1"),
        "pack.zip",
        "https://x/pack.zip",
        "C:/dl/pack.zip",
    )
    .await
    .unwrap();

    let rows = list_downloads(&db, "game-1").await.unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.id, id);
    assert_eq!(row.status, "requested");
    assert_eq!(row.bytes_received, 0);
    assert_eq!(row.session_id.as_deref(), Some("sess-1"));
    assert_eq!(row.file_path.as_deref(), Some("C:/dl/pack.zip"));
    assert!(row.finished_at.is_none());
}

#[tokio::test]
async fn update_status_stamps_finished_at_only_for_terminal_states() {
    let db = init_test_db().await.pool;
    let id = create_download(
        &db,
        "game-1",
        None,
        "a.zip",
        "https://x/a.zip",
        "C:/dl/a.zip",
    )
    .await
    .unwrap();

    update_status(&db, &id, "in_progress", Some(10), Some(100), None, None)
        .await
        .unwrap();
    let row = list_downloads(&db, "game-1").await.unwrap().remove(0);
    assert_eq!(row.status, "in_progress");
    assert_eq!(row.bytes_received, 10);
    assert_eq!(row.bytes_total, Some(100));
    assert!(row.finished_at.is_none());

    update_status(&db, &id, "finished", None, None, None, None)
        .await
        .unwrap();
    let row = list_downloads(&db, "game-1").await.unwrap().remove(0);
    assert_eq!(row.status, "finished");
    assert!(row.finished_at.is_some());
    // COALESCE keeps the earlier progress values.
    assert_eq!(row.bytes_received, 10);
}

#[tokio::test]
async fn cancel_download_marks_stale_record_canceled_and_keeps_the_row() {
    let db = init_test_db().await.pool;
    let id = create_download(
        &db,
        "game-1",
        None,
        "b.zip",
        "https://x/b.zip",
        "C:/dl/b.zip",
    )
    .await
    .unwrap();

    // Nothing is in flight, so the DB path runs.
    cancel_download(&db, &id, None).await.unwrap();

    assert_eq!(status_of(&db, &id).await.as_deref(), Some("canceled"));
}

#[tokio::test]
async fn cancel_download_with_delete_file_drops_row_and_file() {
    let db = init_test_db().await.pool;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("c.zip");
    std::fs::write(&file, b"payload").unwrap();

    let id = create_download(
        &db,
        "game-1",
        None,
        "c.zip",
        "https://x/c.zip",
        &file.to_string_lossy(),
    )
    .await
    .unwrap();

    cancel_download(&db, &id, Some(true)).await.unwrap();

    assert!(!file.exists());
    assert!(list_downloads(&db, "game-1").await.unwrap().is_empty());
}

#[tokio::test]
async fn clear_old_downloads_uses_the_configured_retention_window() {
    let db = init_test_db().await.pool;
    browser::set_setting(&db, "retention_days", "1")
        .await
        .unwrap();

    let stale = create_download(
        &db,
        "game-1",
        None,
        "old.zip",
        "https://x/old.zip",
        "C:/dl/old.zip",
    )
    .await
    .unwrap();
    let fresh = create_download(
        &db,
        "game-1",
        None,
        "new.zip",
        "https://x/new.zip",
        "C:/dl/new.zip",
    )
    .await
    .unwrap();

    // `update_status` always stamps "now", so backdate the stale row directly.
    update_status(&db, &stale, "finished", None, None, None, None)
        .await
        .unwrap();
    update_status(&db, &fresh, "finished", None, None, None, None)
        .await
        .unwrap();
    sqlx::query("UPDATE browser_downloads SET finished_at = '2020-01-01T00:00:00' WHERE id = ?")
        .bind(&stale)
        .execute(&db)
        .await
        .unwrap();

    let removed = clear_old_downloads(&db).await.unwrap();

    assert_eq!(removed, 1);
    assert!(status_of(&db, &stale).await.is_none());
    assert_eq!(status_of(&db, &fresh).await.as_deref(), Some("finished"));
}

#[tokio::test]
async fn download_listing_is_isolated_by_game() {
    let db = init_test_db().await.pool;

    create_download(
        &db,
        "game-1",
        None,
        "one.zip",
        "https://x/one.zip",
        "C:/dl/one.zip",
    )
    .await
    .unwrap();
    create_download(
        &db,
        "game-2",
        None,
        "two.zip",
        "https://x/two.zip",
        "C:/dl/two.zip",
    )
    .await
    .unwrap();

    assert_eq!(list_downloads(&db, "game-1").await.unwrap().len(), 1);
    assert_eq!(list_downloads(&db, "game-2").await.unwrap().len(), 1);
}

#[tokio::test]
async fn rename_and_open_reject_blocked_executable_extensions() {
    let db = init_test_db().await.pool;
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("safe.zip");
    std::fs::write(&zip_path, b"zip").unwrap();
    let zip_id = create_download(
        &db,
        "game-1",
        None,
        "safe.zip",
        "https://x/safe.zip",
        &zip_path.to_string_lossy(),
    )
    .await
    .unwrap();
    update_status(&db, &zip_id, "finished", Some(3), Some(3), None, None)
        .await
        .unwrap();

    assert!(rename_download(&db, &zip_id, "payload.exe").await.is_err());

    let exe_path = dir.path().join("payload.exe");
    std::fs::write(&exe_path, b"mz").unwrap();
    let exe_id = create_download(
        &db,
        "game-1",
        None,
        "payload.exe",
        "https://x/payload.exe",
        &exe_path.to_string_lossy(),
    )
    .await
    .unwrap();
    update_status(&db, &exe_id, "finished", Some(2), Some(2), None, None)
        .await
        .unwrap();

    assert!(open_download_file(&db, &exe_id).await.is_err());
}

#[tokio::test]
async fn list_downloads_flags_missing_files_for_finished_rows_only() {
    let db = init_test_db().await.pool;
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("present.zip");
    std::fs::write(&existing, b"PK\x03\x04ok").unwrap();
    let vanished = dir.path().join("lost.zip");

    let present_id = create_download(
        &db,
        "game-1",
        None,
        "present.zip",
        "https://example.test/present.zip",
        &existing.to_string_lossy(),
    )
    .await
    .unwrap();
    update_status(&db, &present_id, "finished", Some(8), Some(8), None, None)
        .await
        .unwrap();

    let vanished_id = create_download(
        &db,
        "game-1",
        None,
        "lost.zip",
        "https://example.test/lost.zip",
        &vanished.to_string_lossy(),
    )
    .await
    .unwrap();
    update_status(&db, &vanished_id, "finished", Some(8), Some(8), None, None)
        .await
        .unwrap();

    let rows = list_downloads(&db, "game-1").await.unwrap();
    let present = rows.iter().find(|r| r.id == present_id).unwrap();
    let vanished_row = rows.iter().find(|r| r.id == vanished_id).unwrap();
    assert!(!present.file_missing);
    assert!(vanished_row.file_missing);
}

#[test]
fn recognizes_expired_and_token_errors_for_source_refresh() {
    assert!(is_expired_or_token_error(Some("download.link_expired")));
    assert!(is_expired_or_token_error(Some(
        "Download failed: download.access_denied"
    )));
    assert!(is_expired_or_token_error(Some("download.html_challenge")));
    assert!(!is_expired_or_token_error(Some("download.timeout")));
    assert!(!is_expired_or_token_error(None));
}

#[tokio::test]
async fn prune_download_cache_lru_noop_when_unlimited_and_measures_files() {
    let db = init_test_db().await.pool;
    let dir = tempfile::tempdir().unwrap();
    let present = dir.path().join("archive.zip");
    std::fs::write(&present, b"1234567890").unwrap();
    let id = create_download(
        &db,
        "game-1",
        None,
        "archive.zip",
        "https://example.test/archive.zip",
        &present.to_string_lossy(),
    )
    .await
    .unwrap();
    update_status(&db, &id, "finished", Some(10), Some(10), None, None)
        .await
        .unwrap();

    let result = prune_download_cache_lru(&db).await.unwrap();
    assert_eq!(result.deleted_count, 0);
    assert_eq!(result.reclaimed_bytes, 0.0);
    assert_eq!(result.total_bytes_remaining, 10.0);
    assert!(present.exists());
}
