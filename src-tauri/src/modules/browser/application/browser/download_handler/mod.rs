use crate::shared::errors::BrowserError;
use crate::shared::sync::lock;
use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::modules::browser::application::browser::browser_service::{
    compute_download_path, compute_download_path_with, validate_http_url,
};
use crate::modules::browser::application::browser::download_service;

/// Accepted downloads and their FIFO scheduler state. A job joins this registry
/// before its row is persisted, but cannot start until persistence marks it ready.
static DOWNLOAD_REGISTRY: OnceLock<Mutex<DownloadRegistry>> = OnceLock::new();

/// Download requests awaiting a user decision. They are deliberately transient:
/// rejecting one must not create a database row or a file on disk.
static PENDING_DOWNLOADS: OnceLock<Mutex<HashMap<String, PendingDownload>>> = OnceLock::new();

static NEXT_QUEUE_ORDER: AtomicU64 = AtomicU64::new(1);

/// Max concurrent transfers.
pub(super) const MAX_CONCURRENT_DOWNLOADS: usize = 5;

/// Maximum accepted jobs waiting for a transfer slot, in addition to active
/// transfers. This bounds memory, sockets waiting on the semaphore, and the
/// number of files a mistaken multi-click can schedule.
pub(super) const MAX_QUEUED_DOWNLOADS: usize = 20;

/// Bound confirmations too: a hostile page must not consume memory or make an
/// arbitrarily long modal queue before the user makes a choice.
pub(super) const MAX_PENDING_CONFIRMATIONS: usize = 20;

/// A confirmation is only valid while the browser page remains in the same
/// short-lived interaction. Expired confirmations cannot later start a stale URL.
pub(super) const PENDING_CONFIRMATION_TTL: Duration = Duration::from_secs(5 * 60);

/// Give the renderer a short, perceptible turn to present the preparation
/// state before the approval dialog replaces it. This does not start a
/// transfer or make an additional network request.
const DOWNLOAD_INFORMATION_DISPLAY_DURATION: Duration = Duration::from_millis(150);

/// Bound a dead connection and a stalled read without limiting the overall
/// duration of a large file that is still streaming data.
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_FALLBACK_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// How often the progress event and DB row are refreshed mid-transfer.
const PROGRESS_EMIT_INTERVAL_MS: u128 = 100;

/// Write buffer for the streamed body. Without it every ~8-16 KB reqwest chunk
/// is its own `write` syscall.
const DOWNLOAD_BUFFER_BYTES: usize = 1 << 20;

/// Reused across downloads so the connection pool and TLS config survive a
/// multi-select from one host.
static HTTP_CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();

/// Identify GameBanana download navigations that should not replace the
/// visible mod page while WebView2 hands the transfer to its downloader.
pub fn is_gamebanana_download_url(url: &str) -> bool {
    let Ok(parsed) = tauri::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let is_gamebanana_host = host == "gamebanana.com" || host.ends_with(".gamebanana.com");
    is_gamebanana_host && parsed.path().starts_with("/mods/download/")
}

/// Return whether the native WebView2 downloader currently owns a GameBanana
/// request for a browser tab. Download failures can otherwise be reported as
/// page errors after the native download event has already been accepted.
pub fn has_native_download_for_label(label: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        native_windows::has_download_for_label(label)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = label;
        false
    }
}

pub fn has_native_download(download_id: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        native_windows::is_active(download_id)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = download_id;
        false
    }
}

pub(super) fn has_active_download(download_id: &str) -> bool {
    has_native_download(download_id)
        || lock(download_registry())
            .downloads
            .contains_key(download_id)
}

