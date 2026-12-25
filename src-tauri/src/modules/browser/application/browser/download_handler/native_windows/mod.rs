use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2DownloadOperation, ICoreWebView2_4, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TRANSIENT_ERROR,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
};
use webview2_com::{
    BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
    EstimatedEndTimeChangedEventHandler, StateChangedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};
use windows::Win32::System::Com::CoTaskMemFree;

use super::super::native_download_state::NativeDownloadFile;
use super::{
    blocked_download, compute_download_path_with, download_service, is_dangerous_mime_type, lock,
    native_download_risk_level, validate_downloaded_archive_magic_for, BrowserError, SqlitePool,
    Uuid,
};
use crate::modules::browser::domain::browser::BrowserGameBananaProvenance;

mod registry;
use registry::*;
pub(super) use registry::{has_download_for_label, is_active, DownloadControl};

const NATIVE_PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(100);

pub(super) fn attach(
    webview: &tauri::Webview,
    app: &AppHandle,
    db: &SqlitePool,
    label: &str,
    downloads_root: &Path,
    session_id: Option<String>,
    game_id: String,
) -> Result<(), BrowserError> {
    start_cleanup_worker(app.clone(), db.clone());
    let app_for_event = app.clone();
    let db_for_event = db.clone();
    let label_for_event = label.to_string();
    let root_for_event = downloads_root.to_path_buf();
    webview
        .with_webview(move |native| unsafe {
            let Ok(core) = native.controller().CoreWebView2() else {
                log::warn!("Discover WebView2 download API is unavailable");
                return;
            };
            let Ok(core) = core.cast::<ICoreWebView2_4>() else {
                log::warn!("Discover WebView2 runtime does not support native downloads");
                return;
            };
            let app = app_for_event.clone();
            let db = db_for_event.clone();
            let label = label_for_event.clone();
            let root = root_for_event.clone();
            let game_id = game_id.clone();
            let session_id = session_id.clone();
            let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let operation = args.DownloadOperation()?;
                let source_url = read_uri(|value| operation.Uri(value)).unwrap_or_default();
                if source_url.is_empty()
                    || super::super::browser_service::validate_http_url(&source_url).is_err()
                {
                    let _ = args.SetCancel(true);
                    return Ok(());
                }
                let filename =
                    filename_for(&operation, &source_url).unwrap_or_else(|| "download".to_string());
                let filename = super::super::browser_service::sanitize_filename(&filename);
                let provenance = app_for_event
                    .get_webview(&label)
                    .and_then(|webview| webview.url().ok())
                    .map(|url| url.to_string())
                    .and_then(|origin_page_url| {
                        crate::modules::matching::api::gamebanana_reference_from_url(
                            &origin_page_url,
                        )
                        .and_then(|reference| {
                            reference.canonical_page_url().map(|origin_page_url| {
                                BrowserGameBananaProvenance {
                                    origin_page_url,
                                    item_type: reference.item_type,
                                    item_id: reference.item_id,
                                    discover_meta_json: None,
                                }
                            })
                        })
                    });
                let request_id = Uuid::new_v4().to_string();
                let deferral = args.GetDeferral()?;
                args.SetHandled(true)?;
                let reservation = {
                    let mut downloads = lock(registry());
                    let destination = compute_download_path_with(
                        &root,
                        session_id.as_deref(),
                        &filename,
                        |candidate| {
                            !candidate.exists() && downloads.admission.is_available(candidate)
                        },
                    );
                    downloads
                        .admission
                        .reserve(&request_id, destination.clone(), Instant::now())
                        .map(|_| destination)
                };
                let destination = match reservation {
                    Ok(destination) => destination,
                    Err(error) => {
                        let cancel_res = args.SetCancel(true);
                        let complete_res = deferral.Complete();
                        if let Err(err) = cancel_res {
                            log::warn!("Native download SetCancel failed on reject: {err}");
                        }
                        if let Err(err) = complete_res {
                            log::warn!("Native download deferral.Complete failed on reject: {err}");
                        }
                        super::emit_download_information_failure(
                            &app,
                            &request_id,
                            &source_url,
                            "queue_full",
                        );
                        log::warn!("Native download admission rejected: {error}");
                        return Ok(());
                    }
                };
                let mime_type = read_uri(|value| operation.MimeType(value)).ok();
                let content_disposition =
                    read_uri(|value| operation.ContentDisposition(value)).ok();
                let bytes_total = total_bytes(&operation);
                lock(registry()).pending.insert(
                    request_id.clone(),
                    PendingNativeDownload {
                        label: label.clone(),
                        game_id: game_id.clone(),
                        session_id: session_id.clone(),
                        source_url: source_url.clone(),
                        provenance,
                        filename: filename.clone(),
                        mime_type: mime_type.clone(),
                        destination: destination.clone(),
                        bytes_total,
                        args: NativeCom(args),
                        deferral: NativeCom(deferral),
                        operation: NativeCom(operation.clone()),
                    },
                );
                let _ = app.emit(
                    "browser:download-information-loading",
                    serde_json::json!({ "id": request_id, "source_url": source_url }),
                );
                let risk_level = native_download_risk_level(&filename, mime_type.as_deref());
                let warning_reason = (risk_level == Some("warning")).then_some("html_challenge");
                let _ = app.emit(
                    "browser:download-confirmation-requested",
                    serde_json::json!({
                        "id": request_id,
                        "filename": filename,
                        "source_url": source_url,
                        "destination_path": destination.to_string_lossy(),
                        "mime_type": mime_type,
                        "content_disposition": content_disposition,
                        "bytes_total": bytes_total,
                        "risk_level": risk_level,
                        "warning_reason": warning_reason,
                    }),
                );
                let _ = db;
                Ok(())
            }));
            let mut token = 0;
            if let Err(error) = core.add_DownloadStarting(&handler, &mut token) {
                log::warn!("Could not attach Discover's native download handler: {error}");
            }
        })
        .map_err(BrowserError::from)?;
    Ok(())
}

