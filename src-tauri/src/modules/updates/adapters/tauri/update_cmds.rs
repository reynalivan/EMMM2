use crate::shared::errors::AppError;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{ipc::Channel, AppHandle};
use tauri_plugin_updater::UpdaterExt;

static APP_UPDATE_INSTALL_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct AppUpdateInstallGuard<'a> {
    in_progress: &'a AtomicBool,
}

impl<'a> AppUpdateInstallGuard<'a> {
    fn acquire(in_progress: &'a AtomicBool) -> Result<Self, AppError> {
        in_progress
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                AppError::Validation(
                    "An application update installation is already in progress".to_string(),
                )
            })?;
        Ok(Self { in_progress })
    }
}

impl Drop for AppUpdateInstallGuard<'_> {
    fn drop(&mut self) {
        self.in_progress.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateInfo {
    pub version: String,
    pub current_version: String,
    pub body: Option<String>,
    pub can_self_update: bool,
    pub install_dir: String,
    pub manual_update_reason: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(tag = "event", content = "data")]
pub enum AppUpdateProgress {
    Started {
        #[serde(rename = "contentLength")]
        content_length: Option<u64>,
    },
    Progress {
        #[serde(rename = "chunkLength")]
        chunk_length: u64,
    },
    Finished,
}

fn app_update_error(action: &str, error: tauri_plugin_updater::Error) -> AppError {
    AppError::Internal(format!("App update {action} failed: {error}"))
}

fn send_app_update_progress(channel: &Channel<AppUpdateProgress>, event: AppUpdateProgress) {
    if let Err(error) = channel.send(event) {
        log::warn!("Could not report app update progress: {error}");
    }
}

#[specta::specta]
#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<Option<AppUpdateInfo>, AppError> {
    let updater = app
        .updater()
        .map_err(|error| app_update_error("initialization", error))?;
    let update = updater
        .check()
        .await
        .map_err(|error| app_update_error("check", error))?;

    let Some(update) = update else {
        return Ok(None);
    };
    let writability = tokio::task::spawn_blocking(
        crate::modules::updates::application::writability::probe_current_install_writability,
    )
    .await
    .map_err(|error| AppError::Internal(format!("Install writability probe failed: {error}")))?;
    Ok(Some(AppUpdateInfo {
        version: update.version,
        current_version: update.current_version,
        body: update.body,
        can_self_update: writability.writable,
        install_dir: writability.install_dir,
        manual_update_reason: writability.reason,
    }))
}

fn verify_expected_update_version(
    expected_version: Option<&str>,
    actual_version: &str,
) -> Result<(), AppError> {
    if let Some(expected) = expected_version.map(str::trim).filter(|v| !v.is_empty()) {
        if expected != actual_version {
            return Err(AppError::Validation(format!(
                "Update version changed from {expected} to {actual_version}. Please review the latest release notes before installing."
            )));
        }
    }
    Ok(())
}

async fn ensure_no_active_mutations(
    coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
) -> Result<crate::platform::fs::operation_lock::OpGuard, AppError> {
    coordinator.inner_lock().acquire().await
}

fn post_install_restart_blocked_error(error: &AppError) -> AppError {
    AppError::Internal(format!(
        "The application update is already installed on disk, but EMMM could not restart because active operations are still running ({error}). Restart EMMM once active operations finish."
    ))
}

#[specta::specta]
#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    expected_version: Option<String>,
    on_progress: Channel<AppUpdateProgress>,
    mutations: tauri::State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<(), AppError> {
    let _install_guard = AppUpdateInstallGuard::acquire(&APP_UPDATE_INSTALL_IN_PROGRESS)?;
    let writability = tokio::task::spawn_blocking(
        crate::modules::updates::application::writability::probe_current_install_writability,
    )
    .await
    .map_err(|error| AppError::Internal(format!("Install writability probe failed: {error}")))?;
    if !writability.writable {
        let reason = writability.reason.unwrap_or_else(|| {
            format!(
                "Install folder is not writable: {}",
                writability.install_dir
            )
        });
        return Err(AppError::Validation(format!(
            "Cannot self-update in place ({reason}). Move EMMM to a writable folder or download the installer manually."
        )));
    }
    // Fail fast if a disk or collection mutation is currently in progress.
    drop(ensure_no_active_mutations(mutations.inner()).await?);
    let updater = app
        .updater()
        .map_err(|error| app_update_error("initialization", error))?;
    let update = updater
        .check()
        .await
        .map_err(|error| app_update_error("check", error))?
        .ok_or_else(|| AppError::NotFound("No application update is available".to_string()))?;
    verify_expected_update_version(expected_version.as_deref(), &update.version)?;

    let download_channel = on_progress.clone();
    let finished_channel = on_progress;
    let mut started = false;
    update
        .download_and_install(
            move |chunk_length, content_length| {
                if !started {
                    send_app_update_progress(
                        &download_channel,
                        AppUpdateProgress::Started { content_length },
                    );
                    started = true;
                }
                send_app_update_progress(
                    &download_channel,
                    AppUpdateProgress::Progress {
                        chunk_length: chunk_length as u64,
                    },
                );
            },
            move || {
                send_app_update_progress(&finished_channel, AppUpdateProgress::Finished);
            },
        )
        .await
        .map_err(|error| app_update_error("installation", error))?;

    // Hold the mutation lock across restart so no new filesystem operation begins mid-exit.
    let _restart_guard = ensure_no_active_mutations(mutations.inner())
        .await
        .map_err(|error| post_install_restart_blocked_error(&error))?;
    app.restart();
}

