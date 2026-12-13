use crate::shared::errors::BrowserError;
use chrono::Utc;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::modules::browser::adapters::sqlite::browser;
use crate::modules::browser::application::browser::{browser_service, download_handler};

/// DTO for the frontend download list. Defined in `repo::browser`; re-exported
/// so existing `download_service::BrowserDownloadDto` users keep compiling.
pub use crate::modules::browser::domain::browser::BrowserDownloadDto;
pub use crate::modules::browser::domain::browser::BrowserGameBananaProvenance;

const MAX_GAMEBANANA_PROVENANCE_HASH_BYTES: u64 = 128 * 1024 * 1024;
pub(super) const NATIVE_DOWNLOAD_TEMP_PREFIX: &str = ".emmm-native-download-";
const WINDOWS_RESERVED_FILENAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn now_stamp() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Return a bounded signature for a completed GameBanana archive.
///
/// Large files are intentionally skipped: absence of enrichment is safer than
/// holding up an import just to establish optional remote provenance.
pub(crate) fn gamebanana_source_signature(path: &Path) -> Option<(i64, String)> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_GAMEBANANA_PROVENANCE_HASH_BYTES {
        return None;
    }
    let size_bytes = i64::try_from(metadata.len()).ok()?;
    let mut reader = BufReader::new(File::open(path).ok()?);
    let mut buffer = [0_u8; 64 * 1024];
    let mut hasher = Sha256::new();
    loop {
        let bytes_read = reader.read(&mut buffer).ok()?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }
    Some((size_bytes, format!("{:x}", hasher.finalize())))
}

/// Insert a new `requested` download record.
pub async fn create_download(
    db: &SqlitePool,
    game_id: &str,
    session_id: Option<&str>,
    filename: &str,
    source_url: &str,
    file_path: &str,
) -> Result<String, BrowserError> {
    let id = Uuid::new_v4().to_string();
    create_download_with_id(
        db, &id, game_id, session_id, filename, source_url, file_path, 0, None,
    )
    .await?;
    Ok(id)
}