pub(super) async fn confirm(
    app: AppHandle,
    db: SqlitePool,
    request_id: &str,
) -> Result<bool, BrowserError> {
    let (pending, admission_result) = {
        let mut downloads = lock(registry());
        let Some(pending) = downloads.pending.remove(request_id) else {
            return Ok(false);
        };
        let admitted = downloads.admission.confirm(request_id, Instant::now());
        if admitted.is_ok() {
            downloads.active.insert(
                request_id.to_string(),
                ActiveNativeDownload {
                    label: pending.label.clone(),
                    is_gamebanana: pending.provenance.is_some(),
                    operation: pending.operation.clone(),
                    updates: None,
                    closing: false,
                },
            );
        } else {
            downloads.admission.release(request_id);
        }
        (pending, admitted)
    };
    let label = pending.label.clone();
    let game_id = pending.game_id.clone();
    let session_id = pending.session_id.clone();
    let source_url = pending.source_url.clone();
    let provenance = pending.provenance.clone();
    let filename = pending.filename.clone();
    let mime_type = pending.mime_type.clone();
    let destination = pending.destination.clone();
    let bytes_total = pending.bytes_total;
    let startup_app = app.clone();
    let startup_db = db.clone();
    let args = pending.args.clone();
    let deferral = pending.deferral.clone();
    let operation = pending.operation.clone();
    let started: Result<(), BrowserError> = async move {
        let app = startup_app;
        let db = startup_db;
        admission_result?;
        super::super::browser_service::validate_http_url(&source_url)?;
        if blocked_download(&filename) || is_dangerous_mime_type(mime_type.as_deref()) {
            return Err(BrowserError::Download(
                "Executable and script downloads are blocked".into(),
            ));
        }
        if let Some(Ok(required_bytes)) = bytes_total.map(u64::try_from) {
            super::ensure_disk_space(&destination, required_bytes)?;
        }
        let transfer_file = NativeDownloadFile::new(&destination)?;
        let staging_path = transfer_file.staging_path().to_string_lossy().into_owned();
        download_service::create_download_with_id_and_provenance(
            &db,
            request_id,
            &game_id,
            session_id.as_deref(),
            &filename,
            &source_url,
            &staging_path,
            0,
            Some(&label),
            provenance.as_ref(),
        )
        .await?;
        if !download_service::update_native_status(
            &db,
            request_id,
            "in_progress",
            Some(0),
            bytes_total,
            None,
            None,
            true,
        )
        .await?
        {
            return Err(BrowserError::Download(
                "Download record is no longer available".into(),
            ));
        }
        download_service::emit_download_status(
            &db,
            &app,
            request_id,
            serde_json::json!({ "id": request_id, "status": "in_progress", "can_resume": true }),
        )
        .await;
        let webview = app
            .get_webview(&label)
            .ok_or_else(|| BrowserError::WebviewNotFound {
                label: label.clone(),
            })?;
        let has_provenance = provenance.is_some();
        let event_app = app.clone();
        let event_db = db.clone();
        let event_id = request_id.to_string();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        webview.with_webview(move |_| unsafe {
            let result = (|| -> windows::core::Result<()> {
                let updates = attach_operation_events(
                    operation.get(),
                    event_app,
                    event_db,
                    event_id.clone(),
                    transfer_file,
                    has_provenance,
                )?;
                let mut downloads = lock(registry());
                let active = downloads.active.get_mut(&event_id).ok_or_else(|| {
                    windows::core::Error::from_hresult(windows::Win32::Foundation::E_ABORT)
                })?;
                active.updates = Some(updates);
                drop(downloads);
                args.get().SetResultFilePath(&HSTRING::from(staging_path))?;
                args.get().SetHandled(true)?;
                deferral.get().Complete()
            })()
            .map_err(|error| error.to_string());
            let _ = sender.send(result);
        })?;
        receiver
            .await
            .map_err(|_| {
                BrowserError::Download("Native download startup acknowledgement was lost".into())
            })?
            .map_err(|error| {
                BrowserError::Download(format!("WebView2 could not start the download: {error}"))
            })
    }
    .await;
    if let Err(error) = started {
        release_active(&app, request_id);
        if let Err(cleanup) = finish_pending(&app, pending) {
            log::warn!("Could not cancel failed native startup {request_id}: {cleanup}");
        }
        match download_service::update_native_status(
            &db,
            request_id,
            "failed",
            None,
            None,
            Some(&error.to_string()),
            None,
            false,
        )
        .await
        {
            Ok(true) => {
                download_service::emit_download_status(
                    &db,
                    &app,
                    request_id,
                    serde_json::json!({ "id": request_id, "status": "failed", "can_resume": false, "error_msg": error.to_string() }),
                )
                .await;
            }
            Ok(false) => {}
            Err(persist_error) => {
                log::error!("Could not persist failed native startup {request_id}: {persist_error}")
            }
        }
        return Err(error);
    }
    drop_com_on_main_thread(&app, pending);
    Ok(true)
}

