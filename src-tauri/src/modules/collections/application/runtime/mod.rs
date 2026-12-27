use sqlx::{SqliteConnection, SqlitePool};

use crate::modules::collections::adapters::sqlite as collection;
use crate::modules::collections::application::collection::LiveRuntimeSummary;
use crate::modules::workspace::api::domain::runtime_state::{
    CollectionRuntimeDescriptor, CollectionRuntimeSnapshot, LastChangesSnapshot, LastChangesSource,
    RuntimeCounts, RuntimeSafetySummary, RuntimeStatus,
};
use crate::modules::workspace::api::projected_state;
use crate::shared::errors::RuntimeStateError;

struct RuntimeBaseline {
    active_collection_id: Option<String>,
    active_collection_name: Option<String>,
    runtime_status: RuntimeStatus,
    missing_count: usize,
    live_summary: LiveRuntimeSummary,
    last_changes: Option<LastChangesSnapshot>,
}

/// Authoritative transactional evaluator for collection runtime status, shared by
/// both the compact TopBar descriptor and the full Collections page snapshot so
/// both surfaces always agree on `Clean`/`Modified`/`Unsaved` without torn reads.
async fn evaluate_runtime_baseline_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
    mods_path: Option<&str>,
) -> Result<RuntimeBaseline, RuntimeStateError> {
    let runtime = collection::runtime::get_tx(conn, game_id).await?;
    let active_collection = match runtime
        .as_ref()
        .and_then(|state| state.active_collection_id.as_deref())
    {
        Some(id) => collection::get_by_id_tx(conn, id).await?,
        None => None,
    }
    .filter(|col| col.game_id == game_id && !col.is_draft);

    let live_summary =
        crate::modules::collections::application::collection::load_live_runtime_summary_tx(
            conn, game_id,
        )
        .await
        .map_err(RuntimeStateError::from)?;

    let is_current = match active_collection.as_ref() {
        Some(col) => {
            crate::modules::collections::application::collection::live_runtime_matches_collection_tx(
                conn, game_id, &col.id, mods_path,
            )
            .await
            .map_err(RuntimeStateError::from)?
        }
        None => false,
    };

    let missing_count = match active_collection.as_ref() {
        Some(col) => collection::count_missing_mods_tx(conn, game_id, &col.id)
            .await
            .map_err(RuntimeStateError::from)?,
        None => 0,
    };

    let active_collection_id = active_collection.as_ref().map(|col| col.id.clone());
    let active_collection_name = active_collection.as_ref().map(|col| col.name.clone());
    let runtime_status = match active_collection.as_ref() {
        Some(_) if is_current => RuntimeStatus::Clean,
        Some(_) => RuntimeStatus::Modified,
        None => RuntimeStatus::Unsaved,
    };
    let last_changes = if let Some(state) = runtime
        .as_ref()
        .filter(|state| state.draft_collection_id.is_some())
    {
        Some(LastChangesSnapshot {
            source: LastChangesSource::Draft,
            collection_id: state.draft_collection_id.clone(),
            base_collection_id: state.draft_base_collection_id.clone(),
            can_restore: true,
        })
    } else if runtime_status == RuntimeStatus::Modified
        || (runtime_status == RuntimeStatus::Unsaved && live_summary.active_mod_count > 0)
    {
        Some(LastChangesSnapshot {
            source: LastChangesSource::Live,
            collection_id: None,
            base_collection_id: active_collection_id.clone(),
            can_restore: false,
        })
    } else {
        None
    };

    Ok(RuntimeBaseline {
        active_collection_id,
        active_collection_name,
        runtime_status,
        missing_count,
        live_summary,
        last_changes,
    })
}

/// Read the compact global collection status from one SQLite snapshot.
pub async fn get_collection_runtime_descriptor(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<CollectionRuntimeDescriptor, RuntimeStateError> {
    let mods_path =
        crate::modules::collections::application::collection::load_game_mods_path(pool, game_id)
            .await
            .map_err(RuntimeStateError::from)?;
    let mut tx = pool.begin().await?;
    let baseline = evaluate_runtime_baseline_tx(&mut tx, game_id, mods_path.as_deref()).await?;
    tx.commit().await?;

    Ok(CollectionRuntimeDescriptor {
        game_id: game_id.to_string(),
        active_collection_id: baseline.active_collection_id,
        active_collection_name: baseline.active_collection_name,
        runtime_status: baseline.runtime_status,
        missing_count: baseline.missing_count,
        safety: RuntimeSafetySummary {
            is_safe: baseline.live_summary.is_safe,
            is_safety_classified: baseline.live_summary.is_safety_classified,
        },
        counts: RuntimeCounts {
            active_mod_count: baseline.live_summary.active_mod_count,
            object_count: baseline.live_summary.object_count,
            enabled_object_count: baseline.live_summary.enabled_object_count,
        },
        last_changes: baseline.last_changes,
    })
}

pub async fn get_collection_runtime_state(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<CollectionRuntimeSnapshot, RuntimeStateError> {
    let mods_path =
        crate::modules::collections::application::collection::load_game_mods_path(pool, game_id)
            .await
            .map_err(RuntimeStateError::from)?;

    let mut tx = pool.begin().await?;
    let baseline = evaluate_runtime_baseline_tx(&mut tx, game_id, mods_path.as_deref()).await?;
    let (current_mods, current_objects) =
        crate::modules::collections::application::collection::load_live_runtime_state_tx(
            &mut tx,
            game_id,
            mods_path.as_deref(),
        )
        .await
        .map_err(RuntimeStateError::from)?;
    tx.commit().await?;

    let projected_state = if mods_path.is_some() {
        let mods_clone = current_mods.clone();
        let objects_clone = current_objects.clone();
        let mods_path_clone = mods_path.clone();
        tokio::task::spawn_blocking(move || {
            projected_state::build_projected_state(
                &mods_clone,
                &objects_clone,
                mods_path_clone.as_deref(),
            )
        })
        .await
        .map_err(|error| RuntimeStateError::Db(error.to_string()))?
    } else {
        projected_state::build_projected_state(&current_mods, &current_objects, None)
    };
    let current_tree_nodes = projected_state::build_live_active_preview_tree(&projected_state);
    let current_signature = projected_state::signature_for_projected_state(&projected_state);
    let is_dirty = baseline.runtime_status != RuntimeStatus::Clean;

    Ok(CollectionRuntimeSnapshot {
        game_id: game_id.to_string(),
        active_collection_id: baseline.active_collection_id,
        active_collection_name: baseline.active_collection_name,
        current_signature,
        is_dirty,
        runtime_status: baseline.runtime_status,
        is_safe: baseline.live_summary.is_safe,
        is_safety_classified: baseline.live_summary.is_safety_classified,
        missing_count: baseline.missing_count,
        last_changes: baseline.last_changes,
        current_mods,
        current_objects,
        current_tree_nodes,
        projected_state,
    })
}

#[cfg(test)]
mod tests;
