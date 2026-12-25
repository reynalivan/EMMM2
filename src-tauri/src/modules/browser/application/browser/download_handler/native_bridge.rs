use std::path::Path;

use sqlx::SqlitePool;
use tauri::AppHandle;

use crate::shared::errors::BrowserError;

#[cfg(target_os = "windows")]
use super::native_windows;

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