#[cfg(any(target_os = "windows", test))]
fn content_disposition_filename(disposition: &str) -> Option<String> {
    let mut quoted = false;
    let mut escaped = false;
    let parameters = disposition.split(|character| {
        if escaped {
            escaped = false;
            return false;
        }
        if quoted && character == '\\' {
            escaped = true;
            return false;
        }
        if character == '"' {
            quoted = !quoted;
        }
        character == ';' && !quoted
    });
    let mut plain = None;
    let mut extended = None;
    for parameter in parameters {
        let Some((name, value)) = parameter.trim().split_once('=') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("filename*") {
            extended = extended.or_else(|| decode_extended_filename(value.trim()));
        } else if name.trim().eq_ignore_ascii_case("filename") && plain.is_none() {
            plain = Some(value.trim().trim_matches('"').to_string());
        }
    }
    extended
        .or(plain)
        .map(|value| {
            value
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&value)
                .to_string()
        })
        .filter(|value| !value.trim().is_empty() && !value.chars().any(char::is_control))
}

#[cfg(any(target_os = "windows", test))]
fn decode_extended_filename(value: &str) -> Option<String> {
    let mut parts = value.splitn(3, '\'');
    let charset = parts.next()?;
    parts.next()?;
    let encoded = parts.next()?;
    if !encoded.is_ascii()
        || encoded.as_bytes().iter().enumerate().any(|(index, byte)| {
            *byte == b'%'
                && !encoded
                    .as_bytes()
                    .get(index + 1..index + 3)
                    .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return None;
    }
    let bytes = urlencoding::decode_binary(encoded.as_bytes());
    if charset.eq_ignore_ascii_case("UTF-8") {
        String::from_utf8(bytes.into_owned()).ok()
    } else if charset.eq_ignore_ascii_case("ISO-8859-1") {
        Some(bytes.iter().map(|byte| char::from(*byte)).collect())
    } else {
        None
    }
}

struct ActiveDownload {
    cancel_flag: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
    source_url: String,
    destination: PathBuf,
    ready: bool,
}

#[derive(Clone)]
struct DownloadJob {
    id: String,
    filename: String,
    source_url: String,
    destination: PathBuf,
    destination_path: String,
    queue_order: i64,
    client: Client,
    app: AppHandle,
    telemetry: Option<crate::modules::system::application::telemetry::TelemetryStore>,
    db: SqlitePool,
    cancel_flag: Arc<AtomicBool>,
}

#[derive(Default)]
struct DownloadRegistry {
    downloads: HashMap<String, ActiveDownload>,
    queue: VecDeque<DownloadJob>,
    active_count: usize,
    reserved_destinations: HashSet<PathBuf>,
}

struct PendingDownload {
    game_id: String,
    source_url: String,
    filename: String,
    downloads_root: PathBuf,
    session_id: Option<String>,
    requested_at: Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancelRequest {
    Queued,
    InProgress,
}

fn http_client() -> Result<&'static Client, BrowserError> {
    if let Some(client) = HTTP_CLIENT.get() {
        return Ok(client);
    }
    let client = Client::builder()
        .user_agent(concat!(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) EMMM/",
            env!("CARGO_PKG_VERSION")
        ))
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| BrowserError::Download(format!("failed to create HTTP client: {e}")))?;
    Ok(HTTP_CLIENT.get_or_init(|| client))
}

fn request_failure_code(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "download.timeout"
    } else if error.is_connect() {
        "download.offline"
    } else {
        "download.failed"
    }
}

fn response_failure_code(status: StatusCode) -> &'static str {
    match status {
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => "download.timeout",
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => "download.access_denied",
        StatusCode::NOT_FOUND => "download.not_found",
        status if status.is_server_error() => "download.server",
        _ => "download.failed",
    }
}

fn emit_download_information_failure(
    app: &AppHandle,
    request_id: &str,
    source_url: &str,
    reason: &str,
) {
    let _ = app.emit(
        "browser:download-information-failed",
        serde_json::json!({
            "id": request_id,
            "source_url": source_url,
            "reason": reason,
        }),
    );
}

fn blocked_download(filename: &str) -> bool {
    let filename = super::browser_service::sanitize_filename(filename);
    crate::shared::payload_security::blocked_mod_payload_extension(Path::new(&filename)).is_some()
}

