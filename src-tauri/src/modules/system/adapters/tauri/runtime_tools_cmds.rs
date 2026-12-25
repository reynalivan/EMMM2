use std::path::PathBuf;

use tauri::{AppHandle, Manager, State};

use crate::modules::games::api::domain::models::GameType;
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::system::application::frame_dump_inspector::{
    self, DeleteFrameDumpResultDto, FrameDumpReportDto, FrameDumpSummaryDto,
};
use crate::modules::system::application::runtime_config::{
    self, ManagedLibraryInstallResultDto, ManagedLibraryUpdateDto, RuntimeLibraryStatusDto,
    RuntimeToggleResultDto, RuntimeToggleTarget, ShadowingResolutionDto,
};
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;

fn resolve_game_roots(
    config: &ConfigService,
    game_id: &str,
) -> Result<(PathBuf, PathBuf, GameType), AppError> {
    config.with_settings(|settings| {
        let game = settings
            .games
            .iter()
            .find(|g| g.id == game_id)
            .ok_or_else(|| AppError::NotFound(format!("Game not found: {game_id}")))?;
        if game.instance_path.as_os_str().is_empty() {
            return Err(AppError::Validation(format!(
                "Importer root is not configured for game: {game_id}"
            )));
        }
        Ok((
            game.instance_path.clone(),
            game.mod_path.clone(),
            game.game_type,
        ))
    })
}

async fn record_runtime_history(
    app: &AppHandle,
    game_id: String,
    category: crate::modules::history::api::HistoryCategory,
    action_kind: &str,
    summary_text: String,
    params: serde_json::Value,
) {
    if let Some(pool) = app.try_state::<sqlx::SqlitePool>() {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                category,
                action_kind,
                summary_text,
            )
            .with_params(params.to_string()),
        )
        .await;
    }
}

