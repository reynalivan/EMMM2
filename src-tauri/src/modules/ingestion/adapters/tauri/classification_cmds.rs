use super::tauri::{
    capture_ingestion_telemetry, record_ingestion_operation, record_ingestion_outcome,
};
use crate::modules::catalog::api::objects::classification_batch::{
    ApplyObjectClassificationBatchInput, ApplyObjectClassificationBatchResult,
    CanonicalClassificationCatalogEntry, ObjectClassificationPreviewItem,
    PreviewObjectClassificationBatchInput,
};
use crate::shared::errors::AppError;
use tauri::{Manager, State};

pub(crate) struct ClassificationContext {
    pub master_db:
        std::sync::Arc<crate::modules::matching::api::deep_matcher::state::master_db::MasterDb>,
    pub canonical_db:
        std::sync::Arc<crate::modules::matching::api::deep_matcher::state::master_db::MasterDb>,
    pub filters:
        crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters,
    pub match_extensions: Vec<String>,
}

async fn load_classification_master_db(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<
    (
        i32,
        std::sync::Arc<crate::modules::matching::api::deep_matcher::state::master_db::MasterDb>,
        std::sync::Arc<crate::modules::matching::api::deep_matcher::state::master_db::MasterDb>,
    ),
    AppError,
> {
    let game_type = crate::modules::games::api::sqlite::game::get_game_type(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}'")))? as i32;
    let (master_db, canonical_db, _) =
        crate::modules::workspace::api::scanner::master_db::get_cached_with_pack_and_canonical(
            app, game_type,
        )
        .await?;
    Ok((game_type, master_db, canonical_db))
}

pub(crate) async fn load_classification_context(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<ClassificationContext, AppError> {
    let (game_type, master_db, canonical_db) =
        load_classification_master_db(app, pool, game_id).await?;
    let resource_dir = app.path().resource_dir().map_err(AppError::from)?;
    let schema =
        crate::modules::games::api::game::schema_loader::load_schema(&resource_dir, game_type);
    let filters = crate::modules::workspace::api::scanner::master_db::ini_filters(
        Some(&resource_dir),
        game_type,
    );
    Ok(ClassificationContext {
        master_db,
        canonical_db,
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
    crate::modules::catalog::api::objects::classification_batch::preview_object_classification_batch_with_canonical(
        pool.inner(),
        &input,
        ctx.canonical_db,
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
    let (_, master_db, _) = load_classification_master_db(&app, pool.inner(), &game_id).await?;
    Ok(
        crate::modules::catalog::api::objects::classification_batch::list_canonical_classification_catalog(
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
            crate::modules::catalog::api::objects::classification_batch::ObjectClassificationDecision::Canonical { .. } => {
                crate::modules::system::api::telemetry::TelemetryOutcome::AutoAccepted
            }
            crate::modules::catalog::api::objects::classification_batch::ObjectClassificationDecision::Manual { .. } => {
                crate::modules::system::api::telemetry::TelemetryOutcome::NeedsReview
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
    let disk_reconcile = app
        .try_state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
        .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
    let pre_class_snapshots =
        snapshot_object_classifications(pool.inner(), &game_id, &object_ids).await;
    let pre_class_cp = crate::modules::history::api::create_checkpoint_for_trigger(
        pool.inner(),
        &game_id,
        "auto_classify",
        &format!("Before classifying {} object(s)", object_ids.len()),
        false,
        false,
    )
    .await
    .ok()
    .map(|cp| cp.id);
    let mut result =
        crate::modules::catalog::api::objects::classification_batch::apply_object_classification_batch_with_canonical(
            pool.inner(),
            input,
            &ctx.master_db,
            ctx.canonical_db,
            &ctx.filters,
            &ctx.match_extensions,
        )
        .await?;
    drop(game_guard);
    if result.aliases_changed {
        crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(&app).await;
    }
    if disable_after_apply {
        match crate::modules::mutation::api::workspace_mutation::object_status::disable_object_roots(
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
    if !pre_class_snapshots.is_empty() {
        let post_class_snapshots =
            snapshot_object_classifications(pool.inner(), &game_id, &object_ids).await;
        let steps = pre_class_snapshots
            .into_iter()
            .enumerate()
            .map(
                |(idx, (id, snap))| crate::modules::history::api::NewHistoryStep {
                    sequence: idx as u32,
                    step_kind: "object_classification".to_string(),
                    target_scope: "object".to_string(),
                    old_path: None,
                    new_path: None,
                    quarantine_path: None,
                    expected_identity: None,
                    before_json: Some(snap.to_string()),
                    after_json: post_class_snapshots.get(&id).map(ToString::to_string),
                },
            )
            .collect();
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id.clone(),
                crate::modules::history::api::HistoryCategory::Classification,
                "classification-batch",
                format!("Classified {} object(s)", object_ids.len()),
            )
            .with_params(serde_json::json!({ "count": object_ids.len() }).to_string())
            .with_checkpoint(pre_class_cp)
            .with_steps(steps),
        )
        .await;
    }
    record_ingestion_operation(
        &telemetry,
        crate::modules::system::api::telemetry::TelemetryOperation::Classification,
        true,
        started_at,
    )
    .await;
    for outcome in classification_modes {
        record_ingestion_outcome(
            &telemetry,
            crate::modules::system::api::telemetry::TelemetryOperation::Classification,
            outcome,
        )
        .await;
    }
    Ok(result)
}

async fn snapshot_object_classifications(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_ids: &[String],
) -> std::collections::HashMap<String, serde_json::Value> {
    use sqlx::Row;
    let mut out = std::collections::HashMap::with_capacity(object_ids.len());
    const OBJECT_SNAPSHOT_CHUNK_SIZE: usize = 900;
    for chunk in object_ids.chunks(OBJECT_SNAPSHOT_CHUNK_SIZE) {
        let mut query = sqlx::QueryBuilder::new(
            "SELECT id, object_type, sub_category, matched_entry_key, matched_alias_name, tags, metadata, custom_skins FROM objects WHERE game_id = ",
        );
        query.push_bind(game_id);
        query.push(" AND id IN (");
        let mut separated = query.separated(", ");
        for obj_id in chunk {
            separated.push_bind(obj_id);
        }
        separated.push_unseparated(")");
        if let Ok(rows) = query.build().fetch_all(pool).await {
            for row in rows {
                let id: String = row.get("id");
                let snap = serde_json::json!({
                    "id": id,
                    "object_type": row.get::<Option<String>, _>("object_type"),
                    "sub_category": row.get::<Option<String>, _>("sub_category"),
                    "matched_entry_key": row.get::<Option<String>, _>("matched_entry_key"),
                    "matched_alias_name": row.get::<Option<String>, _>("matched_alias_name"),
                    "tags": row.get::<Option<String>, _>("tags"),
                    "metadata": row.get::<Option<String>, _>("metadata"),
                    "custom_skins": row.get::<Option<String>, _>("custom_skins"),
                });
                out.insert(id, snap);
            }
        }
    }
    out
}

async fn settle_classification_runtime_effects(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) {
    crate::modules::system::api::app::runtime_effects::settle_effective_mods_for_app(
        app,
        pool,
        game_id,
        "Classification",
    )
    .await;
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
