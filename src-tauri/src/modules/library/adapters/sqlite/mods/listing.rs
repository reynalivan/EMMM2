//! Multi-row reads: mod sets scoped by game or object.

use std::collections::{HashMap, HashSet};

use super::types::{ModSubtreeEntry, ReconcileModRow};
use crate::modules::system::api::domain::mod_path::ModFolderPath;
use crate::modules::workspace::api::is_effectively_enabled_path;
use crate::shared::path_key::folder_path_key;
use sqlx::{QueryBuilder, Sqlite, SqlitePool};
use std::path::Path;

#[path = "randomizer_queries.rs"]
mod randomizer_queries;
pub use randomizer_queries::*;

pub async fn get_rows_for_reconcile(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
) -> Result<Vec<ReconcileModRow>, sqlx::Error> {
    sqlx::query_as::<_, ReconcileModRow>(
        "SELECT id, folder_path, folder_path_key, actual_name, status, object_id, COALESCE(is_safe, 1) as is_safe, safety_source, object_type, filesystem_identity FROM mods WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_all(&mut *conn)
    .await
}

fn push_root_key_predicate<'a>(
    query: &mut QueryBuilder<'a, Sqlite>,
    root_keys: &'a [String],
    column: &str,
) {
    query.push(" AND (");
    for (position, root_key) in root_keys.iter().enumerate() {
        if position > 0 {
            query.push(" OR ");
        }
        let descendant_start = format!("{root_key}/");
        let descendant_end = format!("{root_key}0");
        query
            .push("(")
            .push(column)
            .push(" = ")
            .push_bind(root_key)
            .push(" OR (")
            .push(column)
            .push(" >= ")
            .push_bind(descendant_start)
            .push(" AND ")
            .push(column)
            .push(" < ")
            .push_bind(descendant_end)
            .push("))");
    }
    query.push(")");
}

/// Indexed rows for only the roots and physical identities participating in a
/// scoped disk projection. The range predicate keeps descendant lookup on the
/// `(game_id, folder_path_key)` index without wildcard scans.
pub async fn get_rows_for_reconcile_scope(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    root_keys: &[String],
    filesystem_identities: &[String],
) -> Result<Vec<ReconcileModRow>, sqlx::Error> {
    // Three binds per root plus game_id remain below SQLite's common limit.
    const ROOT_CHUNK_SIZE: usize = 250;
    const IDENTITY_CHUNK_SIZE: usize = 900;
    let mut rows = Vec::new();
    let mut seen_ids = HashSet::new();

    for keys in root_keys.chunks(ROOT_CHUNK_SIZE) {
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id, folder_path, folder_path_key, actual_name, status, object_id, COALESCE(is_safe, 1) as is_safe, safety_source, object_type, filesystem_identity FROM mods WHERE game_id = ",
        );
        query.push_bind(game_id);
        push_root_key_predicate(&mut query, keys, "folder_path_key");
        for row in query
            .build_query_as::<ReconcileModRow>()
            .fetch_all(&mut *conn)
            .await?
        {
            if seen_ids.insert(row.id.clone()) {
                rows.push(row);
            }
        }
    }

    for identities in filesystem_identities.chunks(IDENTITY_CHUNK_SIZE) {
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id, folder_path, folder_path_key, actual_name, status, object_id, COALESCE(is_safe, 1) as is_safe, safety_source, object_type, filesystem_identity FROM mods WHERE game_id = ",
        );
        query.push_bind(game_id);
        query.push(" AND filesystem_identity IN (");
        {
            let mut separated = query.separated(", ");
            for identity in identities {
                separated.push_bind(identity);
            }
        }
        query.push(")");
        for row in query
            .build_query_as::<ReconcileModRow>()
            .fetch_all(&mut *conn)
            .await?
        {
            if seen_ids.insert(row.id.clone()) {
                rows.push(row);
            }
        }
    }

    Ok(rows)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ExactRuntimeMod {
    pub id: String,
    pub folder_path: String,
    pub status: i64,
    pub has_descendants: i64,
}