pub(super) fn reject(app: &AppHandle, request_id: &str) -> Result<bool, BrowserError> {
    let pending = {
        let mut downloads = lock(registry());
        let pending = downloads.pending.remove(request_id);
        if pending.is_some() {
            downloads.admission.release(request_id);
        }
        pending
    };
    let Some(pending) = pending else {
        return Ok(false);
    };
    finish_pending(app, pending)?;
    Ok(true)
}

pub(super) async fn control(
    app: &AppHandle,
    download_id: &str,
    control: DownloadControl,
) -> Result<bool, BrowserError> {
    let active = lock(registry())
        .active
        .get(download_id)
        .map(|download| (download.label.clone(), download.operation.clone()));
    let Some((label, operation)) = active else {
        return Ok(false);
    };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let Some(webview) = app.get_webview(&label) else {
        drop_com_on_main_thread(app, operation);
        return Err(BrowserError::WebviewNotFound { label });
    };
    webview
        .with_webview(move |_| unsafe {
            let result = match control {
                DownloadControl::Cancel => operation.get().Cancel(),
                DownloadControl::Pause => operation.get().Pause(),
                DownloadControl::Resume => operation.get().Resume(),
            };
            let _ = sender.send(result.map_err(|error| error.to_string()));
        })
        .map_err(BrowserError::from)?;
    receiver
        .await
        .map_err(|_| {
            BrowserError::Download("Native download control acknowledgement was lost".into())
        })?
        .map_err(|error| {
            BrowserError::Download(format!("WebView2 could not control the download: {error}"))
        })?;
    Ok(true)
}

