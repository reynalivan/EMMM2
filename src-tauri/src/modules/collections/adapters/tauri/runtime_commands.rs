use crate::modules::collections::application::collection;
use crate::modules::collections::application::runtime as collection_runtime;
use crate::modules::collections::domain::collection::{ApplyProgressSnapshot, CollectionSummary};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::workspace::api::domain::runtime_state::{
    CollectionRuntimeDescriptor, CollectionRuntimeSnapshot,
};
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::State;
#[tauri::command]
#[specta::specta]
pub async fn get_collection_runtime_state(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<CollectionRuntimeSnapshot, AppError> {
    let snapshot = collection_runtime::get_collection_runtime_state(pool.inner(), &game_id).await?;
    Ok(snapshot)
}

#[tauri::command]
#[specta::specta]
pub async fn get_collection_runtime_descriptor(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<CollectionRuntimeDescriptor, AppError> {
    Ok(collection_runtime::get_collection_runtime_descriptor(pool.inner(), &game_id).await?)
}

#[tauri::command]
#[specta::specta]
pub async fn get_apply_progress(
    game_id: String,
) -> Result<Option<ApplyProgressSnapshot>, AppError> {
    Ok(crate::modules::library::api::apply_progress::get(&game_id))
}

// ============================================================================
// Collection Commands
// ============================================================================

#[tauri::command]
#[specta::specta]
pub async fn list_collections(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<Vec<CollectionSummary>, AppError> {
    let result = collection::list_collections(pool.inner(), &game_id).await?;
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn delete_collection(
    app: tauri::AppHandle,
    pool: State<'_, SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    game_id: String,
    id: String,
) -> Result<(), AppError> {
    use tauri::Manager;

    let _guard = op_lock
        .acquire_exempt(
            crate::modules::mutation::coordinator::MutationExemption::CollectionMetadata,
        )
        .await?;
    let prev_col_game: Option<String> =
        sqlx::query_scalar("SELECT game_id FROM collections WHERE id = ? AND game_id = ?")
            .bind(&id)
            .bind(&game_id)
            .fetch_optional(pool.inner())
            .await?;
    let prev_rev_id = if let Some(ref matched_game_id) = prev_col_game {
        crate::modules::history::api::record_collection_revision_from_db(
            pool.inner(),
            matched_game_id,
            &id,
            "pre_delete",
            None,
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    collection::delete_collection(pool.inner(), &game_id, &id).await?;
    if let (Some(matched_game_id), Some(rev_id)) = (prev_col_game, prev_rev_id) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                matched_game_id,
                crate::modules::history::api::HistoryCategory::Collection,
                "delete-collection",
                "Deleted collection",
            )
            .with_params(serde_json::json!({ "collection_id": id }).to_string())
            .with_step(
                crate::modules::history::api::NewHistoryStep::simple(
                    0,
                    "collection_revision",
                    "collection",
                    None,
                    None,
                )
                .with_before_json(Some(
                    serde_json::json!({ "collection_id": id, "revision_id": rev_id }).to_string(),
                )),
            ),
        )
        .await;
    }
    match config.prune_preset_hotkeys_for_collection(&id) {
        Ok(Some(updated)) => {
            if let Some(manager) =
                app.try_state::<crate::modules::automation::api::hotkeys::manager::HotkeyManager>()
            {
                if let Err(err) = manager.update_bindings(&app, &updated) {
                    log::warn!("Could not refresh global hotkeys after collection delete: {err}");
                }
            }
        }
        Ok(None) => {}
        Err(err) => {
            log::warn!("Could not prune preset hotkeys after collection delete: {err}");
        }
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn app_startup_check(
    pool: State<'_, SqlitePool>,
) -> Result<Vec<crate::modules::workspace::api::domain::task::PipelineTask>, AppError> {
    crate::modules::workspace::api::recovery::get_startup_recovery_tasks(pool.inner()).await
}
