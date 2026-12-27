//! Live (unsaved) runtime state read from the DB and shaped as collection members.

use crate::modules::collections::adapters::sqlite as collection;
use crate::modules::collections::application::collection::preview_tree::resolve_preview_terminal_metadata_with_resolver;
use crate::modules::collections::domain::collection::{CollectionMod, CollectionObject};
pub(crate) use crate::modules::workspace::api::is_effectively_enabled_path as is_mod_effectively_active;
use crate::shared::errors::CollectionError;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;
use std::path::Path;

fn is_object_enabled(path_key: Option<&str>) -> bool {
    let Some(path_key) = path_key else {
        return true;
    };

    is_mod_effectively_active(path_key)
}

pub(crate) async fn load_live_runtime_state(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<(Vec<CollectionMod>, Vec<CollectionObject>), CollectionError> {
    let mods_path = load_game_mods_path(pool, game_id).await?;
    let mut conn = pool.acquire().await?;
    load_live_runtime_state_tx(&mut conn, game_id, mods_path.as_deref()).await
}

pub(crate) async fn load_live_runtime_state_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
    mods_path: Option<&str>,
) -> Result<(Vec<CollectionMod>, Vec<CollectionObject>), CollectionError> {
    let current_objects = collection::get_live_objects_tx(conn, game_id).await?;
    let current_objects: Vec<CollectionObject> = current_objects
        .into_iter()
        .map(|object| CollectionObject {
            is_enabled: is_object_enabled(object.path_key.as_deref()),
            ..object
        })
        .collect();
    let current_mod_rows = collection::get_live_active_mod_rows_tx(conn, game_id)
        .await?
        .into_iter()
        .filter(|row| is_mod_effectively_active(&row.mod_path))
        .collect();
    Ok(build_live_runtime_state(
        current_mod_rows,
        current_objects,
        mods_path,
    ))
}

fn build_live_runtime_state(
    current_mod_rows: Vec<collection::LiveActiveModRow>,
    current_objects: Vec<CollectionObject>,
    mods_path: Option<&str>,
) -> (Vec<CollectionMod>, Vec<CollectionObject>) {
    let current_objects_by_id: HashMap<&str, &CollectionObject> = current_objects
        .iter()
        .map(|object| (object.object_id.as_str(), object))
        .collect();

    let mut current_mods = Vec::with_capacity(current_mod_rows.len());
    let mut resolver =
        crate::modules::workspace::api::domain::classifier::TerminalFolderResolver::default();
    for row in current_mod_rows {
        let mod_id = row.mod_id;
        let mod_path = row.mod_path;
        let mod_path_key = row.mod_path_key;
        let object_id = row.object_id;
        let display_name = row.display_name;
        let is_safe = row.is_safe;
        let safety_source = row.safety_source;
        let preview_object = current_objects_by_id.get(object_id.as_str()).copied();
        let preview_seed = CollectionMod {
            kind: crate::modules::collections::domain::collection::MemberKind::Mod,
            collection_id: String::new(),
            mod_id: Some(mod_id.clone()),
            mod_path: mod_path.clone(),
            mod_path_key: Some(mod_path_key.clone()),
            object_id: object_id.clone(),
            display_name: Some(display_name.clone()),
            preview_path: None,
            node_type: None,
            warnings: Vec::new(),
            is_enabled: true,
            is_safe,
            safety_source: safety_source.clone(),
        };
        let preview_metadata = resolve_preview_terminal_metadata_with_resolver(
            preview_object,
            &preview_seed,
            mods_path,
            &mut resolver,
        );

        current_mods.push(CollectionMod {
            kind: crate::modules::collections::domain::collection::MemberKind::Mod,
            collection_id: String::new(),
            mod_id: Some(mod_id),
            mod_path,
            mod_path_key: Some(mod_path_key),
            object_id,
            display_name: Some(display_name),
            preview_path: preview_metadata.preview_path,
            node_type: preview_metadata.node_type,
            warnings: preview_metadata.warnings,
            is_enabled: true,
            is_safe,
            safety_source,
        });
    }

    (current_mods, current_objects)
}

pub(crate) async fn load_apply_projection_state(
    pool: &SqlitePool,
    game_id: &str,
    targets: &[CollectionObject],
) -> Result<(Vec<CollectionMod>, Vec<CollectionObject>), CollectionError> {
    let mods_path = load_game_mods_path(pool, game_id).await?;
    let objects = collection::get_live_objects(pool, game_id).await?;
    let activating_paths = objects
        .iter()
        .filter(|object| !is_object_enabled(object.path_key.as_deref()))
        .filter(|object| {
            targets
                .iter()
                .any(|target| target.object_id == object.object_id && target.is_enabled)
        })
        .filter_map(|object| object.path_key.as_deref())
        .collect::<Vec<_>>();
    let rows = collection::get_live_active_mod_rows(pool, game_id)
        .await?
        .into_iter()
        .filter(|row| {
            is_mod_effectively_active(&row.mod_path)
                || activating_paths.iter().any(|parent| {
                    crate::shared::path_key::strip_path_prefix_preserve_display(
                        &row.mod_path,
                        parent,
                        None,
                    )
                    .is_some_and(|suffix| is_mod_effectively_active(&suffix))
                })
        })
        .collect();
    let objects = objects
        .into_iter()
        .map(|object| CollectionObject {
            is_enabled: is_object_enabled(object.path_key.as_deref()),
            ..object
        })
        .collect();
    Ok(build_live_runtime_state(
        rows,
        objects,
        mods_path.as_deref(),
    ))
}

