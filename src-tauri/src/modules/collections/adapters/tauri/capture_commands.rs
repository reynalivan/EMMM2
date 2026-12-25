use super::acquire_current_snapshot_guard;
use crate::modules::collections::application::collection;
use crate::modules::collections::domain::collection::{
    CollectionSummary, CollectionSwapLockMode, CreateCollectionInput, CreateCollectionMode,
    UpdateCollectionInput,
};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::{AppHandle, State};
#[allow(clippy::too_many_arguments)]
#[tauri::command]
#[specta::specta]
pub async fn create_collection(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    name: String,
    save_mode: Option<CreateCollectionMode>,
    source_collection_id: Option<String>,
) -> Result<CollectionSummary, AppError> {
    let captures_current_state = match save_mode.as_ref() {
        Some(CreateCollectionMode::CloneSnapshot) => false,
        Some(CreateCollectionMode::SaveCurrentState) => true,
        None => source_collection_id.is_none(),
    };
    let operation_guard = if captures_current_state {
        Some(acquire_current_snapshot_guard(&app, pool.inner(), op_lock.inner(), &game_id).await?)
    } else {
        None
    };
    let input = CreateCollectionInput {
        game_id: game_id.clone(),
        name,
        save_mode,
        source_collection_id,
    };

    let result = collection::create_collection(pool.inner(), input).await?;
    if captures_current_state {
        if let Err(err) = collection::capture_live_ini_preferences_for_collection(
            pool.inner(),
            config.inner(),
            &game_id,
            &result.id,
        )
        .await
        {
            log::warn!(
                "Could not capture mod INI preferences for new collection '{}': {err}",
                result.name
            );
        }
    }
    drop(operation_guard);
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn update_collection(
    pool: State<'_, SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    id: String,
    name: Option<String>,
    sync_ini_preferences: Option<bool>,
    swaplock_mode: Option<CollectionSwapLockMode>,
) -> Result<CollectionSummary, AppError> {
    let _guard = op_lock
        .acquire_exempt(
            crate::modules::mutation::coordinator::MutationExemption::CollectionMetadata,
        )
        .await?;
    let _ = crate::modules::history::api::record_collection_revision_from_db(
        pool.inner(),
        &game_id,
        &id,
        "pre_update",
        None,
    )
    .await;
    let input = UpdateCollectionInput {
        id,
        game_id,
        name,
        sync_ini_preferences,
        swaplock_mode,
    };
    let result = collection::update_collection(pool.inner(), input).await?;
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn replace_collection_with_current_state(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    collection_id: String,
) -> Result<CollectionSummary, AppError> {
    let operation_guard =
        acquire_current_snapshot_guard(&app, pool.inner(), op_lock.inner(), &game_id).await?;
    let prev_rev_id = crate::modules::history::api::record_collection_revision_from_db(
        pool.inner(),
        &game_id,
        &collection_id,
        "pre_replace",
        None,
    )
    .await
    .ok()
    .flatten();
    let result =
        collection::replace_collection_with_current_state(pool.inner(), &game_id, &collection_id)
            .await?;
    if let Some(rev_id) = prev_rev_id {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id.clone(),
                crate::modules::history::api::HistoryCategory::Collection,
                "replace-collection",
                format!("Replaced collection {}", result.name),
            )
            .with_params(serde_json::json!({ "name": result.name }).to_string())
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
            result.name
        );
    }
    drop(operation_guard);
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn set_collection_locked(
    pool: State<'_, SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    collection_id: String,
    is_locked: bool,
) -> Result<CollectionSummary, AppError> {
    let _guard = op_lock
        .acquire_exempt(
            crate::modules::mutation::coordinator::MutationExemption::CollectionMetadata,
        )
        .await?;
    let result =
        collection::set_collection_locked(pool.inner(), &game_id, &collection_id, is_locked)
            .await?;
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Collection,
            "set-collection-locked",
            format!(
                "{} collection {}",
                if is_locked { "Locked" } else { "Unlocked" },
                result.name
            ),
        )
        .with_params(serde_json::json!({ "name": result.name, "locked": is_locked }).to_string())
        .with_metadata(serde_json::json!({ "contains_unsafe": !result.is_safe }).to_string()),
    )
    .await;
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn replace_collection_mod_member(
    pool: State<'_, SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    collection_id: String,
    old_mod_path: String,
    new_mod_id: String,
) -> Result<CollectionSummary, AppError> {
    let _guard = op_lock
        .acquire_exempt(
            crate::modules::mutation::coordinator::MutationExemption::CollectionMetadata,
        )
        .await?;
    let prev_rev_id = crate::modules::history::api::record_collection_revision_from_db(
        pool.inner(),
        &game_id,
        &collection_id,
        "pre_relink",
        None,
    )
    .await
    .ok()
    .flatten();
    let result = collection::replace_collection_mod_member(
        pool.inner(),
        &game_id,
        &collection_id,
        &old_mod_path,
        &new_mod_id,
    )
    .await?;
    if let Some(rev_id) = prev_rev_id {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id,
                crate::modules::history::api::HistoryCategory::Collection,
                "relink-collection-member",
                format!("Relinked member in {}", result.name),
            )
            .with_params(serde_json::json!({ "name": result.name }).to_string())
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
    Ok(result)
}