fn finish_pending(app: &AppHandle, pending: PendingNativeDownload) -> Result<(), BrowserError> {
    let label = pending.label.clone();
    let Some(webview) = app.get_webview(&label) else {
        drop_com_on_main_thread(app, pending);
        return Err(BrowserError::WebviewNotFound { label });
    };
    let args = pending.args;
    let deferral = pending.deferral;
    let operation = pending.operation;
    if let Err(error) = webview.with_webview(move |_| unsafe {
        if let Err(error) = args.get().SetCancel(true) {
            log::warn!("Could not cancel native download deferral: {error}");
        }
        if let Err(error) = deferral.get().Complete() {
            log::warn!("Could not complete native download deferral: {error}");
        }
        drop(operation);
    }) {
        return Err(error.into());
    }
    Ok(())
}

#[derive(Debug)]
struct NativeStatusUpdate {
    status: &'static str,
    can_resume: bool,
    error: Option<String>,
    received: Option<i64>,
    total: Option<i64>,
}

impl NativeStatusUpdate {
    fn source_tab_closed() -> Self {
        Self {
            status: "failed",
            can_resume: false,
            error: Some("The source tab was closed".into()),
            received: None,
            total: None,
        }
    }

    fn is_terminal(&self) -> bool {
        self.status != "paused" && !self.can_resume
    }
}

async fn apply_native_status_update(
    db: &SqlitePool,
    id: &str,
    destination: &str,
    transfer_file: &mut NativeDownloadFile,
    update: &mut NativeStatusUpdate,
) -> Result<bool, BrowserError> {
    let publication = if update.status == "finished" {
        let pre_publish_error = |error: BrowserError| -> String {
            match error {
                BrowserError::Download(code) => code,
                other => other.to_string(),
            }
        };
        if let Err(error) = validate_downloaded_archive_magic_for(
            transfer_file.staging_path(),
            Path::new(destination),
        ) {
            update.status = "failed";
            update.can_resume = false;
            update.error = Some(pre_publish_error(error));
            None
        } else {
            match transfer_file.publish() {
                Ok(publication) => Some(publication),
                Err(error) => {
                    update.status = "failed";
                    update.can_resume = false;
                    update.error = Some(pre_publish_error(error));
                    None
                }
            }
        }
    } else {
        None
    };
    let applied = download_service::update_native_status(
        db,
        id,
        update.status,
        update.received,
        update.total,
        update.error.as_deref(),
        (update.status == "finished").then_some(destination),
        update.can_resume,
    )
    .await;
    if !matches!(applied, Ok(true)) {
        if let Some(publication) = publication {
            if let Err(restore_error) = transfer_file.restore_publication(&publication) {
                download_service::update_native_status(
                    db,
                    id,
                    "failed",
                    update.received,
                    update.total,
                    Some(&restore_error.to_string()),
                    Some(destination),
                    false,
                )
                .await
                .map_err(|persist_error| {
                    BrowserError::Download(format!(
                        "{restore_error}; could not persist owned recovery path: {persist_error}"
                    ))
                })?;
                return Err(restore_error);
            }
        }
    }
    applied
}