fn download_registry() -> &'static Mutex<DownloadRegistry> {
    DOWNLOAD_REGISTRY.get_or_init(|| Mutex::new(DownloadRegistry::default()))
}

fn pending_downloads() -> &'static Mutex<HashMap<String, PendingDownload>> {
    PENDING_DOWNLOADS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn reserve_download_slot(
    id: &str,
    source_url: &str,
    filename: &str,
    downloads_root: &Path,
    session_id: Option<&str>,
) -> Result<(PathBuf, Arc<AtomicBool>, i64), BrowserError> {
    let mut registry = lock(download_registry());
    if registry.downloads.len() >= MAX_CONCURRENT_DOWNLOADS + MAX_QUEUED_DOWNLOADS {
        return Err(BrowserError::QueueFull);
    }
    if registry
        .downloads
        .values()
        .any(|download| download.source_url == source_url)
    {
        return Err(BrowserError::DownloadAlreadyActive);
    }
    let destination = compute_download_path_with(downloads_root, session_id, filename, |path| {
        !path.exists() && !registry.reserved_destinations.contains(path)
    });
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let queue_order = NEXT_QUEUE_ORDER.fetch_add(1, Ordering::Relaxed) as i64;
    registry.reserved_destinations.insert(destination.clone());
    registry.downloads.insert(
        id.to_string(),
        ActiveDownload {
            cancel_flag: Arc::clone(&cancel_flag),
            started,
            source_url: source_url.to_string(),
            destination: destination.clone(),
            ready: false,
        },
    );
    Ok((destination, cancel_flag, queue_order))
}

#[allow(clippy::too_many_arguments)]
fn register_download(
    id: String,
    source_url: String,
    filename: String,
    downloads_root: &Path,
    session_id: Option<&str>,
    client: Client,
    app: AppHandle,
    db: SqlitePool,
) -> Result<DownloadJob, BrowserError> {
    let (destination, cancel_flag, queue_order) =
        reserve_download_slot(&id, &source_url, &filename, downloads_root, session_id)?;
    let job = DownloadJob {
        id,
        filename,
        source_url,
        destination_path: destination.to_string_lossy().to_string(),
        destination,
        queue_order,
        client,
        telemetry: crate::modules::system::application::telemetry::capture_background_telemetry(
            &app,
        ),
        app,
        db,
        cancel_flag,
    };

    lock(download_registry()).queue.push_back(job.clone());
    Ok(job)
}

fn remove_download(id: &str, count_as_active: bool) {
    let mut registry = lock(download_registry());
    if let Some(download) = registry.downloads.remove(id) {
        registry.reserved_destinations.remove(&download.destination);
        registry.queue.retain(|job| job.id != id);
        if count_as_active && download.started.load(Ordering::Relaxed) {
            registry.active_count = registry.active_count.saturating_sub(1);
        }
    }
}

fn schedule_downloads() {
    let jobs = {
        let mut registry = lock(download_registry());
        let mut jobs = Vec::new();

        while registry.active_count < MAX_CONCURRENT_DOWNLOADS {
            let Some(next) = registry.queue.front() else {
                break;
            };
            let Some(active) = registry.downloads.get(&next.id) else {
                registry.queue.pop_front();
                continue;
            };
            if !active.ready {
                break;
            }

            let job = registry
                .queue
                .pop_front()
                .expect("front was checked before pop");
            if let Some(active) = registry.downloads.get(&job.id) {
                active.started.store(true, Ordering::Relaxed);
                registry.active_count += 1;
                jobs.push(job);
            }
        }

        jobs
    };

    for job in jobs {
        tauri::async_runtime::spawn(run_download(job));
    }
}

fn mark_download_ready(id: &str) -> bool {
    let marked_ready = {
        let mut registry = lock(download_registry());
        let Some(download) = registry.downloads.get_mut(id) else {
            return false;
        };
        download.ready = true;
        true
    };
    schedule_downloads();
    marked_ready
}