#[specta::specta]
#[tauri::command]
pub async fn verify_app_integrity(
) -> Result<crate::modules::updates::application::integrity::IntegrityVerificationResult, AppError>
{
    tokio::task::spawn_blocking(|| {
        let exe_path = std::env::current_exe()
            .map_err(|error| AppError::Internal(format!("Failed to locate executable: {error}")))?;
        let install_dir = exe_path.parent().ok_or_else(|| {
            AppError::Internal("Executable path has no parent directory.".to_string())
        })?;
        Ok(
            crate::modules::updates::application::integrity::verify_installation_integrity(
                install_dir,
            ),
        )
    })
    .await
    .map_err(|error| AppError::Internal(format!("Integrity check task failed: {error}")))?
}

#[cfg(test)]
mod install_admission_tests {
    use super::AppUpdateInstallGuard;
    use crate::shared::errors::AppError;
    use std::future::{pending, Future};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Barrier};
    use std::task::{Context, Waker};

    #[test]
    fn only_one_concurrent_install_is_admitted() {
        const CONTENDERS: usize = 4;
        let in_progress = Arc::new(AtomicBool::new(false));
        let start = Arc::new(Barrier::new(CONTENDERS));
        let attempted = Arc::new(Barrier::new(CONTENDERS));
        let jobs: Vec<_> = (0..CONTENDERS)
            .map(|_| {
                let in_progress = Arc::clone(&in_progress);
                let start = Arc::clone(&start);
                let attempted = Arc::clone(&attempted);
                std::thread::spawn(move || {
                    start.wait();
                    let guard = AppUpdateInstallGuard::acquire(&in_progress);
                    let admitted = guard.is_ok();
                    attempted.wait();
                    drop(guard);
                    admitted
                })
            })
            .collect();

        let admitted = jobs
            .into_iter()
            .map(|job| usize::from(job.join().expect("install admission contender panicked")))
            .sum::<usize>();
        assert_eq!(admitted, 1);
        assert!(AppUpdateInstallGuard::acquire(&in_progress).is_ok());
    }

    #[test]
    fn rejected_attempt_does_not_unlock_an_install() {
        let in_progress = AtomicBool::new(false);
        let guard = AppUpdateInstallGuard::acquire(&in_progress).expect("first install admitted");

        assert!(matches!(
            AppUpdateInstallGuard::acquire(&in_progress),
            Err(AppError::Validation(_))
        ));
        assert!(AppUpdateInstallGuard::acquire(&in_progress).is_err());
        drop(guard);

        let successor =
            AppUpdateInstallGuard::acquire(&in_progress).expect("successor install admitted");
        assert!(AppUpdateInstallGuard::acquire(&in_progress).is_err());
        drop(successor);
        assert!(AppUpdateInstallGuard::acquire(&in_progress).is_ok());
    }

    #[test]
    fn install_error_releases_admission_for_retry() {
        fn failing_install(in_progress: &AtomicBool) -> Result<(), AppError> {
            let _guard = AppUpdateInstallGuard::acquire(in_progress)?;
            Err(AppError::Internal("simulated updater error".to_string()))
        }

        let in_progress = AtomicBool::new(false);
        assert!(failing_install(&in_progress).is_err());
        assert!(AppUpdateInstallGuard::acquire(&in_progress).is_ok());
    }

    #[test]
    fn cancelled_install_future_releases_admission_for_retry() {
        let in_progress = AtomicBool::new(false);
        let mut install = Box::pin(async {
            let _guard = AppUpdateInstallGuard::acquire(&in_progress).expect("install admitted");
            pending::<()>().await;
        });
        let mut context = Context::from_waker(Waker::noop());

        assert!(install.as_mut().poll(&mut context).is_pending());
        assert!(AppUpdateInstallGuard::acquire(&in_progress).is_err());
        drop(install);
        assert!(AppUpdateInstallGuard::acquire(&in_progress).is_ok());
    }

    #[test]
    fn verify_expected_update_version_checks_mismatch() {
        assert!(super::verify_expected_update_version(Some("1.2.0"), "1.2.0").is_ok());
        assert!(super::verify_expected_update_version(Some("   "), "1.2.0").is_ok());
        assert!(super::verify_expected_update_version(None, "1.2.0").is_ok());
        assert!(matches!(
            super::verify_expected_update_version(Some("1.2.0"), "1.3.0"),
            Err(AppError::Validation(msg)) if msg.contains("Update version changed")
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ensure_no_active_mutations_blocks_when_operation_lock_is_held() {
        let coordinator =
            crate::modules::mutation::coordinator::MutationCoordinator::unconfigured();
        let active_guard = coordinator
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::WorkspaceConfiguration,
            )
            .await
            .expect("initial lock should acquire");

        let blocked = super::ensure_no_active_mutations(&coordinator).await;
        assert!(blocked.is_err());

        drop(active_guard);
        assert!(super::ensure_no_active_mutations(&coordinator)
            .await
            .is_ok());
    }

    #[test]
    fn post_install_restart_blocked_error_states_update_is_installed() {
        let error = super::post_install_restart_blocked_error(&AppError::Validation(
            "mutation lock busy".to_string(),
        ));
        assert!(matches!(
            error,
            AppError::Internal(msg)
                if msg.contains("already installed on disk") && msg.contains("Restart EMMM")
        ));
    }
}
