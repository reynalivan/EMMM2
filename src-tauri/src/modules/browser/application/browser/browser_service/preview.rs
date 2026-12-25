//! Capturing a lightweight freeze-frame snapshot of an embedded browser tab.
//!
//! Windows WebView2 child HWNDs always render above the main webview's DOM
//! regardless of CSS z-index (the Win32 airspace constraint). Capturing a fast
//! JPEG preview right before hiding the child webview allows modals, menus, and
//! popovers to layer cleanly over the visible page instead of a blank void.

use tauri::AppHandle;

use crate::shared::errors::BrowserError;

#[cfg(target_os = "windows")]
const MAX_PREVIEW_BYTES: usize = 8 * 1024 * 1024;
#[cfg(target_os = "windows")]
const CAPTURE_PREVIEW_TIMEOUT_MS: u64 = 600;
#[cfg(target_os = "windows")]
const DATA_URL_PREFIX: &str = "data:image/jpeg;base64,";

/// Capture the current visual frame of an embedded browser tab as a JPEG data URL.
///
/// Returns `Ok(None)` for `gb-auth-*` tabs (to avoid snapshotting login/2FA fields
/// into the main DOM), when capture is unsupported, when another capture is already
/// in flight, or when WebView2 does not respond within the timeout budget.
pub async fn capture_tab_preview(
    app: AppHandle,
    label: &str,
) -> Result<Option<String>, BrowserError> {
    if !is_previewable_tab_label(label) {
        return Ok(None);
    }

    #[cfg(target_os = "windows")]
    {
        windows_impl::capture_tab_preview(&app, label).await
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Ok(None)
    }
}

pub(super) fn is_allowed_tab_label(label: &str) -> bool {
    label.starts_with("browser-tab-") || label.starts_with("gb-auth-")
}

fn is_previewable_tab_label(label: &str) -> bool {
    label.starts_with("browser-tab-")
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    use tauri::{AppHandle, Manager};
    use tokio::sync::oneshot;
    use webview2_com::CapturePreviewCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};

    use super::{CAPTURE_PREVIEW_TIMEOUT_MS, DATA_URL_PREFIX, MAX_PREVIEW_BYTES};
    use crate::shared::errors::BrowserError;

    static CAPTURE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

    struct CaptureGuard;

    impl Drop for CaptureGuard {
        fn drop(&mut self) {
            CAPTURE_IN_FLIGHT.store(false, Ordering::Release);
        }
    }

    pub(super) async fn capture_tab_preview(
        app: &AppHandle,
        label: &str,
    ) -> Result<Option<String>, BrowserError> {
        if CAPTURE_IN_FLIGHT.swap(true, Ordering::AcqRel) {
            log::debug!("Skipping overlapping CapturePreview for {label}");
            return Ok(None);
        }
        let _guard = CaptureGuard;

        let Some(window) = app.get_window("main") else {
            return Ok(None);
        };
        let Some(webview) = window.get_webview(label) else {
            return Ok(None);
        };

        let (sender, receiver) = oneshot::channel::<Option<String>>();
        let sender = Arc::new(Mutex::new(Some(sender)));

        let invoke_result = webview.with_webview(move |native| unsafe {
            let Ok(core) = native.controller().CoreWebView2() else {
                log::debug!("CapturePreview skipped: CoreWebView2 unavailable");
                complete(&sender, None);
                return;
            };
            let Ok(stream) = CreateStreamOnHGlobal(HGLOBAL::default(), true) else {
                log::debug!("CapturePreview skipped: CreateStreamOnHGlobal failed");
                complete(&sender, None);
                return;
            };

            let callback_sender = sender.clone();
            let callback_stream = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
                let encoded = match result {
                    Ok(()) => read_stream_bytes(&callback_stream)
                        .map(|bytes| encode_jpeg_data_url(&bytes)),
                    Err(error) => {
                        log::debug!("CapturePreview failed: {error}");
                        None
                    }
                };
                complete(&callback_sender, encoded);
                Ok(())
            }));

            if let Err(error) = core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
                &stream,
                &handler,
            ) {
                log::debug!("CapturePreview invoke failed: {error}");
                complete(&sender, None);
            }
        });

        if let Err(error) = invoke_result {
            log::debug!("CapturePreview with_webview failed for {label}: {error}");
            return Ok(None);
        }

        match tokio::time::timeout(Duration::from_millis(CAPTURE_PREVIEW_TIMEOUT_MS), receiver)
            .await
        {
            Ok(Ok(preview)) => Ok(preview),
            Ok(Err(_)) => {
                log::debug!("CapturePreview channel dropped for {label}");
                Ok(None)
            }
            Err(_) => {
                log::debug!(
                    "CapturePreview timed out for {label} after {CAPTURE_PREVIEW_TIMEOUT_MS}ms"
                );
                Ok(None)
            }
        }
    }

    fn encode_jpeg_data_url(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(DATA_URL_PREFIX.len() + bytes.len().div_ceil(3) * 4);
        out.push_str(DATA_URL_PREFIX);
        STANDARD.encode_string(bytes, &mut out);
        out
    }

    unsafe fn read_stream_bytes(stream: &IStream) -> Option<Vec<u8>> {
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME).ok()?;
        let total_size = usize::try_from(stat.cbSize).ok()?;
        if total_size == 0 || total_size > MAX_PREVIEW_BYTES {
            return None;
        }

        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;

        let mut buffer = vec![0u8; total_size];
        let mut offset = 0usize;
        while offset < total_size {
            let mut bytes_read = 0u32;
            let remaining = (total_size - offset).min(u32::MAX as usize) as u32;
            let hr = stream.Read(
                buffer.as_mut_ptr().add(offset).cast(),
                remaining,
                Some(&mut bytes_read),
            );
            if hr.is_err() || bytes_read == 0 {
                log::debug!("CapturePreview stream read incomplete ({offset}/{total_size} bytes)");
                return None;
            }
            offset += bytes_read as usize;
        }
        Some(buffer)
    }

    fn complete(
        sender: &Arc<Mutex<Option<oneshot::Sender<Option<String>>>>>,
        value: Option<String>,
    ) {
        if let Ok(mut guard) = sender.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_allowed_tab_label, is_previewable_tab_label};

    #[test]
    fn allows_only_browser_and_auth_tab_labels() {
        assert!(is_allowed_tab_label("browser-tab-12345678"));
        assert!(is_allowed_tab_label("gb-auth-abcdef12"));
        assert!(!is_allowed_tab_label("main"));
        assert!(!is_allowed_tab_label("overlay"));
        assert!(!is_allowed_tab_label(""));
    }

    #[test]
    fn excludes_auth_tabs_from_preview_capture() {
        assert!(is_previewable_tab_label("browser-tab-12345678"));
        assert!(!is_previewable_tab_label("gb-auth-abcdef12"));
        assert!(!is_previewable_tab_label("main"));
    }
}