/// Insert a new `requested` row with an id reserved by the queue registry.
/// Reserving first makes queue limits and duplicate URL checks atomic in memory.
#[allow(clippy::too_many_arguments)]
pub async fn create_download_with_id(
    db: &SqlitePool,
    id: &str,
    game_id: &str,
    session_id: Option<&str>,
    filename: &str,
    source_url: &str,
    file_path: &str,
    queue_order: i64,
    tab_label: Option<&str>,
) -> Result<(), BrowserError> {
    create_download_with_id_and_provenance(
        db,
        id,
        game_id,
        session_id,
        filename,
        source_url,
        file_path,
        queue_order,
        tab_label,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create_download_with_id_and_provenance(
    db: &SqlitePool,
    id: &str,
    game_id: &str,
    session_id: Option<&str>,
    filename: &str,
    source_url: &str,
    file_path: &str,
    queue_order: i64,
    tab_label: Option<&str>,
    provenance: Option<&BrowserGameBananaProvenance>,
) -> Result<(), BrowserError> {
    let now = now_stamp();

    browser::insert_download(
        db,
        browser::NewDownloadRow {
            id,
            game_id,
            session_id,
            filename,
            source_url,
            file_path,
            queue_order,
            started_at: &now,
            tab_label,
            origin_page_url: provenance.map(|value| value.origin_page_url.as_str()),
            gamebanana_item_type: provenance.map(|value| value.item_type.as_str()),
            gamebanana_item_id: provenance.map(|value| value.item_id),
        },
    )
    .await?;

    Ok(())
}

pub async fn gamebanana_provenance_for_source_path(
    db: &SqlitePool,
    game_id: &str,
    source_path: &str,
) -> Result<Option<BrowserGameBananaProvenance>, BrowserError> {
    let path = std::path::PathBuf::from(source_path);
    let Some((source_size_bytes, source_sha256)) =
        tokio::task::spawn_blocking(move || gamebanana_source_signature(&path))
            .await
            .ok()
            .flatten()
    else {
        return Ok(None);
    };
    Ok(browser::find_gamebanana_provenance_for_source_path(
        db,
        game_id,
        source_path,
        source_size_bytes,
        &source_sha256,
    )
    .await?)
}

pub async fn store_gamebanana_content_hash(
    db: &SqlitePool,
    download_id: &str,
    content_sha256: &str,
) -> Result<(), BrowserError> {
    browser::store_gamebanana_content_hash(db, download_id, content_sha256).await?;
    Ok(())
}

/// Update download status + optional progress fields.
pub async fn update_status(
    db: &SqlitePool,
    download_id: &str,
    status: &str,
    bytes_received: Option<i64>,
    bytes_total: Option<i64>,
    error_msg: Option<&str>,
    file_path: Option<&str>,
) -> Result<(), BrowserError> {
    let finished_at = matches!(status, "finished" | "failed" | "canceled").then(now_stamp);

    browser::update_status(
        db,
        download_id,
        status,
        bytes_received,
        bytes_total,
        error_msg,
        file_path,
        finished_at,
    )
    .await?;
    Ok(())
}

/// Update state for a live WebView2 download. `can_resume` is only meaningful
/// while the originating WebView remains alive.
#[allow(clippy::too_many_arguments)]
pub async fn update_native_status(
    db: &SqlitePool,
    download_id: &str,
    status: &str,
    bytes_received: Option<i64>,
    bytes_total: Option<i64>,
    error_msg: Option<&str>,
    file_path: Option<&str>,
    can_resume: bool,
) -> Result<bool, BrowserError> {
    let finished_at = matches!(status, "finished" | "failed" | "canceled").then(now_stamp);
    Ok(browser::update_native_status(
        db,
        download_id,
        status,
        bytes_received,
        bytes_total,
        error_msg,
        file_path,
        can_resume,
        finished_at,
    )
    .await?)
}

/// List all downloads ordered by most recent first.
pub async fn list_downloads(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<BrowserDownloadDto>, BrowserError> {
    Ok(browser::list_downloads(db, game_id).await?)
}

/// Delete a download record and optionally the file on disk.
pub async fn delete_download(
    db: &SqlitePool,
    download_id: &str,
    delete_file: bool,
) -> Result<(), BrowserError> {
    ensure_download_released(download_id)?;
    if delete_file {
        let path = verified_download_file_path(db, download_id).await?;

        if let Some(p) = path {
            crate::platform::fs::recycle_bin::move_path_to_recycle_bin(std::path::Path::new(&p))
                .map_err(|error| BrowserError::Io(error.to_string()))?;
        }
    }

    Ok(browser::delete_download(db, download_id).await?)
}

/// Rename a downloaded file and keep the browser history in sync with it.
pub async fn rename_download(
    db: &SqlitePool,
    download_id: &str,
    requested_filename: &str,
) -> Result<(), BrowserError> {
    ensure_download_released(download_id)?;
    let filename = validate_download_filename(requested_filename)?;
    if crate::shared::payload_security::blocked_mod_payload_extension(Path::new(filename)).is_some()
    {
        return Err(BrowserError::Download(
            "Executable and script files are not allowed".into(),
        ));
    }
    let old_path = verified_download_file_path(db, download_id)
        .await?
        .map(PathBuf::from)
        .ok_or_else(|| BrowserError::Download("This download has no local file".into()))?;

    if !old_path.is_file() {
        return Err(BrowserError::Download(format!(
            "The downloaded file is no longer available: {}",
            old_path.display()
        )));
    }

    let parent = old_path.parent().ok_or_else(|| {
        BrowserError::Download("The downloaded file has no valid parent folder".into())
    })?;
    let new_path = parent.join(filename);
    if new_path != old_path && new_path.exists() {
        return Err(BrowserError::Download(format!(
            "A file named '{}' already exists",
            filename
        )));
    }

    let renamed = new_path != old_path;
    if renamed {
        crate::platform::fs::rename::rename_no_replace(&old_path, &new_path)?;
    }

    let new_path_string = new_path.to_string_lossy().into_owned();
    let metadata_updated =
        browser::update_file_metadata(db, download_id, filename, &new_path_string).await;
    match metadata_updated {
        Ok(true) => Ok(()),
        Ok(false) => {
            if renamed {
                rollback_download_rename(&new_path, &old_path)?;
            }
            Err(BrowserError::Download(
                "This download no longer exists".into(),
            ))
        }
        Err(error) => {
            if renamed {
                rollback_download_rename(&new_path, &old_path).map_err(|rollback_error| {
                    BrowserError::Io(format!(
                        "Could not save the renamed download and could not restore the original file: {rollback_error}"
                    ))
                })?;
            }
            Err(error.into())
        }
    }
}

/// Open a downloaded file with the Windows file association.
pub async fn open_download_file(db: &SqlitePool, download_id: &str) -> Result<(), BrowserError> {
    let path = existing_download_path(db, download_id).await?;
    if crate::shared::payload_security::blocked_mod_payload_extension(&path).is_some()
        || !crate::shared::payload_security::is_safe_open_download_extension(&path)
    {
        return Err(BrowserError::Download(
            "Only safe archive, image, or text files can be opened directly".into(),
        ));
    }
    crate::platform::process::open_path(&path).map_err(|error| BrowserError::Io(error.to_string()))
}

/// Reveal a downloaded file in the Windows file manager.
pub async fn open_download_location(
    db: &SqlitePool,
    download_id: &str,
) -> Result<(), BrowserError> {
    let path = existing_download_path(db, download_id).await?;
    crate::platform::process::reveal_in_file_manager(&path)
        .map_err(|error| BrowserError::Io(error.to_string()))
}

fn ensure_download_released(id: &str) -> Result<(), BrowserError> {
    if download_handler::has_active_download(id) {
        return Err(BrowserError::Download("Cancel the live or resumable download before changing its file or removing its history".into()));
    }
    Ok(())
}

fn validate_download_filename(requested_filename: &str) -> Result<&str, BrowserError> {
    let filename = requested_filename.trim();
    if filename.is_empty() || filename == "." || filename == ".." {
        return Err(BrowserError::Download("File name must not be empty".into()));
    }
    if filename
        .chars()
        .any(|character| character.is_control() || "<>:\"/\\|?*".contains(character))
        || filename.ends_with('.')
        || filename.ends_with(' ')
    {
        return Err(BrowserError::Download(
            "File name contains characters that are not allowed on Windows".into(),
        ));
    }

    let stem = filename.split('.').next().unwrap_or(filename);
    if WINDOWS_RESERVED_FILENAMES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(stem))
    {
        return Err(BrowserError::Download(
            "File name is reserved by Windows".into(),
        ));
    }

    Ok(filename)
}

async fn existing_download_path(
    db: &SqlitePool,
    download_id: &str,
) -> Result<PathBuf, BrowserError> {
    let path = verified_download_file_path(db, download_id)
        .await?
        .map(PathBuf::from)
        .ok_or_else(|| BrowserError::Download("This download has no local file".into()))?;
    if !path.is_file() {
        return Err(BrowserError::Download(format!(
            "The downloaded file is no longer available: {}",
            path.display()
        )));
    }
    Ok(path)
}

async fn verified_download_file_path(
    db: &SqlitePool,
    id: &str,
) -> Result<Option<String>, BrowserError> {
    let Some(record) = browser::get_file_state(db, id).await? else {
        return Ok(None);
    };
    let is_staging = record.file_path.as_deref().is_some_and(|path| {
        Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(NATIVE_DOWNLOAD_TEMP_PREFIX))
    });
    if record.tab_label.is_some()
        && is_staging
        && !matches!(record.status.as_str(), "finished" | "imported")
    {
        return Err(BrowserError::Download("Native partial payload is not verified; retry or remove history without deleting its file".into()));
    }
    Ok(record.file_path)
}

fn rollback_download_rename(new_path: &Path, old_path: &Path) -> Result<(), std::io::Error> {
    if new_path.exists() {
        crate::platform::fs::rename::rename_no_replace(new_path, old_path)?;
    }
    Ok(())
}

/// Cancel a download: abort the in-flight transfer when one is running,
/// otherwise mark the stale record `canceled` (and optionally drop the file).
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
    download_handler::pause_native_download(app, download_id).await
}

