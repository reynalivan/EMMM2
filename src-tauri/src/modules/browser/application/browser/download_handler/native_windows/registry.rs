use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Deferral, ICoreWebView2DownloadOperation, ICoreWebView2DownloadStartingEventArgs,
};

use super::super::super::native_download_state::NativeDownloadAdmission;
use super::super::{download_service, lock, SqlitePool};
use crate::modules::browser::domain::browser::BrowserGameBananaProvenance;

const NATIVE_CLEANUP_INTERVAL: Duration = Duration::from_secs(1);
static CLEANUP_STARTED: AtomicBool = AtomicBool::new(false);

/// WebView2 COM objects are only dereferenced inside `with_webview`, which
/// marshals the work to their owning UI thread. The wrapper permits storing
/// a handle long enough for an IPC command to schedule that operation.
#[derive(Clone)]
pub(super) struct NativeCom<T>(pub(super) T);
unsafe impl<T> Send for NativeCom<T> {}

impl<T> NativeCom<T> {
    pub(super) fn get(&self) -> &T {
        &self.0
    }
}

#[derive(Clone)]
pub(super) struct PendingNativeDownload {
    pub(super) label: String,
    pub(super) game_id: String,
    pub(super) session_id: Option<String>,
    pub(super) source_url: String,
    pub(super) provenance: Option<BrowserGameBananaProvenance>,
    pub(super) filename: String,
    pub(super) mime_type: Option<String>,
    pub(super) destination: PathBuf,
    pub(super) bytes_total: Option<i64>,
    pub(super) args: NativeCom<ICoreWebView2DownloadStartingEventArgs>,
    pub(super) deferral: NativeCom<ICoreWebView2Deferral>,
    pub(super) operation: NativeCom<ICoreWebView2DownloadOperation>,
}

pub(super) struct ActiveNativeDownload {
    pub(super) label: String,
    pub(super) is_gamebanana: bool,
    pub(super) operation: NativeCom<ICoreWebView2DownloadOperation>,
    pub(super) updates: Option<tokio::sync::mpsc::UnboundedSender<super::NativeStatusUpdate>>,
    pub(super) closing: bool,
}

#[derive(Default)]
pub(super) struct NativeDownloadRegistry {
    pub(super) pending: HashMap<String, PendingNativeDownload>,
    pub(super) active: HashMap<String, ActiveNativeDownload>,
    pub(super) admission: NativeDownloadAdmission,
}

static REGISTRY: OnceLock<Mutex<NativeDownloadRegistry>> = OnceLock::new();

pub(super) fn registry() -> &'static Mutex<NativeDownloadRegistry> {
    REGISTRY.get_or_init(|| Mutex::new(NativeDownloadRegistry::default()))
}

pub(super) fn drop_com_on_main_thread<T: Send + 'static>(app: &AppHandle, item: T) {
    if let Err(error) = app.run_on_main_thread(move || drop(item)) {
        log::warn!("Could not marshal WebView2 COM drop onto main thread: {error}");
    }
}

pub(super) fn release_active(app: &AppHandle, id: &str) {
    let removed = {
        let mut downloads = lock(registry());
        downloads.admission.release(id);
        downloads.active.remove(id)
    };
    if let Some(active) = removed {
        drop_com_on_main_thread(app, active.operation);
    }
}

pub(in crate::modules::browser::application::browser::download_handler) fn is_active(
    id: &str,
) -> bool {
    lock(registry()).active.contains_key(id)
}

pub(super) fn start_cleanup_worker(app: AppHandle, db: SqlitePool) {
    if CLEANUP_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(NATIVE_CLEANUP_INTERVAL);
        loop {
            interval.tick().await;
            let (expired, orphaned) = {
                let (mut expired, pending_labels, active_labels) = {
                    let downloads = lock(registry());
                    let expired = downloads.admission.expired_ids(Instant::now());
                    let pending_labels: Vec<(String, String)> = downloads
                        .pending
                        .iter()
                        .map(|(id, pending)| (id.clone(), pending.label.clone()))
                        .collect();
                    let active_labels: Vec<(String, String)> = downloads
                        .active
                        .iter()
                        .filter(|(_, download)| !download.closing)
                        .map(|(id, download)| (id.clone(), download.label.clone()))
                        .collect();
                    (expired, pending_labels, active_labels)
                };
                for (id, label) in pending_labels {
                    if app.get_webview(&label).is_none() && !expired.contains(&id) {
                        expired.push(id);
                    }
                }
                let orphaned = active_labels
                    .into_iter()
                    .filter(|(_, label)| app.get_webview(label).is_none())
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>();
                (expired, orphaned)
            };
            for id in expired {
                let source = lock(registry())
                    .pending
                    .get(&id)
                    .map(|pending| pending.source_url.clone());
                let Some(source) = source else {
                    continue;
                };
                match super::reject(&app, &id) {
                    Ok(true) => {
                        super::super::emit_download_information_failure(
                            &app, &id, &source, "timeout",
                        );
                    }
                    Ok(false) => {}
                    Err(error) => {
                        log::warn!("Could not finish expired download confirmation {id}: {error}");
                    }
                }
            }
            for id in orphaned {
                let updates = {
                    let mut downloads = lock(registry());
                    downloads.active.get_mut(&id).and_then(|download| {
                        let sender = download.updates.clone()?;
                        download.closing = true;
                        Some(sender)
                    })
                };
                if updates.is_some_and(|sender| {
                    sender
                        .send(super::NativeStatusUpdate::source_tab_closed())
                        .is_ok()
                }) {
                    continue;
                }
                release_active(&app, &id);
                match download_service::update_native_status(
                    &db,
                    &id,
                    "failed",
                    None,
                    None,
                    Some("The source tab was closed"),
                    None,
                    false,
                )
                .await
                {
                    Ok(true) => {
                        download_service::emit_download_status(
                            &db,
                            &app,
                            &id,
                            serde_json::json!({ "id": id, "status": "failed", "can_resume": false, "error_msg": "The source tab was closed" }),
                        )
                        .await;
                    }
                    Ok(false) => {}
                    Err(error) => {
                        log::error!("Could not persist closed-tab download {id}: {error}")
                    }
                }
            }
        }
    });
}

pub(in crate::modules::browser::application::browser::download_handler) fn has_download_for_label(
    label: &str,
) -> bool {
    let downloads = lock(registry());
    downloads
        .pending
        .values()
        .any(|download| download.label == label && download.provenance.is_some())
        || downloads
            .active
            .values()
            .any(|download| download.label == label && download.is_gamebanana)
}

pub(in crate::modules::browser::application::browser::download_handler) enum DownloadControl {
    Cancel,
    Pause,
    Resume,
}
