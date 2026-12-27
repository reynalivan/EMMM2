use super::acquire_current_snapshot_guard;
use crate::modules::collections::application::collection;
use crate::modules::collections::domain::collection::CollectionSummary;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::{AppHandle, State};
#[allow(clippy::too_many_arguments)]
pub(super) async fn record_collection_revision_history(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    rev_id: &str,
    action_type: &str,
    label: String,
    params_json: String,
    metadata_json: Option<String>,
) {
    let mut record = crate::modules::history::api::NewHistoryRecord::undoable(
        game_id.to_string(),
        crate::modules::history::api::HistoryCategory::Collection,
        action_type,
        label,
    )
    .with_params(params_json)
    .with_step(
        crate::modules::history::api::NewHistoryStep::simple(
            0,
            "collection_revision",
            "collection",
            None,
            None,
        )
        .with_before_json(Some(
            serde_json::json!({ "collection_id": collection_id, "revision_id": rev_id })
                .to_string(),
        )),
    );
    if let Some(metadata) = metadata_json {
        record = record.with_metadata(metadata);
    }
    let _ = crate::modules::history::api::record_best_effort(pool, record).await;
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_overwrite_collection_command(
    app: &AppHandle,
    pool: &SqlitePool,
    config: &crate::modules::settings::api::config::ConfigService,
    op_lock: &MutationCoordinator,
    game_id: &str,
    collection_id: &str,
    confirm_remove_missing: Option<bool>,
    revision_trigger: &str,
    history_action: &str,
    history_label_prefix: &str,
) -> Result<CollectionSummary, AppError> {
    let _guard = acquire_current_snapshot_guard(app, pool, op_lock, game_id).await?;
    let mods_path = config
        .get_settings()
        .games
        .into_iter()
        .find(|game| game.id == game_id)
        .map(|game| game.mod_path.to_string_lossy().to_string());
    let prev_rev_id = crate::modules::history::api::record_collection_revision_from_db(
        pool,
        game_id,
        collection_id,
        revision_trigger,
        None,
    )
    .await
    .ok()
    .flatten();
    let summary = match collection::overwrite_collection_with_current_state(
        pool,
        game_id,
        collection_id,
        mods_path.as_deref(),
        confirm_remove_missing,
    )
    .await
    {
        Ok(summary) => summary,
        Err(err) => {
            crate::modules::history::api::delete_pre_apply_records(
                pool,
                game_id,
                None,
                prev_rev_id.as_deref(),
            )
            .await;
            return Err(err.into());
        }
    };
    if let Some(rev_id) = prev_rev_id {
        record_collection_revision_history(
            pool,
            game_id,
            collection_id,
            &rev_id,
            history_action,
            format!("{history_label_prefix} {}", summary.name),
            serde_json::json!({ "name": summary.name }).to_string(),
            Some(serde_json::json!({ "contains_unsafe": !summary.is_safe }).to_string()),
        )
        .await;
    }
    if let Err(err) = collection::capture_live_ini_preferences_for_collection(
        pool,
        config,
        game_id,
        collection_id,
    )
    .await
    {
        log::warn!(
            "Could not capture mod INI preferences for '{}': {err}",
            summary.name
        );
    }
    Ok(summary)
}

#[tauri::command]
#[specta::specta]
pub async fn save_collection_changes(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    collection_id: String,
    confirm_remove_missing: bool,
) -> Result<CollectionSummary, AppError> {
    execute_overwrite_collection_command(
        &app,
        pool.inner(),
        config.inner(),
        op_lock.inner(),
        &game_id,
        &collection_id,
        Some(confirm_remove_missing),
        "pre_save",
        "save-collection-changes",
        "Saved changes to",
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn clear_last_changes(
    pool: State<'_, SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
) -> Result<(), AppError> {
    let _guard = op_lock
        .acquire_exempt(
            crate::modules::mutation::coordinator::MutationExemption::CollectionMetadata,
        )
        .await?;
    collection::clear_last_changes(pool.inner(), &game_id).await?;
    Ok(())
}