pub async fn resume_download(app: &AppHandle, download_id: &str) -> Result<(), BrowserError> {
    download_handler::resume_native_download(app, download_id).await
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

/// Open the saved source URL in a fresh Discover tab when a server does not
/// support resuming the original download operation.
pub async fn open_download_source(
    db: &SqlitePool,
    app: AppHandle,
    download_id: &str,
) -> Result<String, BrowserError> {
    let row = browser::get_retryable_download(db, download_id)
        .await?
        .ok_or_else(|| {
            BrowserError::Download("Only failed or canceled downloads can be reopened".into())
        })?;
    let source_url = row
        .source_url
        .ok_or_else(|| BrowserError::Download("The original download URL is unavailable".into()))?;
    browser_service::open_tab(app, db.clone(), source_url, row.session_id).await
}

/// Request confirmation for re-downloading a failed or canceled item. A retry
/// remains subject to the same explicit user approval as a fresh browser link.
pub async fn retry_download(
    db: &SqlitePool,
    app: &AppHandle,
    download_id: &str,
) -> Result<(), BrowserError> {
    let row = browser::get_retryable_download(db, download_id)
        .await?
        .ok_or_else(|| {
            BrowserError::Download("Only failed or canceled downloads can be retried".into())
        })?;
    let source_url = row
        .source_url
        .ok_or_else(|| BrowserError::Download("The original download URL is unavailable".into()))?;
    let downloads_root = browser_service::get_downloads_root_for_game(app, db, &row.game_id).await;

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

/// Remove old downloads that exceed the retention period.
pub async fn clear_old_downloads(db: &SqlitePool) -> Result<u64, BrowserError> {
    let retention = browser_service::get_retention_days(db).await?;

    Ok(browser::delete_older_than(db, retention).await?)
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

async fn complete_download_record(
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

#[cfg(test)]
#[path = "tests/download_service_tests.rs"]
mod tests;
