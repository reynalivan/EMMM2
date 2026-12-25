use crate::modules::library::application::shaderfixes::{
    detect_mod_shaderfixes, install_mod_shaderfixes, uninstall_mod_shaderfixes, ShaderFixCandidate,
    ShaderFixInstallReport, ShaderFixUninstallReport,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::State;

fn importer_root_for(
    config: &ConfigService,
    game_id: &str,
) -> Result<std::path::PathBuf, AppError> {
    config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|g| g.id == game_id)
            .filter(|g| !g.instance_path.as_os_str().is_empty())
            .map(|g| g.instance_path.clone())
            .ok_or_else(|| {
                AppError::NotFound(format!("Importer root not configured for game: {game_id}"))
            })
    })
}

#[specta::specta]
#[tauri::command]
pub async fn detect_mod_shaderfixes_cmd(
    config: State<'_, ConfigService>,
    game_id: String,
    mod_folder: String,
) -> Result<Vec<ShaderFixCandidate>, AppError> {
    let mod_root = validate_path(&config, &game_id, &mod_folder)?.into_path_buf();
    let importer = importer_root_for(&config, &game_id)?;
    tokio::task::spawn_blocking(move || detect_mod_shaderfixes(&mod_root, &importer)).await?
}

#[specta::specta]
#[tauri::command]
pub async fn install_mod_shaderfixes_cmd(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_id: String,
    mod_folder: String,
    allow_overwrite_conflicts: bool,
) -> Result<ShaderFixInstallReport, AppError> {
    let mod_root = validate_path(&config, &game_id, &mod_folder)?.into_path_buf();
    let importer = importer_root_for(&config, &game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let report = install_mod_shaderfixes(
        pool.inner(),
        &game_id,
        &mod_id,
        &mod_root,
        &importer,
        allow_overwrite_conflicts,
    )
    .await?;
    let mut rec = crate::modules::history::api::NewHistoryRecord::undoable(
        game_id,
        crate::modules::history::api::HistoryCategory::Tooling,
        "install-shaderfixes",
        format!("Installed {} ShaderFix file(s)", report.installed_count),
    )
    .with_params(serde_json::json!({ "count": report.installed_count }).to_string())
    .with_delegated_rollback("uninstall_mod_shaderfixes_cmd")
    .with_step(
        crate::modules::history::api::NewHistoryStep::tool("shaderfixes", None, Some(mod_folder))
            .with_before_json(Some(serde_json::json!({ "mod_id": mod_id }).to_string())),
    );
    rec.can_undo = report.installed_count > 0;
    let _ = crate::modules::history::api::record_best_effort(pool.inner(), rec).await;
    Ok(report)
}

#[specta::specta]
#[tauri::command]
pub async fn uninstall_mod_shaderfixes_cmd(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_id: String,
) -> Result<ShaderFixUninstallReport, AppError> {
    let importer = importer_root_for(&config, &game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    uninstall_mod_shaderfixes(pool.inner(), &game_id, &mod_id, &importer).await
}