/// Resolve exact terminal mod rows after a committed rename. The correlated
/// descendant probe uses the `(game_id, folder_path_key)` index and lets the
/// runtime queue distinguish a leaf toggle from a parent toggle without
/// materializing the parent's complete subtree.
pub async fn get_exact_runtime_mods_for_paths(
    pool: &SqlitePool,
    game_id: &str,
    mods_root: &Path,
    folder_paths: &[String],
) -> Result<Vec<ExactRuntimeMod>, sqlx::Error> {
    const PATH_CHUNK_SIZE: usize = 900;
    let mods_root = mods_root.to_string_lossy();
    let keys = folder_paths
        .iter()
        .map(|path| folder_path_key(path, Some(&mods_root)))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let mut rows = Vec::with_capacity(keys.len());
    for chunk in keys.chunks(PATH_CHUNK_SIZE) {
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT candidate.id, candidate.folder_path, candidate.status, \
             EXISTS(SELECT 1 FROM mods descendant \
                    WHERE descendant.game_id = candidate.game_id \
                      AND descendant.folder_path_key >= candidate.folder_path_key || '/' \
                      AND descendant.folder_path_key < candidate.folder_path_key || '0' \
                    LIMIT 1) AS has_descendants \
             FROM mods candidate WHERE candidate.game_id = ",
        );
        query
            .push_bind(game_id)
            .push(" AND candidate.folder_path_key IN (");
        {
            let mut separated = query.separated(", ");
            for key in chunk {
                separated.push_bind(key);
            }
        }
        query.push(")");
        rows.extend(
            query
                .build_query_as::<ExactRuntimeMod>()
                .fetch_all(pool)
                .await?,
        );
    }
    Ok(rows)
}

#[derive(Clone, Copy)]
pub struct SafetyClassification {
    pub is_safe: bool,
    pub is_classified: bool,
}

/// Last-known safety classification keyed by the canonical relative mod path.
#[allow(dead_code)]
pub async fn get_safety_by_folder_path_key(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<HashMap<String, SafetyClassification>, sqlx::Error> {
    let rows: Vec<(String, bool, String)> = sqlx::query_as(
        "SELECT folder_path_key, COALESCE(is_safe, 1), COALESCE(safety_source, 'unknown') FROM mods WHERE game_id = ?",
    )
            .bind(game_id)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(key, is_safe, source)| {
            (
                key,
                SafetyClassification {
                    is_safe,
                    is_classified: source != crate::shared::safety_constants::SAFETY_SOURCE_UNKNOWN,
                },
            )
        })
        .collect())
}

/// Returns classifications for one folder and its descendants. The LIKE value
/// escapes user-controlled path characters so `%` and `_` remain literal path
/// bytes rather than widening the requested subtree.
pub async fn get_safety_for_folder_subtree(
    pool: &SqlitePool,
    game_id: &str,
    folder_path_key: &str,
) -> Result<HashMap<String, SafetyClassification>, sqlx::Error> {
    let (lower_bound, upper_bound) =
        crate::shared::path_key::descendant_path_key_bounds(folder_path_key);
    let rows: Vec<(String, bool, String)> = sqlx::query_as(
        "SELECT folder_path_key, COALESCE(is_safe, 1), COALESCE(safety_source, 'unknown') FROM mods WHERE game_id = ? AND (folder_path_key = ? OR (folder_path_key >= ? AND folder_path_key < ?))",
    )
    .bind(game_id)
    .bind(folder_path_key)
    .bind(lower_bound)
    .bind(upper_bound)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(key, is_safe, source)| {
            (
                key,
                SafetyClassification {
                    is_safe,
                    is_classified: source != crate::shared::safety_constants::SAFETY_SOURCE_UNKNOWN,
                },
            )
        })
        .collect())
}

