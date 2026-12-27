use sqlx::SqlitePool;

use super::live_state::{is_mod_effectively_active, load_game_mods_path, load_live_runtime_state};
use super::projection::persist_projected_state;
use super::SafetySummary;
use crate::modules::collections::adapters::sqlite as collection;
use crate::modules::collections::domain::collection::{
    CollectionMod, CollectionObject, ProjectedCollectionState,
};
use crate::modules::workspace::api::projected_state;
use crate::shared::errors::CollectionError;

pub async fn capture_last_changes_if_needed(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<String>, CollectionError> {
    let runtime = collection::runtime::get(pool, game_id).await?;
    let (mods, objects) = load_live_runtime_state(pool, game_id).await?;
    let runtime_is_empty = mods.is_empty() && objects.is_empty();
    let state = projected_state::build_projected_state(
        &mods,
        &objects,
        load_game_mods_path(pool, game_id).await?.as_deref(),
    );
    if runtime
        .as_ref()
        .and_then(|value| value.active_collection_id.as_ref())
        .is_none()
        && runtime_is_empty
    {
        return Ok(None);
    }

    let signature = projected_state::signature_for_projected_state(&state);
    let base_collection_id = runtime
        .as_ref()
        .and_then(|value| value.active_collection_id.clone());
    if let Some(base) = base_collection_id.as_deref() {
        if collection::get_by_id(pool, base)
            .await?
            .is_some_and(|collection| collection.signature.as_deref() == Some(signature.as_str()))
        {
            return Ok(None);
        }
    }

    let existing_draft_id = match runtime
        .as_ref()
        .and_then(|value| value.draft_collection_id.clone())
    {
        Some(id) if collection::get_by_id(pool, &id).await?.is_some() => Some(id),
        _ => None,
    };
    let draft_id = existing_draft_id
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let is_safe = SafetySummary::from_collection_mods(
        mods.iter()
            .filter(|member| is_mod_effectively_active(&member.mod_path)),
    )
    .is_safe();
    let persisted_mods = mods
        .into_iter()
        .map(|member| CollectionMod {
            collection_id: draft_id.clone(),
            ..member
        })
        .collect::<Vec<_>>();
    let persisted_objects = objects
        .into_iter()
        .map(|member| CollectionObject {
            collection_id: draft_id.clone(),
            ..member
        })
        .collect::<Vec<_>>();

    let mut tx = pool.begin().await?;
    if existing_draft_id.is_none() {
        collection::delete_unsaved_for_game_tx(&mut tx, game_id).await?;
        let internal_name = format!("__last_changes__{draft_id}");
        collection::create_tx(
            &mut tx,
            collection::CreateCollectionRow {
                id: &draft_id,
                game_id,
                name: &internal_name,
                is_safe,
            },
        )
        .await?;
    } else {
        collection::update_safety_summary_tx(&mut tx, &draft_id, is_safe).await?;
    }
    persist_projected_state(
        &mut *tx,
        &draft_id,
        &persisted_mods,
        &persisted_objects,
        &state,
    )
    .await?;
    collection::runtime::set_draft_tx(&mut tx, game_id, &draft_id, base_collection_id.as_deref())
        .await?;
    tx.commit().await?;

    Ok(Some(draft_id))
}

/// Atomically clears the active draft pointer and deletes the draft row,
/// always enforcing that no open recovery task references it as a rollback target.
pub(crate) async fn consume_draft_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    draft_id: Option<&str>,
) -> Result<(), CollectionError> {
    if let Some(draft_id) = draft_id {
        ensure_rollback_collection_is_unreferenced(conn, draft_id).await?;
    }
    collection::runtime::clear_draft_tx(conn, game_id).await?;
    if let Some(draft_id) = draft_id {
        collection::delete_tx(conn, draft_id).await?;
    }
    Ok(())
}

/// Atomically establishes a named collection as the active baseline, refreshes any
/// active Safe Mode snapshot, and safely consumes the previous draft.
pub(crate) async fn commit_active_baseline_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    collection_id: &str,
    projected_state: &ProjectedCollectionState,
    draft_id: Option<&str>,
) -> Result<(), CollectionError> {
    collection::runtime::set_active_tx(conn, game_id, Some(collection_id)).await?;
    collection::safe_mode::refresh_snapshot_if_present_tx(conn, game_id, projected_state).await?;
    consume_draft_tx(conn, game_id, draft_id).await
}

pub async fn clear_last_changes(pool: &SqlitePool, game_id: &str) -> Result<(), CollectionError> {
    let mut tx = pool.begin().await?;
    let draft_id = collection::runtime::get_tx(&mut tx, game_id)
        .await?
        .and_then(|value| value.draft_collection_id);
    consume_draft_tx(&mut tx, game_id, draft_id.as_deref()).await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn ensure_rollback_collection_is_unreferenced(
    conn: &mut sqlx::SqliteConnection,
    collection_id: &str,
) -> Result<(), CollectionError> {
    if crate::modules::workspace::api::sqlite::task::open_task_references_rollback_collection_tx(
        conn,
        collection_id,
    )
    .await?
    {
        return Err(CollectionError::Validation(
            "Collection snapshot is required by an open recovery task; resolve recovery before changing it"
                .to_string(),
        ));
    }
    Ok(())
}

/// Resolve a draft's baseline only when it is still a named collection for
/// the same game. Hidden draft rows are never valid active baselines.
pub async fn valid_active_baseline(
    pool: &SqlitePool,
    game_id: &str,
    candidate_id: Option<&str>,
) -> Result<Option<String>, CollectionError> {
    let Some(candidate_id) = candidate_id else {
        return Ok(None);
    };
    Ok(collection::get_by_id(pool, candidate_id)
        .await?
        .filter(|collection| collection.game_id == game_id && !collection.is_draft)
        .map(|collection| collection.id))
}
