use crate::modules::games::{
    application::{executable_discovery::*, executable_profiles},
    domain::executable::*,
};
use crate::shared::errors::AppError;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Instant,
};
use tokio::sync::Semaphore;

#[cfg(test)]
#[path = "executable_cmds_tests.rs"]
mod tests;

fn worker() -> &'static Arc<Semaphore> {
    static WORKER: OnceLock<Arc<Semaphore>> = OnceLock::new();
    WORKER.get_or_init(|| Arc::new(Semaphore::new(1)))
}

fn active_cancel_flag() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    static ACTIVE_CANCEL: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();
    ACTIVE_CANCEL.get_or_init(|| Mutex::new(None))
}

fn replace_active_cancel_flag(next: Option<Arc<AtomicBool>>) {
    let mut guard = crate::shared::sync::lock(active_cancel_flag());
    if let Some(previous) = guard.take() {
        previous.store(true, Ordering::Relaxed);
    }
    *guard = next;
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_game_executable_discovery() -> Result<(), AppError> {
    replace_active_cancel_flag(None);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn discover_game_executables(
    request: DiscoverGameExecutablesRequest,
) -> Result<GameExecutableDiscoveryResult, AppError> {
    let permit = worker().clone().try_acquire_owned().map_err(|_| {
        AppError::Validation(
            "Executable detection is already running. Try again when it finishes.".into(),
        )
    })?;
    let cancel_flag = Arc::new(AtomicBool::new(false));
    replace_active_cancel_flag(Some(Arc::clone(&cancel_flag)));

    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        struct ClearCancelOnDrop;
        impl Drop for ClearCancelOnDrop {
            fn drop(&mut self) {
                let mut guard = crate::shared::sync::lock(active_cancel_flag());
                *guard = None;
            }
        }
        let _clear = ClearCancelOnDrop;

        validate_request(&request)?;
        let mut context = DiscoveryContext::with_cancellation(
            request.game_types,
            Instant::now(),
            Some(cancel_flag),
        );
        #[cfg(windows)]
        crate::modules::games::adapters::executable_registry::collect_hoyoplay(
            &mut context,
            &crate::modules::games::adapters::executable_registry::WindowsRegistry,
        );
        discover_configuration(
            &mut context,
            DiscoveryLocations {
                roaming: std::env::var_os("APPDATA").map(PathBuf::from),
                xxmi_roots: request.xxmi_roots.into_iter().map(PathBuf::from).collect(),
            },
        );
        Ok(context.finish())
    })
    .await?
}

#[tauri::command]
#[specta::specta]
pub async fn validate_game_executable(
    request: ValidateGameExecutableRequest,
) -> Result<GameExecutableCandidate, AppError> {
    // Share capacity with discovery, including after a caller drops its future.
    let permit = worker().clone().try_acquire_owned().map_err(|_| {
        AppError::Validation(
            "Executable detection is already running. Try again when it finishes.".into(),
        )
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        executable_profiles::validate_game_executable(request.game_type, &request.executable_path)
    })
    .await?
}

#[tauri::command]
#[specta::specta]
pub async fn resolve_loader_root_cmd(
    path: String,
) -> Result<crate::modules::games::application::loader_root_resolver::LoaderRootResolution, AppError>
{
    tokio::task::spawn_blocking(move || {
        crate::modules::games::application::loader_root_resolver::resolve_loader_root(&path)
    })
    .await
    .map_err(|error| AppError::Internal(format!("Loader root resolution task failed: {error}")))
}