async fn persist_native_updates(
    app: AppHandle,
    db: SqlitePool,
    id: String,
    mut transfer_file: NativeDownloadFile,
    has_gamebanana_provenance: bool,
    mut updates: tokio::sync::mpsc::UnboundedReceiver<NativeStatusUpdate>,
) {
    let destination = transfer_file.destination().to_string_lossy().into_owned();
    while let Some(mut update) = updates.recv().await {
        if !is_active(&id) {
            break;
        }
        let applied =
            apply_native_status_update(&db, &id, &destination, &mut transfer_file, &mut update)
                .await;
        match applied {
            Ok(true) => {}
            Ok(false) => {
                release_active(&app, &id);
                break;
            }
            Err(error) => {
                log::error!("Could not persist native download status {id}: {error}");
                if let Err(cancel_error) = control(&app, &id, DownloadControl::Cancel).await {
                    log::warn!("Could not stop native download {id}: {cancel_error}");
                }
                release_active(&app, &id);
                if let Err(persist_error) = download_service::update_native_status(
                    &db,
                    &id,
                    "failed",
                    None,
                    None,
                    Some(&error.to_string()),
                    None,
                    false,
                )
                .await
                {
                    log::error!("Could not persist failed native download {id}: {persist_error}");
                }
                download_service::emit_download_status(
                    &db,
                    &app,
                    &id,
                    serde_json::json!({ "id": id, "status": "failed", "can_resume": false, "error_msg": error.to_string() }),
                )
                .await;
                break;
            }
        }
        if has_gamebanana_provenance && update.status == "finished" {
            let hash_path = destination.clone();
            let content_hash = tokio::task::spawn_blocking(move || {
                download_service::gamebanana_source_signature(Path::new(&hash_path))
                    .map(|(_, hash)| hash)
            })
            .await
            .ok()
            .flatten();
            if let Some(hash) = content_hash {
                if let Err(error) =
                    download_service::store_gamebanana_content_hash(&db, &id, &hash).await
                {
                    log::warn!("Could not store optional native download provenance {id}: {error}");
                }
            }
        }
        let terminal = update.is_terminal();
        if terminal {
            release_active(&app, &id);
        }
        download_service::emit_download_status(
            &db,
            &app,
            &id,
            serde_json::json!({
                "id": id, "status": update.status, "error_msg": update.error,
                "file_path": (update.status == "finished").then_some(destination.as_str()), "can_resume": update.can_resume,
            }),
        )
        .await;
        if terminal {
            break;
        }
    }
}

fn attach_operation_events(
    operation: &ICoreWebView2DownloadOperation,
    app: AppHandle,
    db: SqlitePool,
    download_id: String,
    transfer_file: NativeDownloadFile,
    has_gamebanana_provenance: bool,
) -> windows::core::Result<tokio::sync::mpsc::UnboundedSender<NativeStatusUpdate>> {
    let (sender, updates) = tokio::sync::mpsc::unbounded_channel();
    let close_sender = sender.clone();
    tauri::async_runtime::spawn(persist_native_updates(
        app.clone(),
        db,
        download_id.clone(),
        transfer_file,
        has_gamebanana_provenance,
        updates,
    ));
    unsafe {
        let last_progress_emission = Arc::new(Mutex::new(None));
        let progress_app = app.clone();
        let progress_id = download_id.clone();
        let progress_emission = last_progress_emission.clone();
        let progress = BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
            let Some(operation) = operation else {
                return Ok(());
            };
            emit_native_progress(&progress_app, &progress_id, &operation, &progress_emission);
            Ok(())
        }));
        let mut progress_token = 0;
        operation.add_BytesReceivedChanged(&progress, &mut progress_token)?;

        let eta_app = app.clone();
        let eta_id = download_id.clone();
        let eta_emission = last_progress_emission.clone();
        let eta = EstimatedEndTimeChangedEventHandler::create(Box::new(move |operation, _| {
            let Some(operation) = operation else {
                return Ok(());
            };
            emit_native_progress(&eta_app, &eta_id, &operation, &eta_emission);
            Ok(())
        }));
        let mut eta_token = 0;
        operation.add_EstimatedEndTimeChanged(&eta, &mut eta_token)?;

        let state = StateChangedEventHandler::create(Box::new(move |operation, _| {
            let Some(operation) = operation else {
                return Ok(());
            };
            let mut native_state = Default::default();
            operation.State(&mut native_state)?;
            let (status, can_resume, error) = native_outcome(&operation, native_state);
            let received = bytes_received(&operation);
            let total = total_bytes(&operation);
            if sender
                .send(NativeStatusUpdate {
                    status,
                    can_resume,
                    error,
                    received: Some(received),
                    total,
                })
                .is_err()
            {
                log::debug!("Native download status arrived after its writer finished");
            }
            Ok(())
        }));
        let mut state_token = 0;
        operation.add_StateChanged(&state, &mut state_token)?;
    }
    Ok(close_sender)
}

