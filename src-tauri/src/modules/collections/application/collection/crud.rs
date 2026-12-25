//! Collection lifecycle: list, create, delete, rename/update.

use super::live_state::{
    live_runtime_is_safe, live_runtime_matches_collection_tx, load_game_mods_path,
    load_live_runtime_state,
};
use super::projection::{
    collection_members_from_projected_state, load_projected_collection_state,
    persist_projected_state, persist_projected_state_tx, require_collection, require_game_match,
};
use crate::modules::collections::adapters::sqlite as collection;
use crate::modules::collections::domain::collection::{
    CollectionMod, CollectionObject, CollectionSummary, CreateCollectionInput,
    CreateCollectionMode, UpdateCollectionInput,
};
use crate::modules::workspace::api::projected_state;
use crate::shared::errors::CollectionError;
use sqlx::SqlitePool;

/// Result of saving the live runtime as a passive collection snapshot.
///
/// `created` is false when a named collection already represents the same
/// effective runtime state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassiveCollectionSnapshot {
    pub collection_id: String,
    pub collection_name: String,
    pub created: bool,
}

/// List every named collection for a game. Safety is display metadata only.
pub async fn list_collections(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<CollectionSummary>, CollectionError> {
    let named_collections = collection::list_for_game(pool, game_id).await?;
    let active_id = collection::runtime::get(pool, game_id)
        .await?
        .and_then(|state| state.active_collection_id);
    let mut safety_by_collection =
        collection::member_safety_summaries_for_game(pool, game_id).await?;

    let mut summaries = Vec::with_capacity(named_collections.len());
    for mut current in named_collections {
        let safety =
            safety_by_collection
                .remove(&current.id)
                .unwrap_or(collection::MemberSafetySummary {
                    contains_unsafe: false,
                    is_fully_classified: true,
                });
        current.is_safe = !safety.contains_unsafe;
        let mut summary = collection::to_summary(&current, active_id.as_deref());
        summary.is_safety_classified = safety.is_fully_classified;
        summaries.push(summary);
    }
    Ok(summaries)
}

pub async fn create_collection(
    pool: &SqlitePool,
    mut input: CreateCollectionInput,
) -> Result<CollectionSummary, CollectionError> {
    let trimmed_name = input.name.trim().to_string();
    if trimmed_name.is_empty() {
        return Err(CollectionError::Validation(
            "Collection name cannot be empty".to_string(),
        ));
    }
    input.name = trimmed_name;
    let id = uuid::Uuid::new_v4().to_string();
    let mods_path = load_game_mods_path(pool, &input.game_id).await?;
    let save_mode = input.save_mode.unwrap_or({
        if input.source_collection_id.is_some() {
            CreateCollectionMode::CloneSnapshot
        } else {
            CreateCollectionMode::SaveCurrentState
        }
    });
    let runtime_before_create = collection::runtime::get(pool, &input.game_id).await?;
    let draft_to_consume = match save_mode {
        CreateCollectionMode::SaveCurrentState => runtime_before_create
            .as_ref()
            .and_then(|runtime| runtime.draft_collection_id.clone()),
        CreateCollectionMode::CloneSnapshot => {
            let source_id = input.source_collection_id.as_deref();
            runtime_before_create
                .as_ref()
                .and_then(|runtime| runtime.draft_collection_id.as_deref())
                .filter(|draft_id| Some(*draft_id) == source_id)
                .map(str::to_owned)
        }
    };
    let (persisted_mods, persisted_objects, projected_state, collection_is_safe) = match save_mode {
        CreateCollectionMode::CloneSnapshot => {
            let Some(source_collection_id) = input.source_collection_id.as_deref() else {
                return Err(CollectionError::Validation(
                    "Clone snapshot requires a source collection".to_string(),
                ));
            };
            let source = require_collection(pool, source_collection_id).await?;
            if source.game_id != input.game_id {
                return Err(CollectionError::Validation(
                    "Snapshot source does not belong to the active game".to_string(),
                ));
            }

            let snapshot =
                load_projected_collection_state(pool, &source, mods_path.as_deref()).await?;
            let (mods, objects) = collection_members_from_projected_state(&id, &snapshot);
            (mods, objects, snapshot, source.is_safe)
        }
        CreateCollectionMode::SaveCurrentState => {
            if input.source_collection_id.is_some() {
                return Err(CollectionError::Validation(
                    "Save current state cannot use a source collection".to_string(),
                ));
            }

            let (mods, objects) = load_live_runtime_state(pool, &input.game_id).await?;
            if mods.is_empty() {
                return Err(CollectionError::Validation(
                    "A collection must contain at least 1 active mod".to_string(),
                ));
            }
            let collection_is_safe = live_runtime_is_safe(pool, &input.game_id).await?;

            let persisted_mods: Vec<CollectionMod> = mods
                .iter()
                .map(|entry| CollectionMod {
                    collection_id: id.clone(),
                    ..entry.clone()
                })
                .collect();
            let persisted_objects: Vec<CollectionObject> = objects
                .iter()
                .map(|entry| CollectionObject {
                    collection_id: id.clone(),
                    ..entry.clone()
                })
                .collect();
            let projected_state = projected_state::build_projected_state(
                &persisted_mods,
                &persisted_objects,
                mods_path.as_deref(),
            );
            (
                persisted_mods,
                persisted_objects,
                projected_state,
                collection_is_safe,
            )
        }
    };

    let mut tx = pool.begin().await?;
    collection::create_tx(
        &mut tx,
        collection::CreateCollectionRow {
            id: &id,
            game_id: &input.game_id,
            name: &input.name,
            is_safe: collection_is_safe,
        },
    )
    .await?;
    persist_projected_state_tx(
        &mut tx,
        &id,
        &persisted_mods,
        &persisted_objects,
        &projected_state,
    )
    .await?;
    if let Some(draft_id) = draft_to_consume.as_deref() {
        super::runtime::ensure_rollback_collection_is_unreferenced(&mut tx, draft_id).await?;
    }
    if save_mode == CreateCollectionMode::SaveCurrentState {
        collection::runtime::set_active_tx(&mut tx, &input.game_id, Some(&id)).await?;
        collection::safe_mode::refresh_snapshot_if_present_tx(
            &mut tx,
            &input.game_id,
            &projected_state,
        )
        .await?;
        collection::runtime::clear_draft_tx(&mut tx, &input.game_id).await?;
    } else if draft_to_consume.is_some() {
        collection::runtime::clear_draft_tx(&mut tx, &input.game_id).await?;
    }
    if let Some(draft_id) = draft_to_consume.as_deref() {
        collection::delete_tx(&mut tx, draft_id).await?;
    }
    tx.commit().await?;

    load_collection_summary(pool, &input.game_id, &id).await
}

/// Save the current live state without changing the active collection or draft.
///
/// Existing named collections with the same projected signature and effective
/// membership are reused. A different state with the requested canonical name
/// gets the first available ` (n)` suffix.
pub async fn snapshot_live_state_passively(
    pool: &SqlitePool,
    game_id: &str,
    requested_name: &str,
) -> Result<PassiveCollectionSnapshot, CollectionError> {
    let requested_name = requested_name.trim();
    if requested_name.is_empty() {
        return Err(CollectionError::Validation(
            "Collection name cannot be empty".to_string(),
        ));
    }

    let (mods, objects) = load_live_runtime_state(pool, game_id).await?;
    if mods.is_empty() {
        return Err(CollectionError::Validation(
            "A collection must contain at least 1 active mod".to_string(),
        ));
    }
    let is_safe = live_runtime_is_safe(pool, game_id).await?;
    let projected_state = projected_state::build_projected_state(
        &mods,
        &objects,
        load_game_mods_path(pool, game_id).await?.as_deref(),
    );
    let signature = projected_state::signature_for_projected_state(&projected_state);

    let mut tx = pool.begin().await?;
    for collection_id in collection::named_ids_by_signature_tx(&mut tx, game_id, &signature).await?
    {
        if live_runtime_matches_collection_tx(&mut tx, game_id, &collection_id).await? {
            let existing = collection::get_by_id_tx(&mut tx, &collection_id)
                .await?
                .ok_or_else(|| CollectionError::NotFound {
                    id: collection_id.clone(),
                })?;
            tx.commit().await?;
            return Ok(PassiveCollectionSnapshot {
                collection_id: existing.id,
                collection_name: existing.name,
                created: false,
            });
        }
    }

    let name = next_available_collection_name(&mut tx, game_id, requested_name).await?;
    let id = uuid::Uuid::new_v4().to_string();
    let persisted_mods = mods
        .into_iter()
        .map(|member| CollectionMod {
            collection_id: id.clone(),
            ..member
        })
        .collect::<Vec<_>>();
    let persisted_objects = objects
        .into_iter()
        .map(|member| CollectionObject {
            collection_id: id.clone(),
            ..member
        })
        .collect::<Vec<_>>();

    collection::create_tx(
        &mut tx,
        collection::CreateCollectionRow {
            id: &id,
            game_id,
            name: &name,
            is_safe,
        },
    )
    .await?;
    persist_projected_state(
        &mut *tx,
        &id,
        &persisted_mods,
        &persisted_objects,
        &projected_state,
    )
    .await?;
    tx.commit().await?;

    Ok(PassiveCollectionSnapshot {
        collection_id: id,
        collection_name: name,
        created: true,
    })
}

async fn next_available_collection_name(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    requested_name: &str,
) -> Result<String, CollectionError> {
    if !collection::name_exists_tx(conn, game_id, requested_name).await? {
        return Ok(requested_name.to_string());
    }

    for suffix in 2.. {
        let candidate = format!("{requested_name} ({suffix})");
        if !collection::name_exists_tx(conn, game_id, &candidate).await? {
            return Ok(candidate);
        }
    }

    unreachable!("usize suffix space is exhausted")
}

pub async fn delete_collection(
    pool: &SqlitePool,
    game_id: &str,
    id: &str,
) -> Result<(), CollectionError> {
    let collection = require_collection(pool, id).await?;
    require_game_match(&collection, game_id)?;
    if collection.is_draft {
        return Err(CollectionError::Validation(
            "Cannot delete the runtime unsaved snapshot directly".to_string(),
        ));
    }
    ensure_unlocked(&collection)?;
    let mut tx = pool.begin().await?;
    super::runtime::ensure_rollback_collection_is_unreferenced(&mut tx, id).await?;
    collection::runtime::clear_collection_references_tx(&mut tx, id).await?;
    collection::delete_tx(&mut tx, id).await?;
    tx.commit().await?;

    Ok(())
}

pub async fn update_collection(
    pool: &SqlitePool,
    input: UpdateCollectionInput,
) -> Result<CollectionSummary, CollectionError> {
    let collection = require_collection(pool, &input.id).await?;
    require_game_match(&collection, &input.game_id)?;
    if collection.is_draft {
        return Err(CollectionError::Validation(
            "Cannot modify the runtime unsaved snapshot directly".to_string(),
        ));
    }
    if input.name.is_some() || input.sync_ini_preferences.is_some() || input.swaplock_mode.is_some()
    {
        ensure_unlocked(&collection)?;
    }
    if let Some(ref name) = input.name {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CollectionError::Validation(
                "Collection name cannot be empty".to_string(),
            ));
        }
        collection::rename(pool, &collection, trimmed).await?;
    }
    if let Some(sync_ini) = input.sync_ini_preferences {
        collection::update_sync_ini_preferences(pool, &collection.id, sync_ini).await?;
    }
    if let Some(mode) = input.swaplock_mode {
        collection::update_swaplock_mode(pool, &collection.id, mode).await?;
    }
    load_collection_summary(pool, &input.game_id, &input.id).await
}