/// Request cancellation of an accepted download.
///
/// Queued jobs need their stored status updated immediately; active transfers
/// let their worker remove the partial file before it records cancellation.
pub fn request_cancel(id: &str) -> Option<CancelRequest> {
    let request = {
        let mut registry = lock(download_registry());
        let download = registry.downloads.get(id)?;
        download.cancel_flag.store(true, Ordering::Relaxed);

        if download.started.load(Ordering::Relaxed) {
            CancelRequest::InProgress
        } else {
            let destination = download.destination.clone();
            registry.downloads.remove(id);
            registry.reserved_destinations.remove(&destination);
            registry.queue.retain(|job| job.id != id);
            CancelRequest::Queued
        }
    };
    if request == CancelRequest::Queued {
        schedule_downloads();
    }
    Some(request)
}

/// Register a browser download request and ask the frontend for a user decision.
/// No transfer, DB row, directory, or file is created until `confirm_download`.
pub async fn request_download_confirmation(
    app: &AppHandle,
    game_id: String,
    source_url: String,
    filename: String,
    downloads_root: PathBuf,
    session_id: Option<String>,
) -> Result<(), BrowserError> {
    validate_http_url(&source_url)?;
    let filename = super::browser_service::sanitize_filename(&filename);

    let request_id = Uuid::new_v4().to_string();
    app.emit(
        "browser:download-information-loading",
        serde_json::json!({
            "id": request_id,
            "source_url": source_url,
        }),
    )
    .map_err(|error| {
        BrowserError::Download(format!("failed to show download preparation: {error}"))
    })?;

    tokio::time::sleep(DOWNLOAD_INFORMATION_DISPLAY_DURATION).await;

    let destination_path = compute_download_path(&downloads_root, session_id.as_deref(), &filename)
        .to_string_lossy()
        .to_string();
    let pending_result = {
        let mut pending = lock(pending_downloads());
        pending.retain(|_, request| request.requested_at.elapsed() <= PENDING_CONFIRMATION_TTL);
        if pending.len() >= MAX_PENDING_CONFIRMATIONS {
            Err(BrowserError::QueueFull)
        } else {
            pending.insert(
                request_id.clone(),
                PendingDownload {
                    game_id,
                    source_url: source_url.clone(),
                    filename: filename.clone(),
                    downloads_root,
                    session_id,
                    requested_at: Instant::now(),
                },
            );
            Ok(())
        }
    };
    if let Err(error) = pending_result {
        emit_download_information_failure(app, &request_id, &source_url, "queue_full");
        return Err(error);
    }

    if let Err(error) = app.emit(
        "browser:download-confirmation-requested",
        serde_json::json!({
            "id": request_id,
            "filename": filename,
            "source_url": source_url,
            "destination_path": destination_path,
            "risk_level": blocked_download(&filename).then_some("blocked"),
        }),
    ) {
        lock(pending_downloads()).remove(&request_id);
        emit_download_information_failure(app, &request_id, &source_url, "unavailable");
        return Err(BrowserError::Download(format!(
            "failed to show download confirmation: {error}"
        )));
    }

    Ok(())
}

fn take_pending_download(request_id: &str) -> Result<PendingDownload, BrowserError> {
    let mut pending = lock(pending_downloads());
    pending.retain(|_, request| request.requested_at.elapsed() <= PENDING_CONFIRMATION_TTL);
    pending
        .remove(request_id)
        .ok_or(BrowserError::DownloadConfirmationUnavailable)
}

/// Start a previously confirmed request. Removing it from the registry first
/// makes duplicate confirmations harmless.
pub async fn confirm_download(
    app: AppHandle,
    db: SqlitePool,
    request_id: &str,
) -> Result<(), BrowserError> {
    if confirm_native_download(app.clone(), db.clone(), request_id).await? {
        return Ok(());
    }
    let request = take_pending_download(request_id)?;
    if blocked_download(&request.filename) {
        return Err(BrowserError::Download(format!(
            "Executable and script downloads are blocked: {}",
            request.filename
        )));
    }
    validate_http_url(&request.source_url)?;

    std::fs::create_dir_all(&request.downloads_root)?;
    start_concurrent_download(
        app,
        db,
        request.source_url,
        request.filename,
        request.downloads_root,
        request.session_id,
        request.game_id,
    )
    .await
}

