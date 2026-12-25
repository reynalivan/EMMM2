use super::{delete_download, update_status, BrowserGameBananaProvenance};
use crate::modules::browser::adapters::sqlite::browser;
use crate::modules::browser::application::browser::{browser_service, download_handler};
use crate::shared::errors::BrowserError;
use sqlx::SqlitePool;
use std::path::Path;
use tauri::{AppHandle, Emitter, Manager};

pub async fn cancel_download(
    db: &SqlitePool,
    download_id: &str,
    delete_file: Option<bool>,
) -> Result<(), BrowserError> {
    let _ = cancel_download_if_non_terminal(db, download_id, delete_file).await?;
    Ok(())
}

async fn cancel_download_if_non_terminal(
    db: &SqlitePool,
    download_id: &str,
    delete_file: Option<bool>,
) -> Result<bool, BrowserError> {
    if download_handler::request_cancel(download_id).is_some() {
        return Ok(true);
    }

    if !browser::cancel_non_terminal_status(db, download_id).await? {
        return Ok(false);
    }
    if delete_file.unwrap_or(false) {
        delete_download(db, download_id, true).await?;
    }
    Ok(true)
}

/// Cancel a download and immediately notify the UI if it was still queued.
/// Active transfers report their terminal state from the worker after partial
/// file cleanup has completed.
pub async fn cancel_download_with_feedback(
    db: &SqlitePool,
    app: &AppHandle,
    download_id: &str,
    delete_file: Option<bool>,
) -> Result<(), BrowserError> {
    if download_handler::cancel_native_download(app, download_id).await? {
        return Ok(());
    }
    match download_handler::request_cancel(download_id) {
        Some(download_handler::CancelRequest::InProgress) => Ok(()),
        Some(download_handler::CancelRequest::Queued) => {
            let meta = browser::get_download_event_meta(db, download_id)
                .await
                .ok()
                .flatten();
            update_status(db, download_id, "canceled", None, None, None, None).await?;
            if delete_file.unwrap_or(false) {
                delete_download(db, download_id, true).await?;
            }
            let mut payload = serde_json::json!({ "id": download_id, "status": "canceled" });
            if let Some(meta) = meta.as_ref() {
                attach_download_event_meta(&mut payload, meta);
            }
            let _ = app.emit("browser:download-status", payload);
            Ok(())
        }
        None => {
            let meta = browser::get_download_event_meta(db, download_id)
                .await
                .ok()
                .flatten();
            if cancel_download_if_non_terminal(db, download_id, delete_file).await? {
                let mut payload = serde_json::json!({ "id": download_id, "status": "canceled" });
                if let Some(meta) = meta.as_ref() {
                    attach_download_event_meta(&mut payload, meta);
                }
                let _ = app.emit("browser:download-status", payload);
            }
            Ok(())
        }
    }
}

pub async fn pause_download(app: &AppHandle, download_id: &str) -> Result<(), BrowserError> {
    if download_handler::pause_download_if_managed(download_id)? {
        return Ok(());
    }
    download_handler::pause_native_download(app, download_id).await
}

pub async fn resume_download(app: &AppHandle, download_id: &str) -> Result<(), BrowserError> {
    if download_handler::resume_download_if_managed(download_id) {
        return Ok(());
    }
    download_handler::resume_native_download(app, download_id).await
}

pub(super) fn is_expired_or_token_error(error_msg: Option<&str>) -> bool {
    let Some(raw) = error_msg else {
        return false;
    };
    let normalized = raw
        .trim()
        .strip_prefix("Download failed:")
        .unwrap_or(raw)
        .trim();
    matches!(
        normalized,
        "download.link_expired" | "download.access_denied" | "download.html_challenge"
    )
}

/// Reload the tab that issued a non-resumable native download. Many mod hosts
/// use short-lived signed URLs, so this lets the page produce a fresh link.
pub async fn refresh_download_link(
    db: &SqlitePool,
    app: AppHandle,
    download_id: &str,
) -> Result<(), BrowserError> {
    let row = browser::get_retryable_download(db, download_id)
        .await?
        .ok_or_else(|| {
            BrowserError::Download("Only failed or canceled downloads can be refreshed".into())
        })?;
    let label = row.tab_label.ok_or_else(|| {
        BrowserError::Download("The source tab is no longer available for refresh".into())
    })?;
    browser_service::reload_tab(app, &label).await
}

/// Open the saved origin page (or source URL fallback) in a fresh Discover tab.
pub async fn open_download_source(
    db: &SqlitePool,
    app: AppHandle,
    download_id: &str,
) -> Result<String, BrowserError> {
    let row = browser::get_retryable_download(db, download_id)
        .await?
        .ok_or_else(|| {
            BrowserError::Download("Only retryable downloads can reopen their source".into())
        })?;
    let target_url = row
        .origin_page_url
        .filter(|url| !url.trim().is_empty())
        .or(row.source_url)
        .ok_or_else(|| BrowserError::Download("The original download URL is unavailable".into()))?;
    browser_service::open_tab(app, db.clone(), target_url, row.session_id).await
}