pub(super) async fn load_collection_summary(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
) -> Result<CollectionSummary, CollectionError> {
    let mut updated = require_collection(pool, collection_id).await?;
    let safety = collection::member_safety_summary(pool, game_id, &updated.id).await?;
    updated.is_safe = !safety.contains_unsafe;
    let runtime = collection::runtime::get(pool, game_id).await?;
    let active_id = runtime
        .as_ref()
        .and_then(|state| state.active_collection_id.as_deref());
    let mut summary = collection::to_summary(&updated, active_id);
    summary.is_safety_classified = safety.is_fully_classified;
    Ok(summary)
}

pub(super) fn ensure_unlocked(
    collection: &crate::modules::collections::domain::collection::Collection,
) -> Result<(), CollectionError> {
    if collection.is_locked {
        return Err(CollectionError::Validation(format!(
            "Collection '{}' is locked; unlock it before editing or deleting",
            collection.name
        )));
    }
    Ok(())
}

pub async fn set_collection_locked(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    is_locked: bool,
) -> Result<CollectionSummary, CollectionError> {
    let collection = require_collection(pool, collection_id).await?;
    require_game_match(&collection, game_id)?;
    if collection.is_draft {
        return Err(CollectionError::Validation(
            "Cannot lock the runtime unsaved snapshot directly".to_string(),
        ));
    }
    collection::set_locked(pool, &collection.id, is_locked).await?;
    load_collection_summary(pool, game_id, collection_id).await
}