fn emit_native_progress(
    app: &AppHandle,
    download_id: &str,
    operation: &ICoreWebView2DownloadOperation,
    last_emission: &Mutex<Option<Instant>>,
) {
    if !claim_progress_emission(last_emission, Instant::now()) {
        return;
    }
    let _ = app.emit(
        "browser:download-progress",
        serde_json::json!({
            "id": download_id,
            "bytes_received": bytes_received(operation),
            "bytes_total": total_bytes(operation),
            "eta": read_uri(|value| unsafe { operation.EstimatedEndTime(value) }).ok(),
        }),
    );
}

fn claim_progress_emission(last_emission: &Mutex<Option<Instant>>, now: Instant) -> bool {
    let mut last_emission = lock(last_emission);
    if last_emission.is_some_and(|last| now.duration_since(last) < NATIVE_PROGRESS_EMIT_INTERVAL) {
        return false;
    }
    *last_emission = Some(now);
    true
}

fn map_native_interrupt_reason(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> &'static str {
    if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT {
        "download.timeout"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN
    {
        "download.offline"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN
    {
        "download.access_denied"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT {
        "download.not_found"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM
    {
        "download.server"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
    {
        "download.antivirus_blocked"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TRANSIENT_ERROR
    {
        "download.file_locked"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE {
        "download.disk_full"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE {
        "download.too_large"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH
    {
        "download.corrupt_archive"
    } else {
        "download.failed"
    }
}

fn native_outcome(
    operation: &ICoreWebView2DownloadOperation,
    state: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_STATE,
) -> (&'static str, bool, Option<String>) {
    if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
        return ("in_progress", true, None);
    }
    if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
        return ("finished", false, None);
    }
    let mut reason = Default::default();
    let _ = unsafe { operation.InterruptReason(&mut reason) };
    let can_resume = can_resume(operation);
    if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
        return ("paused", can_resume, None);
    }
    if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
        return ("canceled", false, None);
    }
    (
        "failed",
        can_resume,
        Some(map_native_interrupt_reason(reason).to_string()),
    )
}

fn filename_for(operation: &ICoreWebView2DownloadOperation, source_url: &str) -> Option<String> {
    read_uri(|value| unsafe { operation.ContentDisposition(value) })
        .ok()
        .and_then(|disposition| super::content_disposition_filename(&disposition))
        .or_else(|| {
            reqwest::Url::parse(source_url)
                .ok()?
                .path_segments()?
                .next_back()
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned)
        })
}

fn bytes_received(operation: &ICoreWebView2DownloadOperation) -> i64 {
    let mut bytes = 0;
    let _ = unsafe { operation.BytesReceived(&mut bytes) };
    bytes
}

fn total_bytes(operation: &ICoreWebView2DownloadOperation) -> Option<i64> {
    let mut bytes = -1;
    let _ = unsafe { operation.TotalBytesToReceive(&mut bytes) };
    (bytes >= 0).then_some(bytes)
}

fn can_resume(operation: &ICoreWebView2DownloadOperation) -> bool {
    let mut can_resume = BOOL(0);
    unsafe { operation.CanResume(&mut can_resume) }.is_ok() && can_resume.as_bool()
}

fn read_uri(
    read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    let result = unsafe { value.to_string() };
    if !value.is_null() {
        unsafe { CoTaskMemFree(Some(value.0.cast())) };
    }
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn terminal_sql_failure_restores_and_retains_the_owned_payload() {
        let db = crate::test_utils::init_test_db().await.pool;
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("pack.zip");
        let mut transfer = NativeDownloadFile::new(&destination).unwrap();
        let staging = transfer.staging_path().to_path_buf();
        std::fs::write(&staging, b"PK\x03\x04payload").unwrap();
        let id = download_service::create_download(
            &db,
            "game-1",
            None,
            "pack.zip",
            "https://example.test/pack.zip",
            &staging.to_string_lossy(),
        )
        .await
        .unwrap();
        sqlx::query("CREATE TRIGGER fail_native_finish BEFORE UPDATE OF status ON browser_downloads WHEN NEW.status = 'finished' BEGIN SELECT RAISE(ABORT, 'injected failure'); END")
                .execute(&db).await.unwrap();
        let mut update = NativeStatusUpdate {
            status: "finished",
            can_resume: false,
            error: None,
            received: Some(7),
            total: Some(7),
        };
        assert!(apply_native_status_update(
            &db,
            &id,
            &destination.to_string_lossy(),
            &mut transfer,
            &mut update
        )
        .await
        .is_err());
        drop(transfer);
        assert!(!destination.exists());
        assert_eq!(std::fs::read(&staging).unwrap(), b"PK\x03\x04payload");
        let row = download_service::list_downloads(&db, "game-1")
            .await
            .unwrap()
            .remove(0);
        assert_eq!(row.file_path.as_deref(), staging.to_str());
    }

    #[tokio::test]
    async fn closure_queued_after_publication_cannot_orphan_the_finished_file() {
        let db = crate::test_utils::init_test_db().await.pool;
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("pack.zip");
        let mut transfer = NativeDownloadFile::new(&destination).unwrap();
        std::fs::write(transfer.staging_path(), b"PK\x03\x04payload").unwrap();
        let id = download_service::create_download(
            &db,
            "game-1",
            None,
            "pack.zip",
            "https://example.test/pack.zip",
            &transfer.staging_path().to_string_lossy(),
        )
        .await
        .unwrap();
        download_service::update_native_status(
            &db,
            &id,
            "in_progress",
            Some(0),
            Some(7),
            None,
            None,
            true,
        )
        .await
        .unwrap();

        let mut barrier = db.begin().await.unwrap();
        sqlx::query("UPDATE browser_downloads SET bytes_received = 0 WHERE id = ?")
            .bind(&id)
            .execute(&mut *barrier)
            .await
            .unwrap();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        sender
            .send(NativeStatusUpdate {
                status: "finished",
                can_resume: false,
                error: None,
                received: Some(7),
                total: Some(7),
            })
            .unwrap();
        let worker_db = db.clone();
        let worker_id = id.clone();
        let final_path = destination.to_string_lossy().into_owned();
        let worker = tokio::spawn(async move {
            while let Some(mut update) = receiver.recv().await {
                assert!(apply_native_status_update(
                    &worker_db,
                    &worker_id,
                    &final_path,
                    &mut transfer,
                    &mut update
                )
                .await
                .unwrap());
                if update.is_terminal() {
                    break;
                }
            }
        });
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !destination.exists() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "Native publication did not reach the SQL barrier"
            );
            tokio::task::yield_now().await;
        }
        sender
            .send(NativeStatusUpdate::source_tab_closed())
            .unwrap();
        assert!(!worker.is_finished());
        barrier.commit().await.unwrap();
        worker.await.unwrap();

        let row = download_service::list_downloads(&db, "game-1")
            .await
            .unwrap()
            .remove(0);
        assert_eq!(row.status, "finished");
        assert_eq!(row.file_path.as_deref(), destination.to_str());
        assert_eq!(std::fs::read(&destination).unwrap(), b"PK\x03\x04payload");
    }

    #[test]
    fn progress_emission_is_limited_to_ten_updates_per_second() {
        let emissions = Mutex::new(None);
        let start = Instant::now();

        assert!(claim_progress_emission(&emissions, start));
        assert!(!claim_progress_emission(
            &emissions,
            start + NATIVE_PROGRESS_EMIT_INTERVAL - Duration::from_millis(1),
        ));
        assert!(claim_progress_emission(
            &emissions,
            start + NATIVE_PROGRESS_EMIT_INTERVAL,
        ));
    }
}
