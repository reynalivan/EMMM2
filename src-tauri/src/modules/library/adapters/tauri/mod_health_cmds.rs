use crate::modules::library::api::mod_health::{
    library_rules, service,
    types::{GameHeavyModsReportDto, GameModDiagnosticsReport, ModHealthReport},
    workspace_perf_scan,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use tauri::{AppHandle, Manager, State};

#[specta::specta]
#[tauri::command]
pub async fn analyze_mod_health(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<ModHealthReport, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    if !mod_root.is_dir() {
        return Err(AppError::Validation(
            "Mod Health target must be a mod folder".to_string(),
        ));
    }
    let mods_root = config.mods_root_for(&game_id);
    let (game_type, importer_root) = config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .map(|game| {
                let importer = (!game.instance_path.as_os_str().is_empty())
                    .then(|| game.instance_path.clone());
                (game.game_type, importer)
            })
            .ok_or_else(|| AppError::NotFound(format!("Game not found: {game_id}")))
    })?;

    tokio::task::spawn_blocking(move || {
        service::analyze_mod_health_with_runtime_roots(
            &mod_root,
            mods_root.as_deref(),
            importer_root.as_deref(),
            game_type,
        )
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn audit_game_mod_diagnostics(
    config: State<'_, ConfigService>,
    game_id: String,
) -> Result<GameModDiagnosticsReport, AppError> {
    let mods_root = config.require_mods_root(&game_id)?;
    let importer_root = config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .filter(|game| !game.instance_path.as_os_str().is_empty())
            .map(|game| game.instance_path.clone())
    });
    tokio::task::spawn_blocking(move || {
        library_rules::audit_game_mod_diagnostics_with_importer(
            &mods_root,
            importer_root.as_deref(),
        )
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn audit_game_heavy_mods(
    config: State<'_, ConfigService>,
    game_id: String,
) -> Result<GameHeavyModsReportDto, AppError> {
    let mods_root = config.require_mods_root(&game_id)?;
    tokio::task::spawn_blocking(move || workspace_perf_scan::scan_workspace_heavy_mods(&mods_root))
        .await?
}

#[specta::specta]
#[tauri::command]
pub async fn classify_bundle_frameworks(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    bundle_paths: Vec<String>,
) -> Result<
    Vec<
        crate::modules::library::application::mod_health::framework_detect::BundleFolderClassificationDto,
    >,
    AppError,
>{
    use tauri::Manager;
    let mods_root = config.require_mods_root(&game_id)?;
    let mut allowed_roots = vec![mods_root.clone(), std::env::temp_dir()];
    if let Ok(cache) = app.path().app_cache_dir() {
        allowed_roots.push(cache);
    }
    if let Ok(data) = app.path().app_data_dir() {
        allowed_roots.push(data);
    }
    let canonical_roots: Vec<std::path::PathBuf> = allowed_roots
        .into_iter()
        .filter_map(|p| p.canonicalize().ok())
        .collect();
    let mut validated_bundles = Vec::with_capacity(bundle_paths.len());
    for raw in bundle_paths {
        let candidate = std::path::PathBuf::from(&raw);
        let canonical = candidate
            .canonicalize()
            .map_err(|_| AppError::Validation(format!("Invalid bundle directory: {raw}")))?;
        if !canonical.is_dir() {
            return Err(AppError::Validation(format!(
                "Bundle target must be a directory: {raw}"
            )));
        }
        if !canonical_roots
            .iter()
            .any(|root| canonical.starts_with(root))
        {
            return Err(AppError::Security(format!(
                "Bundle directory outside allowed roots: {raw}"
            )));
        }
        validated_bundles.push(canonical);
    }
    Ok(tokio::task::spawn_blocking(move || {
        let installed: Vec<std::path::PathBuf> = std::fs::read_dir(&mods_root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|p| p.is_dir())
            .collect();
        crate::modules::library::application::mod_health::framework_detect::classify_bundle_folders(
            &validated_bundles,
            &installed,
        )
    })
    .await?)
}

#[specta::specta]
#[tauri::command]
pub async fn detect_pack_parts_cmd(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<crate::modules::workspace::api::scanner::pack_parts::PackPartSummary>, AppError> {
    let target = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    tokio::task::spawn_blocking(move || {
        crate::modules::workspace::api::scanner::pack_parts::detect_pack_parts(&target)
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))
}

#[specta::specta]
#[tauri::command]
pub async fn preview_rename_mod_namespace(
    config: State<'_, ConfigService>,
    game_id: String,
    relative_ini_path: String,
    new_namespace: Option<String>,
) -> Result<
    crate::modules::library::api::mod_health::namespace_rename::NamespaceRenamePreviewDto,
    AppError,
> {
    let mods_root = config.require_mods_root(&game_id)?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mod_health::namespace_rename::preview_rename_mod_namespace(
            &mods_root,
            &relative_ini_path,
            new_namespace.as_deref(),
        )
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn apply_rename_mod_namespace(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    relative_ini_path: String,
    new_namespace: Option<String>,
) -> Result<
    crate::modules::library::api::mod_health::namespace_rename::NamespaceRenameApplyResultDto,
    AppError,
> {
    let mods_root = config.require_mods_root(&game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let watcher_state =
        Manager::try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>(&app);
    let suppression_target = mods_root.join(&relative_ini_path);
    let _suppress = watcher_state
        .as_ref()
        .map(|w| w.suppressor.suppress_paths([suppression_target.as_path()]));
    let session = watcher_state
        .as_ref()
        .and_then(|w| w.current_session_for_root(&mods_root));
    let rel_for_job = relative_ini_path.clone();
    let result = tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mod_health::namespace_rename::apply_rename_mod_namespace(
            &mods_root,
            &rel_for_job,
            new_namespace.as_deref(),
        )
    })
    .await??;
    if let (Some(w), Some(session)) = (watcher_state.as_ref(), session.as_ref()) {
        w.suppressor
            .commit_scoped_echoes(session, [suppression_target.as_path()]);
    }
    if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
        let mod_root_rel = std::path::Path::new(&relative_ini_path)
            .parent()
            .and_then(|p| {
                let s = p.to_string_lossy().replace('\\', "/");
                (!s.is_empty()).then_some(s)
            })
            .unwrap_or_else(|| relative_ini_path.clone());
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            &app,
            pool.inner(),
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            crate::modules::reconciliation::api::runtime_sync_request_for_roots(&[mod_root_rel]),
        );
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "rename-mod-namespace",
                format!("Renamed INI namespace in '{relative_ini_path}'"),
            )
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "ini",
                None,
                Some(relative_ini_path),
            )),
        )
        .await;
    }
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn preview_safe_ini_repair(
    config: State<'_, ConfigService>,
    game_id: String,
    relative_ini_path: String,
) -> Result<crate::modules::library::api::mod_health::ini_repair::IniRepairPreviewDto, AppError> {
    let mods_root = config.require_mods_root(&game_id)?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mod_health::ini_repair::preview_safe_ini_repair(
            &mods_root,
            &relative_ini_path,
        )
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn apply_safe_ini_repair(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    relative_ini_path: String,
) -> Result<crate::modules::library::api::mod_health::ini_repair::IniRepairApplyResultDto, AppError>
{
    let mods_root = config.require_mods_root(&game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let watcher_state =
        Manager::try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>(&app);
    let suppression_target = mods_root.join(&relative_ini_path);
    let _suppress = watcher_state
        .as_ref()
        .map(|w| w.suppressor.suppress_paths([suppression_target.as_path()]));
    let session = watcher_state
        .as_ref()
        .and_then(|w| w.current_session_for_root(&mods_root));
    let rel_for_job = relative_ini_path.clone();
    let result = tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mod_health::ini_repair::apply_safe_ini_repair(
            &mods_root,
            &rel_for_job,
        )
    })
    .await??;
    if let (Some(w), Some(session)) = (watcher_state.as_ref(), session.as_ref()) {
        w.suppressor
            .commit_scoped_echoes(session, [suppression_target.as_path()]);
    }
    if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
        let mod_root_rel = std::path::Path::new(&relative_ini_path)
            .parent()
            .and_then(|p| {
                let s = p.to_string_lossy().replace('\\', "/");
                (!s.is_empty()).then_some(s)
            })
            .unwrap_or_else(|| relative_ini_path.clone());
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            &app,
            pool.inner(),
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            crate::modules::reconciliation::api::runtime_sync_request_for_roots(&[mod_root_rel]),
        );
        let before_json = serde_json::json!({ "relative_ini_path": relative_ini_path }).to_string();
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "safe-ini-repair",
                format!("Applied safe INI repair to '{relative_ini_path}'"),
            )
            .with_delegated_rollback("restore_safe_ini_repair")
            .with_step(
                crate::modules::history::api::NewHistoryStep::tool(
                    "ini",
                    None,
                    Some(relative_ini_path),
                )
                .with_before_json(Some(before_json)),
            ),
        )
        .await;
    }
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn restore_safe_ini_repair(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    relative_ini_path: String,
) -> Result<String, AppError> {
    let mods_root = config.require_mods_root(&game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let watcher_state =
        Manager::try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>(&app);
    let suppression_target = mods_root.join(&relative_ini_path);
    let _suppress = watcher_state
        .as_ref()
        .map(|w| w.suppressor.suppress_paths([suppression_target.as_path()]));
    let session = watcher_state
        .as_ref()
        .and_then(|w| w.current_session_for_root(&mods_root));
    let rel_for_job = relative_ini_path.clone();
    let restored = tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mod_health::ini_repair::restore_safe_ini_repair(
            &mods_root,
            &rel_for_job,
        )
    })
    .await??;
    if let (Some(w), Some(session)) = (watcher_state.as_ref(), session.as_ref()) {
        w.suppressor
            .commit_scoped_echoes(session, [suppression_target.as_path()]);
    }
    if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
        let mod_root_rel = std::path::Path::new(&relative_ini_path)
            .parent()
            .and_then(|p| {
                let s = p.to_string_lossy().replace('\\', "/");
                (!s.is_empty()).then_some(s)
            })
            .unwrap_or_else(|| relative_ini_path.clone());
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            &app,
            pool.inner(),
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            crate::modules::reconciliation::api::runtime_sync_request_for_roots(&[mod_root_rel]),
        );
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "restore-safe-ini-repair",
                format!("Restored safe INI repair backup for '{relative_ini_path}'"),
            )
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "ini",
                None,
                Some(relative_ini_path),
            )),
        )
        .await;
    }
    Ok(restored)
}