/// Indexed terminal mods beneath one folder. Disk reconcile runs before a
/// workspace switch, so these rows are a fresh projection of the filesystem
/// used only to describe a pending parent-enable operation.
pub async fn get_mods_for_folder_subtree(
    pool: &SqlitePool,
    game_id: &str,
    folder_path_key: &str,
) -> Result<Vec<ModSubtreeEntry>, sqlx::Error> {
    let (lower_bound, upper_bound) =
        crate::shared::path_key::descendant_path_key_bounds(folder_path_key);
    sqlx::query_as::<_, ModSubtreeEntry>(
        "SELECT actual_name, folder_path FROM mods
         WHERE game_id = ? AND (folder_path_key = ? OR (folder_path_key >= ? AND folder_path_key < ?))
         ORDER BY folder_path_key",
    )
    .bind(game_id)
    .bind(folder_path_key)
    .bind(lower_bound)
    .bind(upper_bound)
    .fetch_all(pool)
    .await
}
pub async fn get_enabled_mods_paths(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<ModFolderPath>, sqlx::Error> {
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT folder_path FROM mods WHERE game_id = ? AND status = 1")
            .bind(game_id)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .filter(|path| is_effectively_enabled_path(path))
        .map(ModFolderPath::from_stored)
        .collect())
}

/// Filters sibling paths for `EnableOnlyThis` so mods targeting a different
/// concrete sub-skin stay enabled alongside the target mod.
/// Shared/untagged target mods (target_skin = None) fall back to disabling all siblings.
pub fn filter_sibling_paths_by_target_skin(
    target_skin: Option<&str>,
    siblings: Vec<(String, Option<String>)>,
) -> Vec<String> {
    let normalized_target = target_skin
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    siblings
        .into_iter()
        .filter(|(_, sibling_skin)| match &normalized_target {
            None => true,
            Some(target) => match sibling_skin
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                None => true,
                Some(sib) => sib.eq_ignore_ascii_case(target),
            },
        })
        .map(|(path, _)| path)
        .collect()
}

pub async fn get_mod_target_skin(
    pool: &SqlitePool,
    game_id: &str,
    mod_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT target_skin FROM mods WHERE game_id = ? AND id = ?",
    )
    .bind(game_id)
    .bind(mod_id)
    .fetch_optional(pool)
    .await
    .map(Option::flatten)
}

pub async fn get_enabled_siblings_paths(
    pool: &SqlitePool,
    object_id: &str,
    game_id: &str,
    exclude_mod_id: Option<&str>,
) -> Result<Vec<String>, sqlx::Error> {
    get_enabled_siblings_paths_for_skin(pool, object_id, game_id, exclude_mod_id, None).await
}

pub async fn get_enabled_siblings_paths_for_skin(
    pool: &SqlitePool,
    object_id: &str,
    game_id: &str,
    exclude_mod_id: Option<&str>,
    target_skin: Option<&str>,
) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT folder_path, target_skin FROM mods
         WHERE object_id = ? AND game_id = ? AND status = 1
         AND (? IS NULL OR id != ?)",
    )
    .bind(object_id)
    .bind(game_id)
    .bind(exclude_mod_id)
    .bind(exclude_mod_id)
    .fetch_all(pool)
    .await?;
    let active = rows
        .into_iter()
        .filter(|(path, _)| is_effectively_enabled_path(path))
        .collect();
    Ok(filter_sibling_paths_by_target_skin(target_skin, active))
}

/// All terminal mod paths owned by an Object, including rows currently hidden
/// below a disabled ancestor. Randomizer exclusive activation needs this to
/// prevent an ancestor rename from exposing sibling mods at the same time.
#[allow(dead_code)]
pub async fn get_object_mod_paths(
    pool: &SqlitePool,
    game_id: &str,
    object_id: &str,
    exclude_mod_id: Option<&str>,
) -> Result<Vec<String>, sqlx::Error> {
    get_object_mod_paths_for_skin(pool, game_id, object_id, exclude_mod_id, None).await
}

