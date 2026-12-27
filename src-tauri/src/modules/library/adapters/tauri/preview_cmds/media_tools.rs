use super::{run_exempt_suppressed_folder_mutation, FolderMutationOutput};
use crate::modules::library::application::mods::preview_ops::save_encoded_mod_preview_image_inner;
use crate::modules::library::application::mods::preview_optimizer::{
    compute_preview_optimize_plan, run_preview_optimize, PreviewOptimizeConfig,
    PreviewOptimizePlanDto, PreviewOptimizeProgressPayload, PreviewOptimizeSummaryDto,
    PreviewOptimizerState, PROGRESS_EVENT,
};
use crate::modules::library::application::mods::screenshot_capture::{
    capture_cache_dir, cleanup_stale_staged_captures, current_capture_status,
    prepare_staged_screenshot_for_import, start_capture_session, stop_capture_session,
    ScreenshotCaptureState, ScreenshotCaptureStatusDto, STAGED_MAX_AGE,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_mod_target_path;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, State};

#[tauri::command]
#[specta::specta]
pub fn start_screenshot_capture(
    app: AppHandle,
    game_id: String,
    mod_path: String,
    watch_dir: Option<String>,
    config: State<'_, ConfigService>,
    state: State<'_, ScreenshotCaptureState>,
) -> Result<ScreenshotCaptureStatusDto, AppError> {
    let app_cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|err| AppError::Io(format!("Failed to resolve cache directory: {err}")))?;
    let stop_app = app.clone();
    let capture_app = app.clone();
    start_capture_session(
        &app_cache_dir,
        config.inner(),
        state.inner(),
        game_id,
        mod_path,
        watch_dir,
        move |reason| {
            let _ = stop_app.emit("preview:screenshot-capture-stopped", reason);
        },
        move |payload| {
            let _ = capture_app.emit("preview:screenshot-captured", payload);
        },
    )
}

/// Import a verified staged screenshot directly into the mod folder on the Rust side
/// and unconditionally delete the staged copy afterward.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn import_staged_screenshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, SqlitePool>,
    coordinator: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    mod_path: String,
    object_name: String,
    staged_path: String,
) -> Result<String, AppError> {
    let app_cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|err| AppError::Io(format!("Failed to resolve cache directory: {err}")))?;
    let cache_dir = capture_cache_dir(&app_cache_dir);
    let (validated_staged, encoded_webp) =
        prepare_staged_screenshot_for_import(&cache_dir, std::path::Path::new(&staged_path))?;

    let result = async {
        let validated_mod = validate_mod_target_path(config.inner(), &game_id, &mod_path)?;
        let name = if object_name.trim().is_empty() {
            "Mod".to_string()
        } else {
            object_name
        };

        run_exempt_suppressed_folder_mutation(
            &app,
            config.inner(),
            pool.inner(),
            coordinator.inner(),
            watcher.inner(),
            &game_id,
            &validated_mod,
            MutationExemption::PreviewFile,
            || Ok(()),
            move |mod_root| {
                let saved = save_encoded_mod_preview_image_inner(mod_root, &name, &encoded_webp)?;
                let echo_path = PathBuf::from(&saved);
                Ok(FolderMutationOutput {
                    value: saved,
                    echo_paths: vec![echo_path],
                })
            },
        )
        .await
    }
    .await;

    let _ = std::fs::remove_file(&validated_staged);
    result
}

#[tauri::command]
#[specta::specta]
pub fn stop_screenshot_capture(
    app: AppHandle,
    state: State<'_, ScreenshotCaptureState>,
) -> Result<(), AppError> {
    stop_capture_session(state.inner());
    if let Ok(app_cache_dir) = app.path().app_cache_dir() {
        cleanup_stale_staged_captures(&capture_cache_dir(&app_cache_dir), STAGED_MAX_AGE);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn get_screenshot_capture_status(
    state: State<'_, ScreenshotCaptureState>,
) -> Result<ScreenshotCaptureStatusDto, AppError> {
    current_capture_status(state.inner())
}

#[tauri::command]
#[specta::specta]
pub async fn preview_optimize_plan(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: PreviewOptimizeConfig,
) -> Result<PreviewOptimizePlanDto, AppError> {
    let cfg_service = app.state::<ConfigService>();
    let mods_root = cfg_service
        .mods_root_for(&config.game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game mods root '{}'", config.game_id)))?;
    let safe_mode = cfg_service
        .get_settings()
        .safety
        .runtime_safe_mode_for(&config.game_id);
    let unsafe_roots = crate::modules::duplicates::api::load_unsafe_mod_roots(
        pool.inner(),
        &mods_root,
        &config.game_id,
        safe_mode,
    )
    .await;
    let max_dim = config.clamped_max_dimension();
    let reoptimize = config.reoptimize;

    tokio::task::spawn_blocking(move || {
        compute_preview_optimize_plan(&mods_root, max_dim, reoptimize, &unsafe_roots)
    })
    .await
    .map_err(|err| AppError::Internal(format!("Optimizer plan task failed: {err}")))?
}

#[tauri::command]
#[specta::specta]
pub async fn preview_optimize_run(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    state: State<'_, PreviewOptimizerState>,
    config: PreviewOptimizeConfig,
) -> Result<PreviewOptimizeSummaryDto, AppError> {
    let cfg_service = app.state::<ConfigService>();
    let mods_root = cfg_service
        .mods_root_for(&config.game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game mods root '{}'", config.game_id)))?;
    let safe_mode = cfg_service
        .get_settings()
        .safety
        .runtime_safe_mode_for(&config.game_id);
    let unsafe_roots: HashSet<PathBuf> = crate::modules::duplicates::api::load_unsafe_mod_roots(
        pool.inner(),
        &mods_root,
        &config.game_id,
        safe_mode,
    )
    .await;
    let data_dir = if config.create_backup {
        Some(
            app.path()
                .app_data_dir()
                .map_err(|err| AppError::Io(format!("Failed to resolve app data dir: {err}")))?,
        )
    } else {
        None
    };
    let watcher_state = app.state::<WatcherState>();
    let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
    let _op_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::PreviewFile)
        .await?;
    let progress_app = app.clone();
    run_preview_optimize(
        state.inner(),
        watcher_state.inner(),
        &mods_root,
        &unsafe_roots,
        data_dir.as_deref(),
        config,
        move |payload: PreviewOptimizeProgressPayload<'_>| {
            let _ = progress_app.emit(PROGRESS_EVENT, payload);
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub fn preview_optimize_cancel(state: State<'_, PreviewOptimizerState>) -> Result<(), AppError> {
    state.cancel_flag.store(true, Ordering::Release);
    Ok(())
}
