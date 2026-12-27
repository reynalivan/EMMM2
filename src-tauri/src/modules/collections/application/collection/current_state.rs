//! Snapshots taken from the live runtime: single-pass capture and overwriting
//! an existing collection with current state while guarding rollback references.

use super::live_state::{is_mod_effectively_active, load_game_mods_path, load_live_runtime_state};
use super::projection::{
    load_projected_collection_state, persist_projected_state_tx, require_collection,
    require_game_match,
};
use super::runtime::{commit_active_baseline_tx, ensure_rollback_collection_is_unreferenced};
use super::SafetySummary;
use crate::modules::collections::adapters::sqlite as collection;
use crate::modules::collections::domain::collection::{
    CollectionMod, CollectionObject, CollectionSummary, ProjectedCollectionState,
};
use crate::modules::workspace::api::projected_state;
use crate::shared::errors::CollectionError;
use sqlx::SqlitePool;

pub(crate) struct CapturedLiveSnapshot {
    pub persisted_mods: Vec<CollectionMod>,
    pub persisted_objects: Vec<CollectionObject>,
    pub projected_state: ProjectedCollectionState,
    pub is_safe: bool,
}

/// Captures the live runtime once, derives safety in-memory via `SafetySummary`,
/// and builds the projected state ready for persistence.
pub(crate) async fn capture_live_snapshot(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    mods_path: Option<&str>,
) -> Result<CapturedLiveSnapshot, CollectionError> {
    let (mods, objects) = load_live_runtime_state(pool, game_id).await?;
    if mods.is_empty() {
        return Err(CollectionError::Validation(
            "A collection must contain at least 1 active mod".to_string(),
        ));
    }

    let is_safe = SafetySummary::from_collection_mods(
        mods.iter()
            .filter(|member| is_mod_effectively_active(&member.mod_path)),
    )
    .is_safe();

    let persisted_mods: Vec<CollectionMod> = mods
        .into_iter()
        .map(|entry| CollectionMod {
            collection_id: collection_id.to_string(),
            ..entry
        })
        .collect();
    let persisted_objects: Vec<CollectionObject> = objects
        .into_iter()
        .map(|entry| CollectionObject {
            collection_id: collection_id.to_string(),
            ..entry
        })
        .collect();
    let projected_state =
        projected_state::build_projected_state(&persisted_mods, &persisted_objects, mods_path);

    Ok(CapturedLiveSnapshot {
        persisted_mods,
        persisted_objects,
        projected_state,
        is_safe,
    })
}

pub async fn overwrite_collection_with_current_state(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    mods_path_override: Option<&str>,
    confirm_remove_missing: Option<bool>,
) -> Result<CollectionSummary, CollectionError> {
    let collection = require_collection(pool, collection_id).await?;
    require_game_match(&collection, game_id)?;
    if collection.is_draft {
        return Err(CollectionError::Validation(
            "Cannot replace an unsaved collection snapshot".to_string(),
        ));
    }
    super::crud::ensure_unlocked(&collection)?;

    let loaded_mods_path = if mods_path_override.is_none() {
        load_game_mods_path(pool, game_id).await?
    } else {
        None
    };
    let effective_mods_path = mods_path_override.or(loaded_mods_path.as_deref());

    if confirm_remove_missing == Some(false) {
        let existing_projected =
            load_projected_collection_state(pool, &collection, effective_mods_path).await?;
        let missing_paths = existing_projected
            .active_roots
            .iter()
            .filter(|root| root.is_missing)
            .map(|root| root.source_path.clone())
            .collect::<Vec<_>>();
        if !missing_paths.is_empty() {
            return Err(CollectionError::MissingMods {
                count: missing_paths.len(),
                paths: missing_paths,
            });
        }
    }

    let snapshot =
        capture_live_snapshot(pool, game_id, &collection.id, effective_mods_path).await?;

    let mut tx = pool.begin().await?;
    ensure_rollback_collection_is_unreferenced(&mut tx, &collection.id).await?;
    let draft_id = collection::runtime::get_tx(&mut tx, game_id)
        .await?
        .and_then(|runtime| runtime.draft_collection_id);
    persist_projected_state_tx(
        &mut tx,
        &collection.id,
        &snapshot.persisted_mods,
        &snapshot.persisted_objects,
        &snapshot.projected_state,
    )
    .await?;
    collection::update_safety_summary_tx(&mut tx, &collection.id, snapshot.is_safe).await?;
    commit_active_baseline_tx(
        &mut tx,
        game_id,
        &collection.id,
        &snapshot.projected_state,
        draft_id.as_deref(),
    )
    .await?;
    tx.commit().await?;

    super::crud::load_collection_summary(pool, game_id, &collection.id).await
}

pub async fn replace_collection_with_current_state(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
) -> Result<CollectionSummary, CollectionError> {
    overwrite_collection_with_current_state(pool, game_id, collection_id, None, None).await
}
