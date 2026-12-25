//! Single-row lookups addressed by folder path or object id.

use super::paths::get_game_mod_path;
use crate::modules::system::api::domain::mod_path::ModFolderPath;
use crate::shared::path_key::folder_path_key;
use sqlx::{Row, SqlitePool};

pub async fn get_mod_folder_and_object_by_id(
    pool: &SqlitePool,
    game_id: &str,
    mod_id: &str,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    sqlx::query_as("SELECT folder_path, object_id FROM mods WHERE game_id = ? AND id = ?")
        .bind(game_id)
        .bind(mod_id)
        .fetch_optional(pool)
        .await
}

pub async fn get_mod_by_object_id(
    pool: &SqlitePool,
    object_id: &str,
) -> Result<Option<(String, ModFolderPath)>, sqlx::Error> {
    let row = sqlx::query("SELECT id, folder_path FROM mods WHERE object_id = ? LIMIT 1")
        .bind(object_id)
        .fetch_optional(pool)
        .await?;

    if let Some(r) = row {
        Ok(Some((
            r.try_get("id")?,
            ModFolderPath::from_stored(r.try_get::<String, _>("folder_path")?),
        )))
    } else {
        Ok(None)
    }
}

pub async fn get_mod_id_and_status_by_path(
    pool: &SqlitePool,
    folder_path: &str,
    game_id: &str,
) -> Result<Option<(String, Option<String>, i64)>, sqlx::Error> {
    get_mod_id_and_status_by_path_tx(&mut *pool.acquire().await?, folder_path, game_id).await
}

pub async fn get_mod_id_and_status_by_path_tx(
    conn: &mut sqlx::SqliteConnection,
    folder_path: &str,
    game_id: &str,
) -> Result<Option<(String, Option<String>, i64)>, sqlx::Error> {
    let mods_path = get_game_mod_path(&mut *conn, game_id).await?;
    sqlx::query_as(
        "SELECT id, object_id, status FROM mods WHERE folder_path_key = ? AND game_id = ?",
    )
    .bind(folder_path_key(folder_path, mods_path.as_deref()))
    .bind(game_id)
    .fetch_optional(conn)
    .await
}

pub async fn find_object_thumbnail_by_mod_or_object_key(
    pool: &SqlitePool,
    game_id: &str,
    folder_path_key: &str,
) -> Result<(Option<String>, Option<String>), sqlx::Error> {
    let mod_object_thumb: Option<String> = sqlx::query_scalar(
        "SELECT o.thumbnail_path
         FROM mods m
         JOIN objects o ON o.id = m.object_id
         WHERE m.game_id = ? AND m.folder_path_key = ?
           AND o.thumbnail_path IS NOT NULL AND TRIM(o.thumbnail_path) != ''
         LIMIT 1",
    )
    .bind(game_id)
    .bind(folder_path_key)
    .fetch_optional(pool)
    .await?;

    let direct_object_thumb: Option<String> = sqlx::query_scalar(
        "SELECT thumbnail_path
         FROM objects
         WHERE game_id = ? AND folder_path_key = ?
           AND thumbnail_path IS NOT NULL AND TRIM(thumbnail_path) != ''
         LIMIT 1",
    )
    .bind(game_id)
    .bind(folder_path_key)
    .fetch_optional(pool)
    .await?;

    Ok((mod_object_thumb, direct_object_thumb))
}

/// Same row as [`get_mod_id_and_status_by_path`] without the status column.
pub async fn get_mod_id_and_object_id_by_path(
    pool: &sqlx::SqlitePool,
    folder_path: &str,
    game_id: &str,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    Ok(get_mod_id_and_status_by_path(pool, folder_path, game_id)
        .await?
        .map(|(id, object_id, _status)| (id, object_id)))
}
