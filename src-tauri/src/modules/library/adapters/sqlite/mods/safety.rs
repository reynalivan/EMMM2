//! Mod safety classification and its provenance.

use super::paths::get_game_mod_path;
use crate::shared::path_key::folder_path_key;
use crate::shared::safety_constants::SAFETY_SOURCE_MANUAL;
use sqlx::SqlitePool;

pub async fn get_manual_is_safe_by_key(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    folder_path_key: &str,
) -> Result<Option<bool>, sqlx::Error> {
    let row: Option<(bool, Option<String>)> = sqlx::query_as(
        "SELECT COALESCE(is_safe, 1), safety_source FROM mods WHERE game_id = ? AND folder_path_key = ?",
    )
    .bind(game_id)
    .bind(folder_path_key)
    .fetch_optional(&mut *conn)
    .await?;

    Ok(row.and_then(|(is_safe, safety_source)| {
        (safety_source.as_deref() == Some(SAFETY_SOURCE_MANUAL)).then_some(is_safe)
    }))
}

pub async fn set_mod_safe_by_path(
    pool: &SqlitePool,
    game_id: &str,
    folder_path: &str,
    safe: bool,
) -> Result<(), sqlx::Error> {
    let mods_path = get_game_mod_path(pool, game_id).await?;
    sqlx::query(
        "UPDATE mods SET is_safe = ?, safety_source = ? WHERE folder_path_key = ? AND game_id = ?",
    )
    .bind(safe)
    .bind(SAFETY_SOURCE_MANUAL)
    .bind(folder_path_key(folder_path, mods_path.as_deref()))
    .bind(game_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn any_unsafe_mod_for_keys(
    pool: &SqlitePool,
    game_id: &str,
    keys: &[String],
) -> Result<bool, sqlx::Error> {
    if keys.is_empty() {
        return Ok(false);
    }
    for chunk in keys.chunks(900) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT EXISTS (SELECT 1 FROM mods WHERE game_id = ",
        );
        qb.push_bind(game_id);
        qb.push(" AND COALESCE(is_safe, 1) = 0 AND folder_path_key IN (");
        let mut separated = qb.separated(", ");
        for key in chunk {
            separated.push_bind(key);
        }
        separated.push_unseparated("))");
        let found: bool = qb.build_query_scalar().fetch_one(pool).await?;
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Checks whether enabling any folder in `keys` would activate an unsafe mod,
/// either at the exact key or as an active descendant under a disabled container/object.
pub async fn any_unsafe_mod_in_subtrees(
    pool: &SqlitePool,
    game_id: &str,
    keys: &[String],
) -> Result<bool, sqlx::Error> {
    if any_unsafe_mod_for_keys(pool, game_id, keys).await? {
        return Ok(true);
    }
    if keys.is_empty() {
        return Ok(false);
    }

    for chunk in keys.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT folder_path, folder_path_key FROM mods WHERE game_id = ",
        );
        qb.push_bind(game_id);
        qb.push(" AND COALESCE(is_safe, 1) = 0 AND (");
        for (idx, key) in chunk.iter().enumerate() {
            if idx > 0 {
                qb.push(" OR ");
            }
            let prefix = format!("{}/%", escape_like(key));
            qb.push("folder_path_key LIKE ");
            qb.push_bind(prefix);
            qb.push(" ESCAPE '\\'");
        }
        qb.push(")");

        let descendant_rows: Vec<(String, String)> = qb.build_query_as().fetch_all(pool).await?;
        for (row_path, row_key) in descendant_rows {
            for key in chunk {
                let Some(suffix_key) = row_key
                    .strip_prefix(key.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
                else {
                    continue;
                };
                if suffix_key.is_empty() {
                    continue;
                }
                let suffix_depth = suffix_key.split('/').count();
                let stays_disabled = row_path
                    .split(['/', '\\'])
                    .filter(|seg| !seg.is_empty())
                    .rev()
                    .take(suffix_depth)
                    .any(crate::modules::workspace::domain::normalizer::is_disabled_folder);
                if !stays_disabled {
                    return Ok(true);
                }
            }
        }
    }

    Ok(false)
}
