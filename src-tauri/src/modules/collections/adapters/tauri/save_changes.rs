use super::acquire_current_snapshot_guard;
use crate::modules::collections::application::collection;
use crate::modules::collections::domain::collection::CollectionSummary;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::{AppHandle, State};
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
    let _guard =
        acquire_current_snapshot_guard(&app, pool.inner(), op_lock.inner(), &game_id).await?;
    let mods_path = config
        .get_settings()
        .games
        .into_iter()
        .find(|game| game.id == game_id)
        .map(|game| game.mod_path.to_string_lossy().to_string());
    let preview = collection::get_collection_preview(
        pool.inner(),
        &game_id,
        &collection_id,
        mods_path.as_deref(),
    )
    .await?;
    if preview.collection.is_locked {
        return Err(crate::shared::errors::CollectionError::Validation(format!(
            "Collection '{}' is locked; unlock it before editing or deleting",
            preview.collection.name
        ))
        .into());
    }
    let missing_paths = preview
        .projected_state
        .active_roots
        .iter()
        .filter(|root| root.is_missing)
        .map(|root| root.source_path.clone())
        .collect::<Vec<_>>();
    if !confirm_remove_missing && !missing_paths.is_empty() {
        return Err(crate::shared::errors::CollectionError::MissingMods {
            count: missing_paths.len(),
            paths: missing_paths,
        }
        .into());
    }
    let prev_rev_id = crate::modules::history::api::record_collection_revision_from_db(
        pool.inner(),
        &game_id,
        &collection_id,
        "pre_save",
        None,
    )
    .await
    .ok()
    .flatten();
    let summary =
        collection::replace_collection_with_current_state(pool.inner(), &game_id, &collection_id)
            .await?;
    if let Some(rev_id) = prev_rev_id {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id.clone(),
                crate::modules::history::api::HistoryCategory::Collection,
                "save-collection-changes",
                format!("Saved changes to {}", summary.name),
            )
            .with_params(serde_json::json!({ "name": summary.name }).to_string())
            .with_metadata(serde_json::json!({ "contains_unsafe": !summary.is_safe }).to_string())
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
            ),
        )
        .await;
    }
    if let Err(err) = collection::capture_live_ini_preferences_for_collection(
        pool.inner(),
        config.inner(),
        &game_id,
        &collection_id,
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