/// Reject a previously requested download. The only side effect is removing the
/// transient confirmation request.
pub fn reject_download(app: &AppHandle, request_id: &str) -> Result<(), BrowserError> {
    if reject_native_download(app, request_id)? {
        return Ok(());
    }
    take_pending_download(request_id).map(|_| ())
}

enum DownloadOutcome {
    Completed { bytes_received: u64 },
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
    validate_http_url(&url)?;
    let client = http_client()?.clone();

    let download_id = Uuid::new_v4().to_string();
    let job = register_download(
        download_id,
        url,
        filename,
        &downloads_root,
        session_id.as_deref(),
        client,
        app,
        db,
    )?;

    // Persist before the scheduler can run. If concurrent inserts finish in a
    // different order, the FIFO head remains blocked until its own row is ready.
    if let Err(error) = download_service::create_download_with_id(
        &job.db,
        &job.id,
        &game_id,
        session_id.as_deref(),
        &job.filename,
        &job.source_url,
        &job.destination_path,
        job.queue_order,
        None,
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

    Ok(())
}

async fn run_download(job: DownloadJob) {
    let outcome = if job.cancel_flag.load(Ordering::Relaxed) {
        Ok(DownloadOutcome::Canceled)
    } else {
        perform_download(
            &job.client,
            &job.source_url,
            &job.destination,
            &job.id,
            &job.app,
            &job.db,
            &job.cancel_flag,
        )
        .await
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
            }
        }
        Ok(DownloadOutcome::Canceled) => {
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
            crate::modules::system::application::telemetry::record_background_failure(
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

async fn perform_download(
    client: &Client,
    url: &str,
    destination: &Path,
    download_id: &str,
    app: &AppHandle,
    db: &SqlitePool,
    cancel_flag: &AtomicBool,
) -> Result<DownloadOutcome, BrowserError> {
    let res = client
        .get(url)
        .send()
        .await
        .map_err(|error| BrowserError::Download(request_failure_code(&error).to_string()))?;

    if !res.status().is_success() {
        return Err(BrowserError::Download(
            response_failure_code(res.status()).to_string(),
        ));
    }

    let total_size = res.content_length().unwrap_or(0);
    if total_size > MAX_FALLBACK_DOWNLOAD_BYTES {
        return Err(BrowserError::Download("download.too_large".to_string()));
    }

    // Initial progress setup
    let _ = download_service::update_status(
        db,
        download_id,
        "in_progress",
        Some(0),
        Some(total_size as i64),
        None,
        None,
    )
    .await;

    // The status row is committed before the event so listeners that refetch
    // cannot observe a missing or stale download.
    download_service::emit_download_status(
        db,
        app,
        download_id,
        serde_json::json!({
            "id": download_id,
            "status": "in_progress",
        }),
    )
    .await;

    let destination_dir = destination.parent().ok_or_else(|| {
        BrowserError::Download("download destination has no parent directory".into())
    })?;
    let mut temp_file = tempfile::Builder::new()
        .prefix(".emmm-download-")
        .suffix(".part")
        .tempfile_in(destination_dir)
        .map_err(|error| BrowserError::Download(format!("failed to create temp file: {error}")))?;
    let mut file =
        std::io::BufWriter::with_capacity(DOWNLOAD_BUFFER_BYTES, temp_file.as_file_mut());
    let mut downloaded: u64 = 0;
    let mut stream = res.bytes_stream();
    let mut last_emit_time = std::time::Instant::now();

    while let Some(item) = stream.next().await {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(file);
            return Ok(DownloadOutcome::Canceled);
        }

        let chunk =
            item.map_err(|error| BrowserError::Download(request_failure_code(&error).to_string()))?;
        file.write_all(&chunk)?;

        downloaded += chunk.len() as u64;
        if downloaded > MAX_FALLBACK_DOWNLOAD_BYTES {
            return Err(BrowserError::Download("download.too_large".to_string()));
        }

        // Throttle emissions to ~10 times per second to avoid completely destroying the IPC channel
        if last_emit_time.elapsed().as_millis() >= PROGRESS_EMIT_INTERVAL_MS {
            let _ = app.emit(
                "browser:download-progress",
                serde_json::json!({
                    "id": download_id,
                    "bytes_received": downloaded as i64,
                    "bytes_total": total_size as i64,
                }),
            );

            // Also update DB occasionally (maybe not every 100ms, but this is okay for now)
            let _ = download_service::update_status(
                db,
                download_id,
                "in_progress",
                Some(downloaded as i64),
                Some(total_size as i64),
                None,
                None,
            )
            .await;

            last_emit_time = std::time::Instant::now();
        }
    }

    if total_size > 0 && downloaded != total_size {
        return Err(BrowserError::Download("download.size_mismatch".to_string()));
    }

    // Explicit: `BufWriter`'s drop flush ignores errors, which would truncate
    // the file silently and report the download as complete.
    file.flush()?;
    drop(file);

    // `persist_noclobber` is atomic and refuses to replace a file created by
    // another process after the in-memory reservation was made.
    temp_file.persist_noclobber(destination).map_err(|error| {
        BrowserError::Download(format!(
            "failed to finalize download without overwriting an existing file: {}",
            error.error
        ))
    })?;

    Ok(DownloadOutcome::Completed {
        bytes_received: downloaded,
    })
}

/// Attach the platform downloader for a Discover child webview. On Windows the
/// operation stays inside WebView2, retaining authenticated request state. The
/// fallback downloader is kept for platforms without that API.
pub fn attach_native_download_handler(
    webview: &tauri::Webview,
    app: &AppHandle,
    db: &SqlitePool,
    label: &str,
    downloads_root: &Path,
    session_id: Option<String>,
    game_id: String,
) -> Result<(), BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::attach(webview, app, db, label, downloads_root, session_id, game_id)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (webview, app, db, label, downloads_root, session_id, game_id);
        Ok(())
    }
}

