use crate::shared::errors::BrowserError;
use crate::shared::sync::lock;
use futures_util::StreamExt;
use reqwest::StatusCode;
use sqlx::SqlitePool;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::modules::browser::application::browser::browser_service::{
    compute_download_path_with, validate_http_url,
};
use crate::modules::browser::application::browser::download_service;

mod bandwidth;
mod native_bridge;
#[cfg(target_os = "windows")]
mod native_windows;
mod registry;
mod security;
mod segmented;

pub use bandwidth::set_download_bandwidth_limit_bps;
use bandwidth::BANDWIDTH_LIMITER;
pub use native_bridge::{
    attach_native_download_handler, cancel_native_download, confirm_native_download,
    has_native_download, has_native_download_for_label, pause_native_download,
    reject_native_download, resume_native_download,
};
#[cfg(test)]
use registry::{
    apply_pause_transition, cleanup_paused_part_files, download_registry, pending_downloads,
    reserve_download_slot, take_pending_download, ActiveDownload, PendingDownload,
};
pub use registry::{
    are_downloads_suspended, confirm_download, pause_download_if_managed, reject_download,
    reorder_queued_download, request_cancel, request_download_confirmation,
    resume_download_if_managed, set_downloads_suspended, CancelRequest,
};
pub(super) use registry::{
    has_active_download, MAX_CONCURRENT_DOWNLOADS, MAX_PENDING_CONFIRMATIONS, MAX_QUEUED_DOWNLOADS,
    PENDING_CONFIRMATION_TTL,
};
use registry::{
    mark_download_paused, mark_download_ready, register_download, remove_download,
    schedule_downloads, DownloadJob, PauseOutcome,
};
#[cfg(any(target_os = "windows", test))]
pub(super) use security::content_disposition_filename;
pub use security::is_gamebanana_download_url;
pub(super) use security::{
    blocked_download, emit_download_information_failure, ensure_disk_space,
    has_unexpected_content_encoding, is_dangerous_mime_type, is_html_mime_type,
    native_download_risk_level, send_with_validated_redirects,
    validate_downloaded_archive_magic_for,
};
#[cfg(test)]
use security::{
    ensure_disk_space_with, validate_download_hop_url, validate_gamebanana_download_url,
};
use security::{
    http_client, is_transient_download_error, parse_content_range_total, part_file_path,
    persist_part_noclobber, request_failure_code, response_accepts_ranges, response_failure_code,
    sleep_while_active, strong_resume_validator,
};

const MAX_FALLBACK_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// How often the progress event is refreshed mid-transfer.
const PROGRESS_EMIT_INTERVAL_MS: u128 = 100;

/// How often the SQLite progress row is refreshed mid-transfer.
const DB_PROGRESS_UPDATE_INTERVAL_MS: u128 = 1000;

/// Retry policy for transient network/server failures.
const MAX_TRANSIENT_RETRIES: u32 = 3;
const INITIAL_RETRY_BACKOFF_MS: u64 = 1000;

/// Write buffer for the streamed body. Without it every ~8-16 KB reqwest chunk
/// is its own `write` syscall.
const DOWNLOAD_BUFFER_BYTES: usize = 1 << 20;

enum DownloadOutcome {
    Completed {
        bytes_received: u64,
    },
    Paused {
        bytes_received: u64,
        bytes_total: Option<u64>,
    },
    Canceled,
}

/// Spawns an asynchronous download using reqwest.
/// This bypasses Tauri's blocking, sequential `on_download` queue.
pub async fn start_concurrent_download(
    app: AppHandle,
    db: SqlitePool,
    url: String,
    filename: String,
    downloads_root: PathBuf,
    session_id: Option<String>,
    game_id: String,
) -> Result<(), BrowserError> {
    start_concurrent_download_with_provenance(
        app,
        db,
        url,
        filename,
        downloads_root,
        session_id,
        game_id,
        None,
        None,
    )
    .await
    .map(|_| ())
}