#[specta::specta]
#[tauri::command]
pub async fn preview_multi_ini_merge(
    config: State<'_, ConfigService>,
    game_id: String,
    relative_mod_folder: String,
    output_ini_name: Option<String>,
) -> Result<
    crate::modules::library::application::ini::merge::service::MultiIniMergePreviewDto,
    AppError,
> {
    let mods_root = config.require_mods_root(&game_id)?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::ini::merge::service::preview_multi_ini_merge(
            &mods_root,
            &relative_mod_folder,
            output_ini_name.as_deref(),
        )
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn apply_multi_ini_merge(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    relative_mod_folder: String,
    output_ini_name: Option<String>,
    disable_sources: bool,
) -> Result<
    crate::modules::library::application::ini::merge::service::MultiIniMergeApplyResultDto,
    AppError,
> {
    let mods_root = config.require_mods_root(&game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let watcher_state =
        Manager::try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>(&app);
    let suppression_target = mods_root.join(&relative_mod_folder);
    let _suppress = watcher_state
        .as_ref()
        .map(|w| w.suppressor.suppress_paths([suppression_target.as_path()]));
    let session = watcher_state
        .as_ref()
        .and_then(|w| w.current_session_for_root(&mods_root));
    let folder_for_job = relative_mod_folder.clone();
    let result = tokio::task::spawn_blocking(move || {
        crate::modules::library::application::ini::merge::service::apply_multi_ini_merge(
            &mods_root,
            &folder_for_job,
            output_ini_name.as_deref(),
            disable_sources,
        )
    })
    .await??;
    if let (Some(w), Some(session)) = (watcher_state.as_ref(), session.as_ref()) {
        w.suppressor
            .commit_scoped_echoes(session, [suppression_target.as_path()]);
    }
    if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            &app,
            pool.inner(),
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            crate::modules::reconciliation::api::runtime_sync_request_for_roots(
                std::slice::from_ref(&relative_mod_folder),
            ),
        );
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "multi-ini-merge",
                format!("Merged multiple INIs in '{relative_mod_folder}'"),
            )
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "mod",
                None,
                Some(relative_mod_folder),
            )),
        )
        .await;
    }
    Ok(result)
}