pub async fn confirm_native_download(
    app: AppHandle,
    db: SqlitePool,
    request_id: &str,
) -> Result<bool, BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::confirm(app, db, request_id).await
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, db, request_id);
        Ok(false)
    }
}

pub fn reject_native_download(app: &AppHandle, request_id: &str) -> Result<bool, BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::reject(app, request_id)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, request_id);
        Ok(false)
    }
}

pub async fn cancel_native_download(
    app: &AppHandle,
    download_id: &str,
) -> Result<bool, BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::control(app, download_id, native_windows::DownloadControl::Cancel).await
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, download_id);
        Ok(false)
    }
}

pub async fn pause_native_download(app: &AppHandle, download_id: &str) -> Result<(), BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::control(app, download_id, native_windows::DownloadControl::Pause)
            .await
            .and_then(|found| {
                found.then_some(()).ok_or_else(|| {
                    BrowserError::Download("This download cannot be paused".to_string())
                })
            })
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, download_id);
        Err(BrowserError::Download(
            "Pause is unavailable for this download".to_string(),
        ))
    }
}

pub async fn resume_native_download(
    app: &AppHandle,
    download_id: &str,
) -> Result<(), BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::control(app, download_id, native_windows::DownloadControl::Resume)
            .await
            .and_then(|found| {
                found.then_some(()).ok_or_else(|| {
                    BrowserError::Download("This download cannot be resumed".to_string())
                })
            })
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, download_id);
        Err(BrowserError::Download(
            "Resume is unavailable for this download".to_string(),
        ))
    }
}

#[cfg(target_os = "windows")]
mod native_windows;

#[cfg(test)]
mod tests;