#[specta::specta]
#[tauri::command]
pub async fn get_runtime_library_status(
    config: State<'_, ConfigService>,
    game_id: String,
) -> Result<RuntimeLibraryStatusDto, AppError> {
    let (importer_root, mods_root, _) = resolve_game_roots(&config, &game_id)?;
    tokio::task::spawn_blocking(move || {
        runtime_config::get_runtime_library_status(&importer_root, &mods_root)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn set_runtime_include_enabled(
    app: AppHandle,
    config: State<'_, ConfigService>,
    coordinator: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    target: RuntimeToggleTarget,
    enabled: bool,
) -> Result<RuntimeToggleResultDto, AppError> {
    let (importer_root, _, _) = resolve_game_roots(&config, &game_id)?;
    let _mutation_guard = coordinator
        .acquire_exempt(MutationExemption::WorkspaceConfiguration)
        .await?;
    let suppressor = watcher.suppressor.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _suppress_guard = suppressor.suppress_paths([&importer_root]);
        runtime_config::set_runtime_include_enabled(&importer_root, target, enabled)
    })
    .await??;
    record_runtime_history(
        &app,
        game_id,
        crate::modules::history::api::HistoryCategory::Tooling,
        "runtime-include-toggle",
        format!(
            "{} runtime include {target:?}",
            if enabled { "Enabled" } else { "Disabled" }
        ),
        serde_json::json!({ "target": format!("{target:?}"), "enabled": enabled }),
    )
    .await;
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn check_managed_library_updates(
    config: State<'_, ConfigService>,
    game_id: String,
) -> Result<Vec<ManagedLibraryUpdateDto>, AppError> {
    let (importer_root, mods_root, _) = resolve_game_roots(&config, &game_id)?;
    tokio::task::spawn_blocking(move || {
        runtime_config::check_managed_library_updates(Some(&importer_root), &mods_root)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn install_managed_runtime_library(
    app: AppHandle,
    config: State<'_, ConfigService>,
    coordinator: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    library_id: String,
) -> Result<ManagedLibraryInstallResultDto, AppError> {
    let (importer_root, mods_root, _) = resolve_game_roots(&config, &game_id)?;
    let _mutation_guard = coordinator
        .acquire_exempt(MutationExemption::WorkspaceConfiguration)
        .await?;
    let suppressor = watcher.suppressor.clone();
    let lib_for_job = library_id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _suppress_guard = suppressor.suppress_paths([&importer_root, &mods_root]);
        runtime_config::install_managed_helper_library(
            Some(&importer_root),
            &mods_root,
            &lib_for_job,
        )
    })
    .await??;
    record_runtime_history(
        &app,
        game_id,
        crate::modules::history::api::HistoryCategory::Tooling,
        "install-runtime-library",
        format!("Installed runtime library '{library_id}'"),
        serde_json::json!({ "library_id": library_id }),
    )
    .await;
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn resolve_shadowing_library(
    app: AppHandle,
    config: State<'_, ConfigService>,
    coordinator: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    relative_mod_ini_path: String,
) -> Result<ShadowingResolutionDto, AppError> {
    let (importer_root, mods_root, _) = resolve_game_roots(&config, &game_id)?;
    let _mutation_guard = coordinator
        .acquire_exempt(MutationExemption::WorkspaceConfiguration)
        .await?;
    let suppressor = watcher.suppressor.clone();
    let rel_for_job = relative_mod_ini_path.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _suppress_guard = suppressor.suppress_paths([&importer_root, &mods_root]);
        runtime_config::resolve_shadowing_library(&importer_root, &mods_root, &rel_for_job)
    })
    .await??;
    record_runtime_history(
        &app,
        game_id,
        crate::modules::history::api::HistoryCategory::Tooling,
        "resolve-shadowing-library",
        format!("Resolved shadowing library '{relative_mod_ini_path}'"),
        serde_json::json!({ "relative_mod_ini_path": relative_mod_ini_path }),
    )
    .await;
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn move_bundled_library_to_buffer_values(
    app: AppHandle,
    config: State<'_, ConfigService>,
    coordinator: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    relative_mod_ini_path: String,
) -> Result<runtime_config::BundledLibraryMoveDto, AppError> {
    let (importer_root, mods_root, _) = resolve_game_roots(&config, &game_id)?;
    let _mutation_guard = coordinator
        .acquire_exempt(MutationExemption::WorkspaceConfiguration)
        .await?;
    let suppressor = watcher.suppressor.clone();
    let rel_for_job = relative_mod_ini_path.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _suppress_guard = suppressor.suppress_paths([&importer_root, &mods_root]);
        runtime_config::move_bundled_library_to_buffer_values(
            &importer_root,
            &mods_root,
            &rel_for_job,
        )
    })
    .await??;
    record_runtime_history(
        &app,
        game_id,
        crate::modules::history::api::HistoryCategory::Tooling,
        "move-bundled-library",
        format!("Moved bundled library '{relative_mod_ini_path}' to BufferValues/"),
        serde_json::json!({
            "relative_mod_ini_path": relative_mod_ini_path,
            "moved_files": result.moved_files,
        }),
    )
    .await;
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn list_frame_dumps(
    config: State<'_, ConfigService>,
    game_id: String,
) -> Result<Vec<FrameDumpSummaryDto>, AppError> {
    let (importer_root, _, _) = resolve_game_roots(&config, &game_id)?;
    tokio::task::spawn_blocking(move || frame_dump_inspector::list_frame_dumps(&importer_root))
        .await?
}

#[specta::specta]
#[tauri::command]
pub async fn inspect_frame_dump(
    app: AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    dump_name: String,
) -> Result<FrameDumpReportDto, AppError> {
    let (importer_root, _, game_type) = resolve_game_roots(&config, &game_id)?;
    let app_data_dir = app.path().app_data_dir().ok();
    tokio::task::spawn_blocking(move || {
        frame_dump_inspector::inspect_frame_dump(
            &importer_root,
            &dump_name,
            game_type,
            app_data_dir.as_deref(),
        )
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn delete_frame_dumps(
    app: AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    dump_names: Vec<String>,
    permanent: bool,
) -> Result<DeleteFrameDumpResultDto, AppError> {
    let (importer_root, _, _) = resolve_game_roots(&config, &game_id)?;
    let result = tokio::task::spawn_blocking(move || {
        frame_dump_inspector::delete_frame_dumps(&importer_root, &dump_names, permanent)
    })
    .await??;
    if !result.deleted_names.is_empty() {
        record_runtime_history(
            &app,
            game_id,
            crate::modules::history::api::HistoryCategory::Delete,
            "delete-frame-dumps",
            format!("Deleted {} frame dump(s)", result.deleted_names.len()),
            serde_json::json!({
                "count": result.deleted_names.len(),
                "reclaimed_bytes": result.reclaimed_bytes,
                "permanent": result.permanent,
            }),
        )
        .await;
    }
    Ok(result)
}
