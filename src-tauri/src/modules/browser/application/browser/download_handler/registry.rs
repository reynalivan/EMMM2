use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::Client;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::modules::browser::application::browser::browser_service::{
    compute_download_path, compute_download_path_with, sanitize_filename, validate_http_url,
};
use crate::shared::errors::BrowserError;
use crate::shared::sync::lock;

use super::bandwidth::BANDWIDTH_LIMITER;
use super::native_bridge::{confirm_native_download, has_native_download, reject_native_download};
use super::security::{blocked_download, emit_download_information_failure, part_file_path};
use super::{run_download, start_concurrent_download};

/// Accepted downloads and their FIFO scheduler state. A job joins this registry
/// before its row is persisted, but cannot start until persistence marks it ready.
static DOWNLOAD_REGISTRY: OnceLock<Mutex<DownloadRegistry>> = OnceLock::new();

/// Download requests awaiting a user decision. They are deliberately transient:
/// rejecting one must not create a database row or a file on disk.
static PENDING_DOWNLOADS: OnceLock<Mutex<HashMap<String, PendingDownload>>> = OnceLock::new();

static NEXT_QUEUE_ORDER: AtomicU64 = AtomicU64::new(1);

/// Max concurrent transfers.
pub(in crate::modules::browser::application::browser) const MAX_CONCURRENT_DOWNLOADS: usize = 5;

/// Maximum accepted jobs waiting for a transfer slot, in addition to active
/// transfers. This bounds memory, sockets waiting on the semaphore, and the
/// number of files a mistaken multi-click can schedule.
pub(in crate::modules::browser::application::browser) const MAX_QUEUED_DOWNLOADS: usize = 20;

/// Bound confirmations too: a hostile page must not consume memory or make an
/// arbitrarily long modal queue before the user makes a choice.
pub(in crate::modules::browser::application::browser) const MAX_PENDING_CONFIRMATIONS: usize = 20;

/// A confirmation is only valid while the browser page remains in the same
/// short-lived interaction. Expired confirmations cannot later start a stale URL.
pub(in crate::modules::browser::application::browser) const PENDING_CONFIRMATION_TTL: Duration =
    Duration::from_secs(5 * 60);

/// Give the renderer a short, perceptible turn to present the preparation
/// state before the approval dialog replaces it. This does not start a
/// transfer or make an additional network request.
const DOWNLOAD_INFORMATION_DISPLAY_DURATION: Duration = Duration::from_millis(150);

pub(super) struct ActiveDownload {
    pub(super) cancel_flag: Arc<AtomicBool>,
    pub(super) pause_flag: Arc<AtomicBool>,
    pub(super) can_resume: Arc<AtomicBool>,
    pub(super) started: Arc<AtomicBool>,
    pub(super) paused: bool,
    pub(super) suspended_by_global: bool,
    pub(super) pending_resume: bool,
    pub(super) paused_job: Option<DownloadJob>,
    pub(super) source_url: String,
    pub(super) destination: PathBuf,
    pub(super) ready: bool,
}

#[derive(Clone)]
pub(super) struct DownloadJob {
    pub(super) id: String,
    pub(super) filename: String,
    pub(super) source_url: String,
    pub(super) destination: PathBuf,
    pub(super) destination_path: String,
    pub(super) queue_order: i64,
    pub(super) client: Client,
    pub(super) app: AppHandle,
    pub(super) telemetry: Option<crate::modules::system::api::telemetry::TelemetryStore>,
    pub(super) db: SqlitePool,
    pub(super) cancel_flag: Arc<AtomicBool>,
    pub(super) pause_flag: Arc<AtomicBool>,
    pub(super) can_resume: Arc<AtomicBool>,
    pub(super) resume_validator: Arc<Mutex<Option<String>>>,
    pub(super) has_gamebanana_provenance: bool,
    pub(super) expected_md5: Option<String>,
    pub(super) expected_file_size: Option<u64>,
}

#[derive(Default)]
pub(super) struct DownloadRegistry {
    pub(super) downloads: HashMap<String, ActiveDownload>,
    pub(super) queue: VecDeque<DownloadJob>,
    pub(super) active_count: usize,
    pub(super) reserved_destinations: HashSet<PathBuf>,
    pub(super) global_suspended: bool,
}