pub async fn replace_collection_mod_member(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    old_mod_path: &str,
    new_mod_id: &str,
) -> Result<CollectionSummary, CollectionError> {
    let collection = require_collection(pool, collection_id).await?;
    require_game_match(&collection, game_id)?;
    if collection.is_draft {
        return Err(CollectionError::Validation(
            "Cannot modify the runtime unsaved snapshot directly".to_string(),
        ));
    }
    ensure_unlocked(&collection)?;

    type ReplacementRow = (String, String, Option<String>, i64, Option<String>);
    let replacement: Option<ReplacementRow> = sqlx::query_as(
        r#"SELECT id, folder_path, object_id, is_safe, safety_source
               FROM mods
               WHERE game_id = ? AND id = ?"#,
    )
    .bind(game_id)
    .bind(new_mod_id)
    .fetch_optional(pool)
    .await?;
    let (resolved_mod_id, new_folder_path, new_object_id, is_safe, safety_source) = replacement
        .ok_or_else(|| {
            CollectionError::Validation(format!(
                "Replacement mod '{new_mod_id}' was not found for game '{game_id}'"
            ))
        })?;
    let (logical_new_path, _, _) = collection::collection_path_keys(&new_folder_path);

    let mut tx = pool.begin().await?;
    let (_logical_new_path, replaced) = collection::replace_member_row_tx(
        &mut tx,
        game_id,
        &collection.id,
        old_mod_path,
        &resolved_mod_id,
        &logical_new_path,
        new_object_id.as_deref(),
        is_safe,
        safety_source.as_deref(),
    )
    .await?;
    if !replaced {
        return Err(CollectionError::Validation(format!(
            "Collection member '{old_mod_path}' was not found in '{}'",
            collection.name
        )));
    }

    let mods_path = collection::get_projection_context(&mut tx, &collection.id).await?;
    let mods = collection::get_mods_tx(&mut tx, &collection.id).await?;
    let objects = collection::get_objects_tx(&mut tx, &collection.id).await?;
    let projected_state = crate::modules::workspace::api::projected_state::build_projected_state(
        &mods,
        &objects,
        mods_path.as_deref(),
    );
    super::projection::persist_projected_state_tx(
        &mut tx,
        &collection.id,
        &mods,
        &objects,
        &projected_state,
    )
    .await?;
    let has_unsafe = mods
        .iter()
        .any(|m| m.safety_source.as_deref().unwrap_or("unknown") != "unknown" && !m.is_safe);
    collection::update_safety_summary_tx(&mut tx, &collection.id, !has_unsafe).await?;
    tx.commit().await?;

    load_collection_summary(pool, game_id, collection_id).await
}
