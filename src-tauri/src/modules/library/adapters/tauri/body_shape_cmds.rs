use super::resolve_game_type;
use crate::modules::library::application::body_shape::{
    apply_body_shape, preview_body_shape, preview_body_shape_meshes, read_body_shape_active_state,
    revert_body_shape, BodyShapeActiveState, BodyShapeApplyResult, BodyShapeParams,
    BodyShapePreviewMesh, BodyShapePreviewPlan, BodyShapeRevertResult,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use tauri::{AppHandle, Manager, State};

#[specta::specta]
#[tauri::command]
pub async fn body_shape_status(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
) -> Result<Option<BodyShapeActiveState>, AppError> {
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    Ok(tokio::task::spawn_blocking(move || read_body_shape_active_state(&target)).await?)
}

#[specta::specta]
#[tauri::command]
pub async fn body_shape_preview(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
) -> Result<BodyShapePreviewPlan, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    tokio::task::spawn_blocking(move || preview_body_shape(&target, game_type)).await?
}

#[specta::specta]
#[tauri::command]
pub async fn body_shape_preview_meshes(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
    target_rel_paths: Vec<String>,
    params: BodyShapeParams,
) -> Result<Vec<BodyShapePreviewMesh>, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    tokio::task::spawn_blocking(move || {
        preview_body_shape_meshes(&target, game_type, &target_rel_paths, &params)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn body_shape_apply(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
    target_rel_paths: Vec<String>,
    params: BodyShapeParams,
) -> Result<BodyShapeApplyResult, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let clamped = params.clamped();
    let mut parts = Vec::new();
    if clamped.chest != 0 {
        parts.push(format!("Chest {:+}%", clamped.chest));
    }
    if clamped.waist_belly != 0 {
        parts.push(format!("Waist {:+}%", clamped.waist_belly));
    }
    if clamped.hips != 0 {
        parts.push(format!("Hips {:+}%", clamped.hips));
    }
    if clamped.thighs != 0 {
        parts.push(format!("Thighs {:+}%", clamped.thighs));
    }
    let summary_label = if parts.is_empty() {
        "Original".to_string()
    } else {
        parts.join(" · ")
    };
    let metadata_json = serde_json::to_string(&clamped).unwrap_or_else(|_| "{}".to_string());
    let result = tokio::task::spawn_blocking(move || {
        apply_body_shape(&target, game_type, &target_rel_paths, &clamped)
    })
    .await??;

    if result.applied > 0 {
        if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::undoable(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "body-shape",
                    format!(
                        "Applied Body Shape ({summary_label}) to {} buffer(s)",
                        result.applied
                    ),
                )
                .with_delegated_rollback("body_shape_revert")
                .with_metadata(metadata_json)
                .with_step(crate::modules::history::api::NewHistoryStep::tool(
                    "mesh",
                    None,
                    Some(mod_path),
                )),
            )
            .await;
        }
    }

    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn body_shape_revert(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
) -> Result<BodyShapeRevertResult, AppError> {
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let result = tokio::task::spawn_blocking(move || revert_body_shape(&target)).await??;
    if result.restored > 0 {
        if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::info_only(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "body-shape-revert",
                    format!(
                        "Restored original mesh ({} buffer(s)) via Body Shape Studio",
                        result.restored
                    ),
                )
                .with_step(crate::modules::history::api::NewHistoryStep::tool(
                    "mesh",
                    Some(mod_path),
                    None,
                )),
            )
            .await;
        }
    }
    Ok(result)
}