pub(super) struct PendingDownload {
    pub(super) game_id: String,
    pub(super) source_url: String,
    pub(super) filename: String,
    pub(super) downloads_root: PathBuf,
    pub(super) session_id: Option<String>,
    pub(super) requested_at: Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancelRequest {
    Queued,
    InProgress,
}

pub(in crate::modules::browser::application::browser) fn has_active_download(
    download_id: &str,
) -> bool {
    has_native_download(download_id)
        || lock(download_registry())
            .downloads
            .contains_key(download_id)
}

pub(super) fn download_registry() -> &'static Mutex<DownloadRegistry> {
    DOWNLOAD_REGISTRY.get_or_init(|| Mutex::new(DownloadRegistry::default()))
}

pub(super) fn pending_downloads() -> &'static Mutex<HashMap<String, PendingDownload>> {
    PENDING_DOWNLOADS.get_or_init(|| Mutex::new(HashMap::new()))
}

type ReservedDownloadSlot = (
    PathBuf,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    i64,
);

pub(super) fn reserve_download_slot(
    id: &str,
    source_url: &str,
    filename: &str,
    downloads_root: &Path,
    session_id: Option<&str>,
) -> Result<ReservedDownloadSlot, BrowserError> {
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
    let pause_flag = Arc::new(AtomicBool::new(false));
    let can_resume = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let queue_order = NEXT_QUEUE_ORDER.fetch_add(1, Ordering::Relaxed) as i64;
    registry.reserved_destinations.insert(destination.clone());
    registry.downloads.insert(
        id.to_string(),
        ActiveDownload {
            cancel_flag: Arc::clone(&cancel_flag),
            pause_flag: Arc::clone(&pause_flag),
            can_resume: Arc::clone(&can_resume),
            started,
            paused: false,
            suspended_by_global: false,
            pending_resume: false,
            paused_job: None,
            source_url: source_url.to_string(),
            destination: destination.clone(),
            ready: false,
        },
    );
    Ok((
        destination,
        cancel_flag,
        pause_flag,
        can_resume,
        queue_order,
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn register_download(
    id: String,
    source_url: String,
    filename: String,
    downloads_root: &Path,
    session_id: Option<&str>,
    client: Client,
    app: AppHandle,
    db: SqlitePool,
    has_gamebanana_provenance: bool,
    expected_md5: Option<String>,
    expected_file_size: Option<u64>,
) -> Result<DownloadJob, BrowserError> {
    let (destination, cancel_flag, pause_flag, can_resume, queue_order) =
        reserve_download_slot(&id, &source_url, &filename, downloads_root, session_id)?;
    let job = DownloadJob {
        id,
        filename,
        source_url,
        destination_path: destination.to_string_lossy().to_string(),
        destination,
        queue_order,
        client,
        telemetry: crate::modules::system::api::telemetry::capture_background_telemetry(&app),
        app,
        db,
        cancel_flag,
        pause_flag,
        can_resume,
        resume_validator: Arc::new(Mutex::new(None)),
        has_gamebanana_provenance,
        expected_md5,
        expected_file_size,
    };

    lock(download_registry()).queue.push_back(job.clone());
    Ok(job)
}

pub(super) fn remove_download(id: &str, count_as_active: bool) {
    let mut registry = lock(download_registry());
    if let Some(download) = registry.downloads.remove(id) {
        registry.reserved_destinations.remove(&download.destination);
        registry.queue.retain(|job| job.id != id);
        if count_as_active && download.started.load(Ordering::Relaxed) {
            registry.active_count = registry.active_count.saturating_sub(1);
        }
    }
}

pub(super) fn schedule_downloads() {
    let jobs = {
        let mut registry = lock(download_registry());
        let mut jobs = Vec::new();

        if registry.global_suspended {
            return;
        }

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

pub(super) fn mark_download_ready(id: &str) -> bool {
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PauseOutcome {
    Paused,
    Resumed,
    Canceled,
}

pub(super) fn cleanup_paused_part_files(destination: &Path, id: &str) {
    let part_path = part_file_path(destination, id);
    let _ = std::fs::remove_file(&part_path);
    super::segmented::cleanup_segment_files(&part_path, super::segmented::MULTICONN_MAX_SEGMENTS);
}

pub(super) fn apply_pause_transition<T>(
    registry: &mut DownloadRegistry,
    id: &str,
    cancel_flag: &AtomicBool,
    payload: T,
    push_queue: impl FnOnce(&mut DownloadRegistry, T),
    store_paused: impl FnOnce(&mut ActiveDownload, T),
) -> (PauseOutcome, bool) {
    let canceled = cancel_flag.load(Ordering::Relaxed)
        || registry
            .downloads
            .get(id)
            .is_some_and(|active| active.cancel_flag.load(Ordering::Relaxed));
    if canceled {
        if let Some(active) = registry.downloads.remove(id) {
            registry.reserved_destinations.remove(&active.destination);
            registry.queue.retain(|queued| queued.id != id);
            if active.started.swap(false, Ordering::Relaxed) {
                registry.active_count = registry.active_count.saturating_sub(1);
            }
        }
        return (PauseOutcome::Canceled, true);
    }
    let decremented = registry
        .downloads
        .get(id)
        .is_some_and(|active| active.started.swap(false, Ordering::Relaxed));
    if decremented {
        registry.active_count = registry.active_count.saturating_sub(1);
    }
    let should_resume = registry
        .downloads
        .get(id)
        .is_some_and(|active| active.pending_resume);
    let global_suspended = registry.global_suspended;
    if should_resume && !global_suspended {
        if let Some(active) = registry.downloads.get_mut(id) {
            active.paused = false;
            active.suspended_by_global = false;
            active.pending_resume = false;
            active.pause_flag.store(false, Ordering::Relaxed);
            active.ready = true;
        }
        push_queue(registry, payload);
        return (PauseOutcome::Resumed, false);
    }
    if let Some(active) = registry.downloads.get_mut(id) {
        active.paused = true;
        active.pending_resume = false;
        store_paused(active, payload);
        return (PauseOutcome::Paused, false);
    }
    (PauseOutcome::Canceled, false)
}

pub(super) fn mark_download_paused(job: DownloadJob) -> PauseOutcome {
    let job_id = job.id.clone();
    let destination = job.destination.clone();
    let cancel_flag = Arc::clone(&job.cancel_flag);
    let (outcome, cleanup_part) = {
        let mut registry = lock(download_registry());
        apply_pause_transition(
            &mut registry,
            &job_id,
            &cancel_flag,
            job,
            |reg, item| reg.queue.push_front(item),
            |active, item| active.paused_job = Some(item),
        )
    };
    if cleanup_part {
        cleanup_paused_part_files(&destination, &job_id);
    }
    schedule_downloads();
    outcome
}

/// Return whether the managed download queue is currently globally suspended.
pub fn are_downloads_suspended() -> bool {
    lock(download_registry()).global_suspended
}

/// Suspend or resume the entire managed download queue without clearing per-item manual pauses.
pub fn set_downloads_suspended(suspended: bool) -> bool {
    let mut to_schedule = false;
    {
        let mut registry = lock(download_registry());
        registry.global_suspended = suspended;
        if suspended {
            for active in registry.downloads.values_mut() {
                if active.started.load(Ordering::Relaxed)
                    && !active.paused
                    && active.can_resume.load(Ordering::Relaxed)
                {
                    active.suspended_by_global = true;
                    active.pending_resume = false;
                    active.pause_flag.store(true, Ordering::Relaxed);
                }
            }
        } else {
            BANDWIDTH_LIMITER.reset();
            let mut resumed_jobs = Vec::new();
            for active in registry.downloads.values_mut() {
                if !active.suspended_by_global {
                    continue;
                }
                if active.paused {
                    active.suspended_by_global = false;
                    active.paused = false;
                    active.pending_resume = false;
                    active.pause_flag.store(false, Ordering::Relaxed);
                    active.ready = true;
                    if let Some(job) = active.paused_job.take() {
                        resumed_jobs.push(job);
                    }
                } else if active.pause_flag.load(Ordering::Relaxed) {
                    active.pending_resume = true;
                    active.pause_flag.store(false, Ordering::Relaxed);
                }
            }
            for job in resumed_jobs.into_iter().rev() {
                registry.queue.push_front(job);
            }
            to_schedule = true;
        }
    }
    if to_schedule {
        schedule_downloads();
    }
    suspended
}

pub(super) fn reorder_queue_vec(
    queue: &mut VecDeque<DownloadJob>,
    id: &str,
    before_id: Option<&str>,
) -> Result<Vec<(String, i64)>, BrowserError> {
    let Some(current_idx) = queue.iter().position(|job| job.id == id) else {
        return Err(BrowserError::Download(
            "Only queued downloads can be reordered".to_string(),
        ));
    };
    let Some(mut job) = queue.remove(current_idx) else {
        return Err(BrowserError::Download(
            "Only queued downloads can be reordered".to_string(),
        ));
    };
    let target_idx = match before_id {
        None => 0,
        Some(target_id) if target_id == id => current_idx,
        Some(target_id) => match queue.iter().position(|candidate| candidate.id == target_id) {
            Some(idx) => idx,
            None => {
                queue.insert(current_idx, job);
                return Err(BrowserError::Download(
                    "Target queued download no longer exists".to_string(),
                ));
            }
        },
    };
    let min_order = queue
        .iter()
        .map(|item| item.queue_order)
        .min()
        .unwrap_or(1)
        .max(1);
    job.queue_order = 0;
    queue.insert(target_idx, job);
    let mut updates = Vec::with_capacity(queue.len());
    for (idx, item) in queue.iter_mut().enumerate() {
        let next_order = min_order + idx as i64;
        item.queue_order = next_order;
        updates.push((item.id.clone(), next_order));
    }
    Ok(updates)
}

/// Reorder a queued (`requested`) download before `before_id` (or to the front if `None`).
pub async fn reorder_queued_download(
    db: &SqlitePool,
    id: &str,
    before_id: Option<&str>,
) -> Result<(), BrowserError> {
    let (previous_orders, updates) = {
        let mut registry = lock(download_registry());
        let snapshot: Vec<(String, i64)> = registry
            .queue
            .iter()
            .map(|item| (item.id.clone(), item.queue_order))
            .collect();
        let next = reorder_queue_vec(&mut registry.queue, id, before_id)?;
        (snapshot, next)
    };
    if let Err(err) =
        crate::modules::browser::adapters::sqlite::browser::update_queue_orders(db, &updates).await
    {
        let mut registry = lock(download_registry());
        let prev_map: std::collections::HashMap<_, _> = previous_orders.into_iter().collect();
        for item in &mut registry.queue {
            if let Some(prev) = prev_map.get(&item.id) {
                item.queue_order = *prev;
            }
        }
        registry
            .queue
            .make_contiguous()
            .sort_by_key(|item| item.queue_order);
        return Err(BrowserError::Download(format!(
            "Failed to persist queue order: {err}"
        )));
    }
    Ok(())
}

pub fn pause_download_if_managed(id: &str) -> Result<bool, BrowserError> {
    let mut registry = lock(download_registry());
    let Some(active) = registry.downloads.get_mut(id) else {
        return Ok(false);
    };
    if active.paused {
        return Ok(true);
    }
    if !active.started.load(Ordering::Relaxed) {
        return Err(BrowserError::Download(
            "Queued downloads cannot be paused".to_string(),
        ));
    }
    if !active.can_resume.load(Ordering::Relaxed) {
        return Err(BrowserError::Download(
            "This download does not support pause/resume".to_string(),
        ));
    }
    active.pending_resume = false;
    active.suspended_by_global = false;
    active.pause_flag.store(true, Ordering::Relaxed);
    Ok(true)
}

pub fn resume_download_if_managed(id: &str) -> bool {
    let resumed = {
        let mut registry = lock(download_registry());
        enum ResumeAction {
            Queue(Box<DownloadJob>),
            Deferred,
            None,
        }
        let action = match registry.downloads.get_mut(id) {
            Some(active) if active.paused => {
                active.paused = false;
                active.suspended_by_global = false;
                active.pending_resume = false;
                active.pause_flag.store(false, Ordering::Relaxed);
                active.ready = true;
                match active.paused_job.take() {
                    Some(job) => ResumeAction::Queue(Box::new(job)),
                    None => ResumeAction::None,
                }
            }
            Some(active) if active.pause_flag.load(Ordering::Relaxed) => {
                active.pending_resume = true;
                active.pause_flag.store(false, Ordering::Relaxed);
                ResumeAction::Deferred
            }
            _ => ResumeAction::None,
        };
        match action {
            ResumeAction::Queue(job) => {
                registry.queue.push_front(*job);
                true
            }
            ResumeAction::Deferred => return true,
            ResumeAction::None => false,
        }
    };
    if resumed {
        schedule_downloads();
    }
    resumed
}

/// Request cancellation of an accepted download.
///
/// Queued or paused jobs need their stored status updated immediately; active transfers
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
            let was_paused = download.paused;
            registry.downloads.remove(id);
            registry.reserved_destinations.remove(&destination);
            registry.queue.retain(|job| job.id != id);
            if was_paused {
                let _ = std::fs::remove_file(part_file_path(&destination, id));
            }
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
    let filename = sanitize_filename(&filename);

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

pub(super) fn take_pending_download(request_id: &str) -> Result<PendingDownload, BrowserError> {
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