/// Absolute roots of the active mods that a current-runtime snapshot records.
///
/// Folder-conflict candidates use filesystem paths, while `mods.folder_path`
/// is stored relative to the configured Mods root.
pub(crate) async fn active_runtime_snapshot_scope_paths(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<String>, CollectionError> {
    let mods_path = crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| {
            CollectionError::Validation(format!("Game '{game_id}' has no configured Mods path"))
        })?;
    let mods_root = Path::new(&mods_path);
    let active_paths =
        crate::modules::library::api::sqlite::mods::get_enabled_mods_paths(pool, game_id).await?;

    Ok(active_paths
        .into_iter()
        .map(|path| path.resolve(mods_root).to_string_lossy().to_string())
        .collect())
}

pub(crate) async fn live_runtime_is_safe(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<bool, CollectionError> {
    let active_mods = collection::get_live_active_mod_rows(pool, game_id).await?;
    Ok(super::SafetySummary::from_flags(
        active_mods
            .iter()
            .filter(|member| is_mod_effectively_active(&member.mod_path))
            .map(|member| (member.is_safe, member.safety_source.as_deref())),
    )
    .is_safe())
}

pub(crate) async fn load_game_mods_path(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<String>, CollectionError> {
    Ok(crate::modules::games::api::sqlite::game::get_configured_mods_path(pool, game_id).await?)
}

pub(crate) struct LiveRuntimeSummary {
    pub active_mod_count: usize,
    pub object_count: usize,
    pub enabled_object_count: usize,
    pub is_safe: bool,
    pub is_safety_classified: bool,
}

pub(crate) async fn load_live_runtime_summary_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
) -> Result<LiveRuntimeSummary, CollectionError> {
    let objects = collection::get_live_objects_tx(conn, game_id).await?;
    let active_mods = collection::get_live_active_mod_rows_tx(conn, game_id).await?;
    let effectively_active_mods = active_mods
        .iter()
        .filter(|member| is_mod_effectively_active(&member.mod_path))
        .collect::<Vec<_>>();
    let safety = super::SafetySummary::from_flags(
        effectively_active_mods
            .iter()
            .map(|member| (member.is_safe, member.safety_source.as_deref())),
    );

    Ok(LiveRuntimeSummary {
        active_mod_count: effectively_active_mods.len(),
        object_count: objects.len(),
        enabled_object_count: objects
            .iter()
            .filter(|object| is_object_enabled(object.path_key.as_deref()))
            .count(),
        is_safe: safety.is_safe(),
        is_safety_classified: safety.is_fully_classified,
    })
}

pub(crate) async fn live_runtime_matches_collection_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
    collection_id: &str,
    mods_path: Option<&str>,
) -> Result<bool, CollectionError> {
    let live_mods = collection::get_live_active_mod_rows_tx(conn, game_id).await?;
    let collection_members =
        collection::get_runtime_collection_membership_tx(conn, collection_id).await?;
    let live_mod_paths = live_mods
        .iter()
        .filter(|member| is_mod_effectively_active(&member.mod_path))
        .map(|member| crate::shared::path_key::folder_path_key(&member.mod_path_key, mods_path))
        .collect::<std::collections::HashSet<_>>();
    let collection_mod_paths = collection_members
        .mod_path_keys
        .iter()
        .map(|key| crate::shared::path_key::folder_path_key(key, mods_path))
        .collect::<std::collections::HashSet<_>>();
    if live_mod_paths != collection_mod_paths {
        return Ok(false);
    }

    let live_objects = collection::get_live_objects_tx(conn, game_id).await?;
    let live_object_states = live_objects
        .into_iter()
        .filter_map(|object| {
            object.path_key.map(|path_key| {
                (
                    crate::shared::path_key::folder_path_key(&path_key, None),
                    is_object_enabled(Some(path_key.as_str())),
                )
            })
        })
        .collect::<HashMap<_, _>>();
    let collection_object_states = collection_members
        .object_states
        .into_iter()
        .map(|(path_key, is_enabled)| {
            (
                crate::shared::path_key::folder_path_key(&path_key, None),
                is_enabled,
            )
        })
        .collect::<HashMap<_, _>>();

    Ok(live_object_states == collection_object_states)
}