fn extract_expected_md5(
    provenance: &download_service::BrowserGameBananaProvenance,
) -> Option<String> {
    let meta_json = provenance.discover_meta_json.as_deref()?;
    let meta =
        serde_json::from_str::<crate::modules::browser::domain::browser::DiscoverDownloadMeta>(
            meta_json,
        )
        .ok()?;
    meta.gb_file_md5
        .as_deref()
        .map(str::trim)
        .filter(|md5| md5.len() == 32 && md5.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

fn extract_expected_file_size(
    provenance: &download_service::BrowserGameBananaProvenance,
) -> Option<u64> {
    let meta_json = provenance.discover_meta_json.as_deref()?;
    let meta =
        serde_json::from_str::<crate::modules::browser::domain::browser::DiscoverDownloadMeta>(
            meta_json,
        )
        .ok()?;
    meta.expected_file_size.filter(|&size| size > 0)
}

fn verify_downloaded_file_md5(path: &Path, expected_md5: &str) -> Result<(), BrowserError> {
    let actual = crate::shared::md5::md5_file_hex(path)?;
    if actual != expected_md5.to_ascii_lowercase() {
        return Err(BrowserError::Download("download.md5_mismatch".to_string()));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn start_concurrent_download_with_provenance(
    app: AppHandle,
    db: SqlitePool,
    url: String,
    filename: String,
    downloads_root: PathBuf,
    session_id: Option<String>,
    game_id: String,
    tab_label: Option<String>,
    provenance: Option<download_service::BrowserGameBananaProvenance>,
) -> Result<String, BrowserError> {
    validate_http_url(&url)?;
    if blocked_download(&filename) {
        return Err(BrowserError::Download(
            "download.blocked_payload".to_string(),
        ));
    }
    let client = http_client()?.clone();

    let download_id = Uuid::new_v4().to_string();
    let expected_md5 = provenance.as_ref().and_then(extract_expected_md5);
    let expected_file_size = provenance.as_ref().and_then(extract_expected_file_size);
    let job = register_download(
        download_id.clone(),
        url,
        filename,
        &downloads_root,
        session_id.as_deref(),
        client,
        app,
        db,
        provenance.is_some(),
        expected_md5,
        expected_file_size,
    )?;

    if let Err(error) = download_service::create_download_with_id_and_provenance(
        &job.db,
        &job.id,
        &game_id,
        session_id.as_deref(),
        &job.filename,
        &job.source_url,
        &job.destination_path,
        job.queue_order,
        tab_label.as_deref(),
        provenance.as_ref(),
    )
    .await
    {
        remove_download(&job.id, false);
        schedule_downloads();
        return Err(error);
    }

    download_service::emit_download_status(
        &job.db,
        &job.app,
        &job.id,
        serde_json::json!({
            "id": job.id,
            "status": "requested",
        }),
    )
    .await;

    mark_download_ready(&job.id);

    Ok(download_id)
}

async fn run_download(job: DownloadJob) {
    let outcome = if job.cancel_flag.load(Ordering::Relaxed) {
        Ok(DownloadOutcome::Canceled)
    } else if job.pause_flag.load(Ordering::Relaxed) {
        let existing = std::fs::metadata(part_file_path(&job.destination, &job.id))
            .map(|meta| meta.len())
            .unwrap_or(0);
        Ok(DownloadOutcome::Paused {
            bytes_received: existing,
            bytes_total: None,
        })
    } else {
        perform_download_with_retry(&job).await
    };

    match outcome {
        Ok(DownloadOutcome::Completed { bytes_received }) => {
            if let Err(error) = download_service::mark_download_finished(
                &job.db,
                &job.app,
                &job.id,
                &job.destination_path,
                bytes_received,
            )
            .await
            {
                log::error!("Failed to persist completed download {}: {error}", job.id);
            } else if job.has_gamebanana_provenance {
                let path = job.destination.clone();
                if let Ok(Some((_, sha256))) = tokio::task::spawn_blocking(move || {
                    download_service::gamebanana_source_signature(&path)
                })
                .await
                {
                    if let Err(error) =
                        download_service::store_gamebanana_content_hash(&job.db, &job.id, &sha256)
                            .await
                    {
                        log::warn!(
                            "Failed to store GameBanana content hash for {}: {error}",
                            job.id
                        );
                    }
                }
            }
        }
        Ok(DownloadOutcome::Paused {
            bytes_received,
            bytes_total,
        }) => {
            if job.cancel_flag.load(Ordering::Relaxed) {
                let part_path = part_file_path(&job.destination, &job.id);
                let _ = std::fs::remove_file(&part_path);
                segmented::cleanup_segment_files(&part_path, segmented::MULTICONN_MAX_SEGMENTS);
                log::info!("Download canceled while pausing: {}", job.filename);
                if let Err(error) = download_service::update_status(
                    &job.db, &job.id, "canceled", None, None, None, None,
                )
                .await
                {
                    log::error!("Failed to persist canceled download {}: {error}", job.id);
                }
                download_service::emit_download_status(
                    &job.db,
                    &job.app,
                    &job.id,
                    serde_json::json!({ "id": job.id, "status": "canceled" }),
                )
                .await;
            } else {
                if let Err(error) = download_service::update_native_status(
                    &job.db,
                    &job.id,
                    "paused",
                    Some(bytes_received as i64),
                    bytes_total.map(|total| total as i64),
                    None,
                    None,
                    true,
                )
                .await
                {
                    log::error!("Failed to persist paused download {}: {error}", job.id);
                }
                let mut payload = serde_json::json!({
                    "id": job.id,
                    "status": "paused",
                    "can_resume": true,
                    "bytes_received": bytes_received,
                });
                if let Some(total) = bytes_total {
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("bytes_total".to_string(), serde_json::json!(total));
                    }
                }
                download_service::emit_download_status(&job.db, &job.app, &job.id, payload).await;
                let paused_id = job.id.clone();
                let paused_filename = job.filename.clone();
                let paused_db = job.db.clone();
                let paused_app = job.app.clone();
                if mark_download_paused(job) == PauseOutcome::Canceled {
                    log::info!("Download canceled while pausing: {paused_filename}");
                    if let Err(error) = download_service::update_status(
                        &paused_db, &paused_id, "canceled", None, None, None, None,
                    )
                    .await
                    {
                        log::error!("Failed to persist canceled download {paused_id}: {error}");
                    }
                    download_service::emit_download_status(
                        &paused_db,
                        &paused_app,
                        &paused_id,
                        serde_json::json!({ "id": paused_id, "status": "canceled" }),
                    )
                    .await;
                }
                return;
            }
        }
        Ok(DownloadOutcome::Canceled) => {
            let part_path = part_file_path(&job.destination, &job.id);
            let _ = std::fs::remove_file(&part_path);
            segmented::cleanup_segment_files(&part_path, segmented::MULTICONN_MAX_SEGMENTS);
            log::info!("Download canceled by user: {}", job.filename);
            if let Err(error) = download_service::update_status(
                &job.db, &job.id, "canceled", None, None, None, None,
            )
            .await
            {
                log::error!("Failed to persist canceled download {}: {error}", job.id);
            }
            download_service::emit_download_status(
                &job.db,
                &job.app,
                &job.id,
                serde_json::json!({ "id": job.id, "status": "canceled" }),
            )
            .await;
        }
        Err(error) => {
            let _ = std::fs::remove_file(part_file_path(&job.destination, &job.id));
            crate::modules::system::api::telemetry::record_background_failure(
                &job.telemetry,
                &crate::shared::errors::AppError::Browser(error.clone()),
            )
            .await;
            log::error!("Concurrent download failed for {}: {error}", job.filename);
            if let Err(status_error) = download_service::update_status(
                &job.db,
                &job.id,
                "failed",
                None,
                None,
                Some(&error.to_string()),
                None,
            )
            .await
            {
                log::error!(
                    "Failed to persist failed download {}: {status_error}",
                    job.id
                );
            }
            download_service::emit_download_status(
                &job.db,
                &job.app,
                &job.id,
                serde_json::json!({
                    "id": job.id,
                    "status": "failed",
                    "error_msg": error.to_string(),
                }),
            )
            .await;
        }
    }

    // Keep source and destination reservations until terminal persistence has
    // completed so a retry cannot overlap this job's terminal state.
    remove_download(&job.id, true);
    schedule_downloads();
}

async fn perform_download_with_retry(job: &DownloadJob) -> Result<DownloadOutcome, BrowserError> {
    let mut attempt = 0u32;
    loop {
        if job.cancel_flag.load(Ordering::Relaxed) {
            return Ok(DownloadOutcome::Canceled);
        }

        match perform_download_attempt(job).await {
            Ok(outcome) => return Ok(outcome),
            Err(error) => {
                let is_transient = matches!(
                    &error,
                    BrowserError::Download(code) if is_transient_download_error(code)
                );
                if !is_transient || attempt >= MAX_TRANSIENT_RETRIES {
                    return Err(error);
                }

                if job.pause_flag.load(Ordering::Relaxed) {
                    let existing = std::fs::metadata(part_file_path(&job.destination, &job.id))
                        .map(|meta| meta.len())
                        .unwrap_or(0);
                    return Ok(DownloadOutcome::Paused {
                        bytes_received: existing,
                        bytes_total: None,
                    });
                }

                let backoff =
                    Duration::from_millis(INITIAL_RETRY_BACKOFF_MS.saturating_mul(1u64 << attempt));
                log::warn!(
                    "Transient download error ({error}) for {}; retrying in {}ms ({}/{})",
                    job.filename,
                    backoff.as_millis(),
                    attempt + 1,
                    MAX_TRANSIENT_RETRIES
                );

                if !sleep_while_active(backoff, &job.cancel_flag, &job.pause_flag).await {
                    if job.cancel_flag.load(Ordering::Relaxed) {
                        return Ok(DownloadOutcome::Canceled);
                    }
                    let existing = std::fs::metadata(part_file_path(&job.destination, &job.id))
                        .map(|meta| meta.len())
                        .unwrap_or(0);
                    return Ok(DownloadOutcome::Paused {
                        bytes_received: existing,
                        bytes_total: None,
                    });
                }

                attempt += 1;
            }
        }
    }
}

async fn perform_download_attempt(job: &DownloadJob) -> Result<DownloadOutcome, BrowserError> {
    let destination_dir = job.destination.parent().ok_or_else(|| {
        BrowserError::Download("download destination has no parent directory".into())
    })?;
    std::fs::create_dir_all(destination_dir).map_err(|error| {
        BrowserError::Download(format!("failed to create download directory: {error}"))
    })?;

    let part_path = part_file_path(&job.destination, &job.id);
    let mut existing_len = std::fs::metadata(&part_path)
        .map(|meta| meta.len())
        .unwrap_or(0);

    let mut initial_headers: Vec<(reqwest::header::HeaderName, String)> = Vec::new();
    if existing_len > 0 {
        initial_headers.push((reqwest::header::RANGE, format!("bytes={existing_len}-")));
        if let Some(validator) = lock(&job.resume_validator).clone() {
            initial_headers.push((reqwest::header::IF_RANGE, validator));
        }
    }

    let mut res = send_with_validated_redirects(
        &job.client,
        &job.source_url,
        &initial_headers,
        job.has_gamebanana_provenance,
    )
    .await?;

    if res.status() == StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 0 {
        let _ = std::fs::remove_file(&part_path);
        existing_len = 0;
        res = send_with_validated_redirects(
            &job.client,
            &job.source_url,
            &[],
            job.has_gamebanana_provenance,
        )
        .await?;
    }

    if !res.status().is_success() {
        return Err(BrowserError::Download(
            response_failure_code(res.status()).to_string(),
        ));
    }

    if has_unexpected_content_encoding(res.headers()) {
        return Err(BrowserError::Download(
            "download.unexpected_encoding".to_string(),
        ));
    }

    validate_http_url(res.url().as_str())?;

    let redirect_filename = res
        .url()
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            urlencoding::decode(segment)
                .map(|decoded| decoded.into_owned())
                .unwrap_or_else(|_| segment.to_string())
        });
    let content_disposition_name = res
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .and_then(content_disposition_filename);
    if redirect_filename
        .as_deref()
        .is_some_and(|name| name.contains('\0') || blocked_download(name))
        || content_disposition_name
            .as_deref()
            .is_some_and(blocked_download)
    {
        return Err(BrowserError::Download(
            "download.blocked_payload".to_string(),
        ));
    }

    let content_type = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    if is_dangerous_mime_type(content_type) {
        return Err(BrowserError::Download(
            "download.blocked_payload".to_string(),
        ));
    }

    let expects_html = job
        .destination
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "html" | "htm"));
    if !expects_html && is_html_mime_type(content_type) {
        return Err(BrowserError::Download(
            "download.html_challenge".to_string(),
        ));
    }

    if let Some(validator) = strong_resume_validator(res.headers()) {
        *lock(&job.resume_validator) = Some(validator);
    }

    let (mut downloaded, total_size, append_mode, can_resume) =
        if res.status() == StatusCode::PARTIAL_CONTENT && existing_len > 0 {
            let content_range = res
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok());
            if let Some(raw_range) = content_range {
                let parsed = segmented::parse_exact_content_range(raw_range);
                if parsed.is_none_or(|(start, _, _)| start != existing_len) {
                    let _ = std::fs::remove_file(&part_path);
                    return Err(BrowserError::Download(
                        "download.range_mismatch".to_string(),
                    ));
                }
            }
            let total = parse_content_range_total(res.headers())
                .or_else(|| res.content_length().map(|len| existing_len + len))
                .unwrap_or(0);
            (existing_len, total, true, true)
        } else {
            let total = res.content_length().or(job.expected_file_size).unwrap_or(0);
            let supports_range = response_accepts_ranges(res.headers()) && total > 0;
            (0, total, false, supports_range)
        };

    if total_size > MAX_FALLBACK_DOWNLOAD_BYTES {
        return Err(BrowserError::Download("download.too_large".to_string()));
    }

    if total_size > 0 {
        let remaining_bytes = total_size.saturating_sub(if append_mode { existing_len } else { 0 });
        ensure_disk_space(&part_path, remaining_bytes)?;
    }

    job.can_resume.store(can_resume, Ordering::Relaxed);

    // Initial progress setup
    let _ = download_service::update_native_status(
        &job.db,
        &job.id,
        "in_progress",
        Some(downloaded as i64),
        Some(total_size as i64),
        None,
        None,
        can_resume,
    )
    .await;

    // The status row is committed before the event so listeners that refetch
    // cannot observe a missing or stale download.
    download_service::emit_download_status(
        &job.db,
        &job.app,
        &job.id,
        serde_json::json!({
            "id": job.id,
            "status": "in_progress",
            "can_resume": can_resume,
            "bytes_received": downloaded,
            "bytes_total": total_size,
        }),
    )
    .await;

    let mut segmented_completed: Option<u64> = None;
    let mut active_res = Some(res);

    let can_fit_segmented =
        total_size > 0 && ensure_disk_space(&part_path, total_size.saturating_mul(2)).is_ok();

    if existing_len == 0
        && !append_mode
        && can_resume
        && total_size >= segmented::MULTICONN_MIN_BYTES
        && can_fit_segmented
    {
        let resolved_url = active_res
            .take()
            .map(|r| r.url().to_string())
            .unwrap_or_else(|| job.source_url.clone());
        let validator = lock(&job.resume_validator).clone();
        match segmented::download_segmented_to_part(
            &job.client,
            &resolved_url,
            &part_path,
            total_size,
            validator,
            job.has_gamebanana_provenance,
            &job.cancel_flag,
            &job.pause_flag,
            &job.app,
            &job.db,
            &job.id,
        )
        .await
        {
            Ok(segmented::SegmentedOutcome::Completed(bytes)) => {
                segmented_completed = Some(bytes);
            }
            Ok(segmented::SegmentedOutcome::Canceled) => {
                return Ok(DownloadOutcome::Canceled);
            }
            Ok(segmented::SegmentedOutcome::Paused(paused_bytes)) => {
                log::info!(
                    "Segmented download {} paused with {} bytes retained",
                    job.id,
                    paused_bytes
                );
                let _ = download_service::update_native_status(
                    &job.db,
                    &job.id,
                    "paused",
                    Some(paused_bytes as i64),
                    Some(total_size as i64),
                    None,
                    None,
                    true,
                )
                .await;
                return Ok(DownloadOutcome::Paused {
                    bytes_received: paused_bytes,
                    bytes_total: Some(total_size),
                });
            }
            Err(seg_err) => {
                if job.cancel_flag.load(Ordering::Relaxed) {
                    return Ok(DownloadOutcome::Canceled);
                }
                if job.pause_flag.load(Ordering::Relaxed) {
                    return Ok(DownloadOutcome::Paused {
                        bytes_received: 0,
                        bytes_total: Some(total_size),
                    });
                }
                let seg_msg = seg_err.to_string();
                if seg_msg.contains("download.blocked_")
                    || seg_msg.contains("download.unexpected_encoding")
                {
                    return Err(seg_err);
                }
                log::warn!(
                    "Segmented download failed for {}; falling back to single stream: {seg_err}",
                    job.id
                );
                let fallback_res = send_with_validated_redirects(
                    &job.client,
                    &resolved_url,
                    &[],
                    job.has_gamebanana_provenance,
                )
                .await?;
                if !fallback_res.status().is_success() {
                    return Err(BrowserError::Download(
                        response_failure_code(fallback_res.status()).to_string(),
                    ));
                }
                if has_unexpected_content_encoding(fallback_res.headers()) {
                    return Err(BrowserError::Download(
                        "download.unexpected_encoding".to_string(),
                    ));
                }
                validate_http_url(fallback_res.url().as_str())?;
                let fb_redirect_name = fallback_res
                    .url()
                    .path_segments()
                    .and_then(|mut segments| segments.next_back())
                    .filter(|segment| !segment.is_empty())
                    .map(|segment| {
                        urlencoding::decode(segment)
                            .map(|decoded| decoded.into_owned())
                            .unwrap_or_else(|_| segment.to_string())
                    });
                let fb_disp_name = fallback_res
                    .headers()
                    .get(reqwest::header::CONTENT_DISPOSITION)
                    .and_then(|value| value.to_str().ok())
                    .and_then(content_disposition_filename);
                if fb_redirect_name
                    .as_deref()
                    .is_some_and(|name| name.contains('\0') || blocked_download(name))
                    || fb_disp_name.as_deref().is_some_and(blocked_download)
                {
                    return Err(BrowserError::Download(
                        "download.blocked_payload".to_string(),
                    ));
                }
                let fb_content_type = fallback_res
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok());
                if is_dangerous_mime_type(fb_content_type) {
                    return Err(BrowserError::Download(
                        "download.blocked_payload".to_string(),
                    ));
                }
                if !expects_html && is_html_mime_type(fb_content_type) {
                    return Err(BrowserError::Download(
                        "download.html_challenge".to_string(),
                    ));
                }
                if let Some(fb_total) = fallback_res.content_length() {
                    if fb_total > MAX_FALLBACK_DOWNLOAD_BYTES {
                        return Err(BrowserError::Download("download.too_large".to_string()));
                    }
                    ensure_disk_space(&part_path, fb_total)?;
                }
                if let Some(validator) = strong_resume_validator(fallback_res.headers()) {
                    *lock(&job.resume_validator) = Some(validator);
                }
                active_res = Some(fallback_res);
            }
        }
    }

    if let Some(bytes) = segmented_completed {
        downloaded = bytes;
    } else {
        let res = active_res.ok_or_else(|| {
            BrowserError::Download("missing download response for single-stream fallback".into())
        })?;
        let raw_file = if append_mode {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
        } else {
            std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&part_path)
        }
        .map_err(|error| BrowserError::Download(format!("failed to open part file: {error}")))?;
        let mut file = std::io::BufWriter::with_capacity(DOWNLOAD_BUFFER_BYTES, raw_file);
        let mut stream = res.bytes_stream();
        let mut last_emit_time = Instant::now();
        let mut last_db_update_time = Instant::now();
        let mut disk_bytes_written = downloaded;

        while let Some(item) = stream.next().await {
            if job.cancel_flag.load(Ordering::Relaxed) {
                drop(file);
                return Ok(DownloadOutcome::Canceled);
            }
            if job.pause_flag.load(Ordering::Relaxed) {
                file.flush()?;
                drop(file);
                return Ok(DownloadOutcome::Paused {
                    bytes_received: downloaded,
                    bytes_total: (total_size > 0).then_some(total_size),
                });
            }

            let chunk = match item {
                Ok(chunk) => chunk,
                Err(error) => {
                    let _ = file.flush();
                    return Err(BrowserError::Download(
                        request_failure_code(&error).to_string(),
                    ));
                }
            };
            if !BANDWIDTH_LIMITER
                .acquire(chunk.len() as u64, &job.cancel_flag, &job.pause_flag)
                .await
            {
                file.flush()?;
                drop(file);
                if job.cancel_flag.load(Ordering::Relaxed) {
                    return Ok(DownloadOutcome::Canceled);
                }
                return Ok(DownloadOutcome::Paused {
                    bytes_received: downloaded,
                    bytes_total: (total_size > 0).then_some(total_size),
                });
            }
            file.write_all(&chunk)?;
            disk_bytes_written += chunk.len() as u64;

            downloaded += chunk.len() as u64;
            if total_size > 0 && downloaded > total_size {
                drop(file);
                return Err(BrowserError::Download("download.size_mismatch".to_string()));
            }
            if downloaded > MAX_FALLBACK_DOWNLOAD_BYTES {
                return Err(BrowserError::Download("download.too_large".to_string()));
            }

            // Throttle IPC emissions to ~10 times per second to keep UI responsive.
            if last_emit_time.elapsed().as_millis() >= PROGRESS_EMIT_INTERVAL_MS {
                let _ = job.app.emit(
                    "browser:download-progress",
                    serde_json::json!({
                        "id": job.id,
                        "bytes_received": downloaded as i64,
                        "bytes_total": total_size as i64,
                        "disk_bytes_written": disk_bytes_written as i64,
                    }),
                );
                last_emit_time = Instant::now();
            }

            // Throttle SQLite progress writes separately to avoid excessive disk syncs.
            if last_db_update_time.elapsed().as_millis() >= DB_PROGRESS_UPDATE_INTERVAL_MS {
                let _ = download_service::update_native_status(
                    &job.db,
                    &job.id,
                    "in_progress",
                    Some(downloaded as i64),
                    Some(total_size as i64),
                    None,
                    None,
                    can_resume,
                )
                .await;
                last_db_update_time = Instant::now();
            }
        }

        // Explicit: `BufWriter`'s drop flush ignores errors, which would truncate
        // the file silently and report the download as complete.
        file.flush()?;
        drop(file);
    }

    if downloaded == 0 {
        let _ = std::fs::remove_file(&part_path);
        return Err(BrowserError::Download("download.empty_file".to_string()));
    }

    if total_size > 0 && downloaded != total_size {
        let _ = std::fs::remove_file(&part_path);
        return Err(BrowserError::Download("download.size_mismatch".to_string()));
    }

    if let Err(error) = validate_downloaded_archive_magic_for(&part_path, &job.destination) {
        let _ = std::fs::remove_file(&part_path);
        return Err(error);
    }

    if let Some(expected_md5) = job.expected_md5.clone() {
        let check_path = part_path.clone();
        let md5_result = tokio::task::spawn_blocking(move || {
            verify_downloaded_file_md5(&check_path, &expected_md5)
        })
        .await
        .map_err(|error| BrowserError::Download(format!("MD5 check failed: {error}")))?;
        if let Err(error) = md5_result {
            let _ = std::fs::remove_file(&part_path);
            return Err(error);
        }
    }

    persist_part_noclobber(&part_path, &job.destination).map_err(|error| {
        BrowserError::Download(format!(
            "failed to finalize download without overwriting an existing file: {error}"
        ))
    })?;

    Ok(DownloadOutcome::Completed {
        bytes_received: downloaded,
    })
}

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use reqwest::header::{HeaderMap, HeaderValue, CONTENT_ENCODING};
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[test]
    fn validates_gamebanana_download_redirect_hosts() {
        assert!(validate_gamebanana_download_url("https://gamebanana.com/dl/123").is_ok());
        assert!(
            validate_gamebanana_download_url("https://files.gamebanana.com/mods/a.zip").is_ok()
        );
        assert!(
            validate_gamebanana_download_url("https://filecache12.gamebanana.com/mods/a.zip")
                .is_ok()
        );
        assert!(
            validate_gamebanana_download_url("http://files.gamebanana.com/mods/a.zip").is_err()
        );
        assert!(validate_gamebanana_download_url("https://evil.example/mods/a.zip").is_err());
        assert!(
            validate_gamebanana_download_url("https://filecache-evil.gamebanana.com/a.zip")
                .is_err()
        );
        assert!(
            validate_gamebanana_download_url("https://user:pass@files.gamebanana.com/a.zip")
                .is_err()
        );
        assert!(
            validate_gamebanana_download_url("https://files.gamebanana.com:8443/a.zip").is_err()
        );
    }

    #[test]
    fn rejects_non_identity_content_encoding() {
        let mut headers = HeaderMap::new();
        assert!(!has_unexpected_content_encoding(&headers));
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("identity"));
        assert!(!has_unexpected_content_encoding(&headers));
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        assert!(has_unexpected_content_encoding(&headers));
    }

    #[test]
    fn blocks_reserved_windows_device_names_and_trailing_dots_or_spaces() {
        for name in [
            "CON",
            "con.zip",
            "PRN.7z",
            "AUX.rar",
            "NUL.zip",
            "CONIN$.zip",
            "COM1.zip",
            "LPT9.zip",
            "LPT¹.zip",
            "mod.zip ",
            "mod.zip.",
        ] {
            assert!(
                super::super::browser_service::is_reserved_windows_filename(name),
                "expected {name} blocked"
            );
        }
        assert!(
            !super::super::browser_service::is_reserved_windows_filename("ayaka_outfit_v2.zip")
        );
        assert!(!super::super::browser_service::is_reserved_windows_filename("console_mod.7z"));
    }

    #[test]
    fn non_gb_redirect_hops_block_ssrf_and_userinfo() {
        for bad in [
            "http://127.0.0.1/mod.zip",
            "http://169.254.169.254/latest/meta-data",
            "https://localhost/mod.zip",
            "https://router.local/mod.zip",
            "https://user:pass@cdn.example.com/mod.zip",
            "https://[::1]/mod.zip",
        ] {
            assert!(
                validate_download_hop_url(bad, false).is_err(),
                "expected blocked hop for {bad}"
            );
        }
        assert!(validate_download_hop_url("https://cdn.example.com/mod.zip", false).is_ok());
    }

    #[test]
    fn disk_space_guard_allows_unmeasurable_and_blocks_insufficient_volumes() {
        let margin = 16 * 1024 * 1024;
        assert!(ensure_disk_space_with(None, 500 * 1024 * 1024, margin).is_ok());
        assert!(ensure_disk_space_with(Some(100 * 1024 * 1024), 50 * 1024 * 1024, margin).is_ok());
        assert!(ensure_disk_space_with(Some(20 * 1024 * 1024), 10 * 1024 * 1024, margin).is_err());
    }

    #[test]
    fn bandwidth_limiter_resets_debt_on_limit_change_and_resume() {
        let limiter = bandwidth::BandwidthLimiter::new();
        limiter.set_limit_bps(1000);
        assert_eq!(limiter.reserve_wait(1500), Duration::from_millis(500));
        limiter.set_limit_bps(2000);
        assert_eq!(limiter.reserve_wait(1000), Duration::ZERO);
        limiter.reset();
        assert_eq!(limiter.reserve_wait(1500), Duration::ZERO);
    }

    #[test]
    fn global_suspend_preserves_manual_pause_state() {
        let id_manual = "manual-pause-test-job";
        let id_global = "global-pause-test-job";
        {
            let mut registry = lock(download_registry());
            registry.global_suspended = false;
            for (id, paused) in [(id_manual, true), (id_global, false)] {
                registry.downloads.insert(
                    id.to_string(),
                    ActiveDownload {
                        cancel_flag: Arc::new(AtomicBool::new(false)),
                        pause_flag: Arc::new(AtomicBool::new(paused)),
                        can_resume: Arc::new(AtomicBool::new(true)),
                        started: Arc::new(AtomicBool::new(!paused)),
                        paused,
                        suspended_by_global: false,
                        pending_resume: false,
                        paused_job: None,
                        source_url: format!("https://example.com/{id}.zip"),
                        destination: PathBuf::from(format!("C:/tmp/{id}.zip")),
                        ready: true,
                    },
                );
            }
        }

        assert!(set_downloads_suspended(true));
        {
            let registry = lock(download_registry());
            assert!(!registry.downloads[id_manual].suspended_by_global);
            assert!(registry.downloads[id_global].suspended_by_global);
            assert!(registry.downloads[id_global]
                .pause_flag
                .load(Ordering::Relaxed));
        }

        assert!(!set_downloads_suspended(false));
        {
            let mut registry = lock(download_registry());
            assert!(registry.downloads[id_manual].paused);
            assert!(
                !registry.downloads[id_global].suspended_by_global
                    || registry.downloads[id_global].pending_resume
            );
            registry.downloads.remove(id_manual);
            registry.downloads.remove(id_global);
        }
    }
}

#[cfg(test)]
mod tests;