/// Request confirmation for re-downloading a failed, canceled, or missing-file item.
/// Expired/token-blocked links refresh the live source tab or reopen the origin page
/// instead of blindly repeating a dead signed URL.
pub async fn retry_download(
    db: &SqlitePool,
    app: &AppHandle,
    download_id: &str,
) -> Result<(), BrowserError> {
    let row = browser::get_retryable_download(db, download_id)
        .await?
        .ok_or_else(|| {
            BrowserError::Download(
                "Only failed, canceled, or missing downloads can be retried".into(),
            )
        })?;
    if row.status == "finished" {
        let missing = row
            .file_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .is_some_and(|path| !Path::new(path).is_file());
        if !missing {
            return Err(BrowserError::Download(
                "This download file is still present on disk".into(),
            ));
        }
    }

    if is_expired_or_token_error(row.error_msg.as_deref()) {
        let target_url = row
            .origin_page_url
            .as_deref()
            .filter(|url| !url.trim().is_empty())
            .map(str::to_string)
            .or_else(|| row.source_url.clone());
        if let Some(label) = row
            .tab_label
            .as_deref()
            .filter(|l| app.get_webview(l).is_some())
        {
            browser_service::reload_tab(app.clone(), label).await?;
            let _ = app.emit(
                "browser:download-source-refresh-requested",
                serde_json::json!({
                    "id": download_id,
                    "game_id": row.game_id,
                    "filename": row.filename,
                    "mode": "reloaded",
                    "tab_label": label,
                    "url": target_url,
                }),
            );
            return Ok(());
        }
        if let Some(page_url) = target_url {
            let opened_label = browser_service::open_tab(
                app.clone(),
                db.clone(),
                page_url.clone(),
                row.session_id,
            )
            .await?;
            let _ = app.emit(
                "browser:download-source-refresh-requested",
                serde_json::json!({
                    "id": download_id,
                    "game_id": row.game_id,
                    "filename": row.filename,
                    "mode": "opened_source",
                    "tab_label": opened_label,
                    "url": page_url,
                }),
            );
            return Ok(());
        }
    }

    let source_url = row
        .source_url
        .ok_or_else(|| BrowserError::Download("The original download URL is unavailable".into()))?;
    let downloads_root = browser_service::get_downloads_root_for_game(app, db, &row.game_id).await;

    if let (Some(origin_page_url), Some(item_type), Some(item_id)) = (
        row.origin_page_url,
        row.gamebanana_item_type,
        row.gamebanana_item_id,
    ) {
        if item_id > 0 {
            let provenance = BrowserGameBananaProvenance {
                origin_page_url,
                item_type,
                item_id: item_id as u64,
                discover_meta_json: row.discover_meta_json,
            };
            download_handler::start_concurrent_download_with_provenance(
                app.clone(),
                db.clone(),
                source_url,
                row.filename,
                downloads_root,
                row.session_id,
                row.game_id,
                row.tab_label,
                Some(provenance),
            )
            .await?;
            return Ok(());
        }
    }

    download_handler::request_download_confirmation(
        app,
        row.game_id,
        source_url,
        row.filename,
        downloads_root,
        row.session_id,
    )
    .await
}

/// Mark finished downloads matching finalized Mod Inbox source paths as `imported`.
pub async fn mark_downloads_imported_by_source_paths(
    db: &SqlitePool,
    app: Option<&AppHandle>,
    source_paths: &[String],
) -> Result<usize, BrowserError> {
    if source_paths.is_empty() {
        return Ok(0);
    }
    let updated = browser::mark_downloaded_sources_imported(db, source_paths).await?;
    if let Some(app) = app {
        for (id, _game_id) in &updated {
            emit_download_status(
                db,
                app,
                id,
                serde_json::json!({
                    "id": id,
                    "status": "imported",
                }),
            )
            .await;
        }
    }
    Ok(updated.len())
}

/// Summary returned after pruning completed download archives under the GiB cap.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct DownloadCachePruneResult {
    pub deleted_count: u32,
    pub reclaimed_bytes: f64,
    pub total_bytes_remaining: f64,
}

/// Remove old downloads that exceed the retention period.
pub async fn clear_old_downloads(db: &SqlitePool) -> Result<u64, BrowserError> {
    let retention = browser_service::get_retention_days(db).await?;

    Ok(browser::delete_older_than(db, retention).await?)
}

async fn delete_download_rows_batch(db: &SqlitePool, ids: &[String]) -> Result<(), sqlx::Error> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    for chunk in ids.chunks(200) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("DELETE FROM browser_downloads WHERE id IN ({placeholders})");
        let mut query = sqlx::query(&sql);
        for id in chunk {
            query = query.bind(id);
        }
        query.execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Delete oldest completed download files until total size fits under `max_cache_size_gb` (no-op when `0`).
