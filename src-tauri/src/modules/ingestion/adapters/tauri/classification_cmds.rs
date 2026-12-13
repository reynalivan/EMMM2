use super::tauri::{
    capture_ingestion_telemetry, record_ingestion_operation, record_ingestion_outcome,
};
use crate::modules::catalog::application::objects::classification_batch::{
    ApplyObjectClassificationBatchInput, ApplyObjectClassificationBatchResult,
    CanonicalClassificationCatalogEntry, ObjectClassificationPreviewItem,
    PreviewObjectClassificationBatchInput,
};
use crate::shared::errors::AppError;
use tauri::{Manager, State};

pub(super) struct ClassificationContext {
    pub master_db: std::sync::Arc<
        crate::modules::matching::application::deep_matcher::state::master_db::MasterDb,
    >,
    pub filters:
        crate::modules::matching::application::deep_matcher::analysis::content::PreparedTokenFilters,
    pub match_extensions: Vec<String>,
}

async fn load_classification_master_db(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<
    (
        i32,
        std::sync::Arc<
            crate::modules::matching::application::deep_matcher::state::master_db::MasterDb,
        >,
    ),
    AppError,
> {
    let game_type = crate::modules::games::adapters::sqlite::game::get_game_type(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}'")))? as i32;
    let master_db =
        crate::modules::workspace::application::scanner::master_db::get_cached(app, game_type)
            .await?;
    Ok((game_type, master_db))
}

pub(super) async fn load_classification_context(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<ClassificationContext, AppError> {
    let (game_type, master_db) = load_classification_master_db(app, pool, game_id).await?;
    let resource_dir = app.path().resource_dir().map_err(AppError::from)?;
    let schema = crate::modules::games::application::game::schema_loader::load_schema(
        &resource_dir,
        game_type,
    );
    let filters = crate::modules::workspace::application::scanner::master_db::ini_filters(
        Some(&resource_dir),
        game_type,
    );
    Ok(ClassificationContext {
        master_db,
        filters,
        match_extensions: schema.match_extensions,
    })
}

// ── Classification & Relocation ───────────────────────────────────────────────

#[tauri::command]
#[specta::specta]
pub async fn preview_object_classification_batch(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    input: PreviewObjectClassificationBatchInput,
) -> Result<Vec<ObjectClassificationPreviewItem>, AppError> {
    let ctx = load_classification_context(&app, pool.inner(), &input.game_id).await?;
    crate::modules::catalog::application::objects::classification_batch::preview_object_classification_batch(
        pool.inner(),
        &input,
        &ctx.master_db,
        &ctx.filters,
        &ctx.match_extensions,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn list_canonical_classification_catalog(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<Vec<CanonicalClassificationCatalogEntry>, AppError> {
    let (_, master_db) = load_classification_master_db(&app, pool.inner(), &game_id).await?;
    Ok(
        crate::modules::catalog::application::objects::classification_batch::list_canonical_classification_catalog(
            &master_db,
        ),
    )
}

#[tauri::command]
#[specta::specta]
pub async fn apply_object_classification_batch(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    input: ApplyObjectClassificationBatchInput,
) -> Result<ApplyObjectClassificationBatchResult, AppError> {
    let started_at = std::time::Instant::now();
    let telemetry = capture_ingestion_telemetry(&app);
    let classification_modes = input
        .items
        .iter()
        .map(|item| match item.decision {
            crate::modules::catalog::application::objects::classification_batch::ObjectClassificationDecision::Canonical { .. } => {
                crate::modules::system::application::telemetry::TelemetryOutcome::AutoAccepted
            }
            crate::modules::catalog::application::objects::classification_batch::ObjectClassificationDecision::Manual { .. } => {
                crate::modules::system::application::telemetry::TelemetryOutcome::NeedsReview
            }
        })
        .collect::<Vec<_>>();
    let ctx = load_classification_context(&app, pool.inner(), &input.game_id).await?;
    let game_id = input.game_id.clone();
    let disable_after_apply = input.disable_after_apply;
    let object_ids = input
        .items
        .iter()
        .map(|item| item.object_id.clone())
        .collect::<Vec<_>>();
    let mut result =
        crate::modules::catalog::application::objects::classification_batch::apply_object_classification_batch(
            pool.inner(),
            input,
            &ctx.master_db,
            &ctx.filters,
            &ctx.match_extensions,
        )
        .await?;
    if result.aliases_changed {
        crate::modules::workspace::application::scanner::master_db::MasterDbCache::invalidate(&app)
            .await;
    }
    if disable_after_apply {
        match crate::modules::mutation::application::workspace_mutation::object_status::disable_object_roots(
            &app,
            pool.inner(),
            &game_id,
            &object_ids,
        )
        .await
        {
            Ok(disabled) => {
                result.disabled_objects = disabled.disabled_objects;
                result.disable_warning = disabled.warning;
            }
            Err(error) => {
                result.disable_warning = Some(format!(
                    "Classification was saved, but object folders could not be disabled: {error}"
                ));
            }
        }
    }
    settle_classification_runtime_effects(&app, pool.inner(), &game_id).await;
    record_ingestion_operation(
        &telemetry,
        crate::modules::system::application::telemetry::TelemetryOperation::Classification,
        true,
        started_at,
    )
    .await;
    for outcome in classification_modes {
        record_ingestion_outcome(
            &telemetry,
            crate::modules::system::application::telemetry::TelemetryOperation::Classification,
            outcome,
        )
        .await;
    }
    Ok(result)
}

async fn settle_classification_runtime_effects(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) {
    let Some(config) =
        app.try_state::<crate::modules::settings::application::config::ConfigService>()
    else {
        log::warn!("Classification completed but ConfigService is unavailable");
        return;
    };
    let Some(state) =
        app.try_state::<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>()
    else {
        log::warn!("Classification completed but DiskReconcileState is unavailable");
        return;
    };
    let settlement = crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects(
        state.inner(),
        crate::modules::system::api::app::runtime_effects::RuntimeSideEffects {
            pool,
            config: config.inner(),
            game_id,
            collections_dirty: true,
            overlay_refresh: true,
            overlay_cause: crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveModsChanged,
            overlay_roots: None,
        },
    )
    .await;
    if let Some(warning) = settlement.warning {
        log::warn!("Classification runtime effects pending: {warning}");
    }
}

#[tauri::command]
#[specta::specta]
pub async fn preview_relocation_batch(
    pool: State<'_, sqlx::SqlitePool>,
    input: crate::modules::ingestion::application::import_batch::relocation::PreviewRelocationBatchInput,
) -> Result<
    Vec<crate::modules::ingestion::application::import_batch::relocation::RelocationPreviewItem>,
    AppError,
> {
    crate::modules::ingestion::application::import_batch::relocation::preview_relocation_batch(
        pool.inner(),
        input,
    )
    .await
}