pub async fn get_object_mod_paths_for_skin(
    pool: &SqlitePool,
    game_id: &str,
    object_id: &str,
    exclude_mod_id: Option<&str>,
    target_skin: Option<&str>,
) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT folder_path, target_skin FROM mods
         WHERE object_id = ? AND game_id = ? AND (? IS NULL OR id != ?)
         ORDER BY folder_path_key",
    )
    .bind(object_id)
    .bind(game_id)
    .bind(exclude_mod_id)
    .bind(exclude_mod_id)
    .fetch_all(pool)
    .await?;
    Ok(filter_sibling_paths_by_target_skin(target_skin, rows))
}

#[cfg(test)]
mod skin_isolation_tests {
    use super::filter_sibling_paths_by_target_skin;

    #[test]
    fn target_skin_only_disables_matching_and_shared_siblings() {
        let siblings = vec![
            ("Amber/DefaultMod".to_string(), Some("Default".to_string())),
            (
                "Amber/OutriderMod".to_string(),
                Some("100% Outrider".to_string()),
            ),
            ("Amber/SharedMod".to_string(), None),
        ];
        let to_disable =
            filter_sibling_paths_by_target_skin(Some("100% Outrider"), siblings.clone());
        assert_eq!(to_disable, vec!["Amber/OutriderMod", "Amber/SharedMod"]);

        let fallback = filter_sibling_paths_by_target_skin(None, siblings);
        assert_eq!(fallback.len(), 3);
    }
}

/// Effective active mod names for one Object. A terminal row under a disabled
/// ancestor is not runtime-active even if its stale projection says enabled.
pub async fn get_effectively_enabled_mod_names(
    pool: &SqlitePool,
    game_id: &str,
    object_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    get_effectively_enabled_mod_names_for_skin(pool, game_id, object_id, None).await
}

pub async fn get_effectively_enabled_mod_names_for_skin(
    pool: &SqlitePool,
    game_id: &str,
    object_id: &str,
    target_skin: Option<&str>,
) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT actual_name, folder_path, target_skin FROM mods WHERE game_id = ? AND object_id = ? AND status = 1 ORDER BY folder_path_key",
    )
    .bind(game_id)
    .bind(object_id)
    .fetch_all(pool)
    .await?;
    let normalized_target = target_skin
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    Ok(rows
        .into_iter()
        .filter(|(_, path, sibling_skin)| {
            if !is_effectively_enabled_path(path) {
                return false;
            }
            match &normalized_target {
                None => true,
                Some(target) => match sibling_skin
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    None => true,
                    Some(sib) => sib.eq_ignore_ascii_case(target),
                },
            }
        })
        .map(|(name, _, _)| name)
        .collect())
}

pub async fn get_enabled_duplicates(
    pool: &SqlitePool,
    object_id: &str,
    game_id: &str,
    exclude_mod_id: Option<&str>,
) -> Result<Vec<(String, ModFolderPath, String)>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (String, String, String)>(
        "SELECT id, folder_path, actual_name FROM mods
         WHERE object_id = ? AND game_id = ? AND status = 1
         AND (? IS NULL OR id != ?)",
    )
    .bind(object_id)
    .bind(game_id)
    .bind(exclude_mod_id)
    .bind(exclude_mod_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, path, _)| is_effectively_enabled_path(path))
        .map(|(id, path, name)| (id, ModFolderPath::from_stored(path), name))
        .collect())
}

#[cfg(test)]
pub async fn get_enabled_mods_names_and_paths(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<(String, ModFolderPath)>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT actual_name, folder_path FROM mods WHERE game_id = ? AND status = 1",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, path)| is_effectively_enabled_path(path))
        .map(|(name, path)| (name, ModFolderPath::from_stored(path)))
        .collect())
}

#[cfg(test)]
#[path = "tests/listing_tests.rs"]
mod tests;

pub async fn get_all_mods_id_and_paths_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
) -> Result<Vec<(String, ModFolderPath, bool)>, sqlx::Error> {
    let rows: Vec<(String, String, bool)> =
        sqlx::query_as("SELECT id, folder_path, COALESCE(is_safe, 1) FROM mods WHERE game_id = ?")
            .bind(game_id)
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, path, is_safe)| (id, ModFolderPath::from_stored(path), is_safe))
        .collect())
}