pub async fn prune_download_cache_lru(
    db: &SqlitePool,
) -> Result<DownloadCachePruneResult, BrowserError> {
    let max_gb = browser_service::get_max_cache_size_gb(db).await?;
    let candidates = browser::list_prunable_downloads_oldest_first(db).await?;
    let candidates: Vec<_> = candidates
        .into_iter()
        .filter(|row| !download_handler::has_active_download(&row.id))
        .collect();
    let (removed_entries, total_bytes_before_prune) = tokio::task::spawn_blocking(move || {
        let measured: Vec<(String, std::path::PathBuf, u64)> = candidates
            .into_iter()
            .filter_map(|row| {
                let path = std::path::PathBuf::from(&row.file_path);
                let meta = std::fs::symlink_metadata(&path).ok()?;
                if crate::platform::fs::file_utils::is_reparse_or_symlink(&meta) || !meta.is_file()
                {
                    return None;
                }
                Some((row.id, path, meta.len()))
            })
            .collect();

        let total_bytes: u64 = measured.iter().map(|(_, _, size)| *size).sum();
        if max_gb == 0 {
            return (Vec::new(), total_bytes);
        }

        let limit_bytes = u64::from(max_gb).saturating_mul(1024 * 1024 * 1024);
        let mut remaining = total_bytes;
        let mut removed = Vec::new();

        for (id, path, size) in measured {
            if remaining <= limit_bytes {
                break;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    remaining = remaining.saturating_sub(size);
                    removed.push((id, size));
                }
                Err(err) => {
                    log::warn!(
                        "prune_download_cache_lru: failed to remove {}: {err}",
                        path.display()
                    );
                }
            }
        }

        (removed, total_bytes)
    })
    .await
    .map_err(|err| BrowserError::Download(format!("Cache prune worker failed: {err}")))?;

    let deleted_count = u32::try_from(removed_entries.len()).unwrap_or(u32::MAX);
    let reclaimed_bytes: u64 = removed_entries.iter().map(|(_, size)| *size).sum();
    let total_bytes_remaining = total_bytes_before_prune.saturating_sub(reclaimed_bytes);

    if !removed_entries.is_empty() {
        let removed_ids: Vec<String> = removed_entries.into_iter().map(|(id, _)| id).collect();
        if let Err(err) = delete_download_rows_batch(db, &removed_ids).await {
            log::warn!(
                "prune_download_cache_lru: unlinked {deleted_count} file(s) ({reclaimed_bytes} bytes) but failed to delete DB rows: {err}"
            );
        }
    }

    Ok(DownloadCachePruneResult {
        deleted_count,
        reclaimed_bytes: reclaimed_bytes as f64,
        total_bytes_remaining: total_bytes_remaining as f64,
    })
}

/// Persist one worker's terminal state by the id assigned at queue admission.
/// This deliberately never searches by URL: retrying an identical URL must not
/// let the older worker update the newer row.
pub async fn mark_download_finished(
    db: &SqlitePool,
    app: &AppHandle,
    download_id: &str,
    file_path: &str,
    bytes_received: u64,
) -> Result<(), BrowserError> {
    complete_download_record(db, download_id, file_path, bytes_received).await?;

    emit_download_status(
        db,
        app,
        download_id,
        serde_json::json!({
            "id": download_id,
            "status": "finished",
            "file_path": file_path,
            "bytes_received": bytes_received,
            "bytes_total": bytes_received,
        }),
    )
    .await;

    Ok(())
}

fn attach_download_event_meta(payload: &mut serde_json::Value, meta: &browser::DownloadEventMeta) {
    if let Some(obj) = payload.as_object_mut() {
        obj.entry("game_id")
            .or_insert_with(|| serde_json::json!(meta.game_id));
        obj.entry("filename")
            .or_insert_with(|| serde_json::json!(meta.filename));
    }
}

pub async fn emit_download_status(
    db: &SqlitePool,
    app: &AppHandle,
    download_id: &str,
    mut payload: serde_json::Value,
) {
    if let Ok(Some(meta)) = browser::get_download_event_meta(db, download_id).await {
        attach_download_event_meta(&mut payload, &meta);
    }
    let _ = app.emit("browser:download-status", payload);
}

pub(super) async fn complete_download_record(
    db: &SqlitePool,
    download_id: &str,
    file_path: &str,
    bytes_received: u64,
) -> Result<(), BrowserError> {
    let bytes_received = i64::try_from(bytes_received).map_err(|_| {
        BrowserError::Download("Download byte count exceeds supported range".into())
    })?;
    update_status(
        db,
        download_id,
        "finished",
        Some(bytes_received),
        Some(bytes_received),
        None,
        Some(file_path),
    )
    .await
}
