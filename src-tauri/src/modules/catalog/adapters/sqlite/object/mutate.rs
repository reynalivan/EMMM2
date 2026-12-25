use sqlx::SqlitePool;

use crate::modules::games::api::domain::models::ItemStatus;
use crate::shared::path_key::{canonical_name_key, folder_path_key};
use crate::shared::sql::escape_like;

pub(crate) async fn clear_catalog_thumbnail_references(
    pool: &SqlitePool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE objects
         SET thumbnail_path = NULL, thumbnail_source = NULL
         WHERE thumbnail_source = 'asset_pack'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)] // Repository insert keeps DB columns explicit at call sites.
pub async fn create_object_with_executor<'c, E>(
    executor: E,
    id: &str,
    game_id: &str,
    name: &str,
    folder_path: &str,
    object_type: &str,
    sub_category: Option<&String>,
    status: Option<ItemStatus>,
    metadata_str: &str,
    thumbnail_path: Option<&String>,
    hash_db_str: Option<&str>,
    custom_skins_str: Option<&str>,
) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'c, Database = sqlx::Sqlite>,
{
    sqlx::query(
        r#"
        INSERT INTO objects (id, game_id, name, name_key, folder_path, folder_path_key, status, object_type, sub_category, is_auto_sync, tags, metadata, hash_db, custom_skins, thumbnail_path, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, '[]', ?, ?, ?, ?, datetime('now'))
        "#,
    )
    .bind(id)
    .bind(game_id)
    .bind(name)
    .bind(canonical_name_key(name))
    .bind(folder_path)
    .bind(folder_path_key(folder_path, None))
    .bind(status.unwrap_or(ItemStatus::Enabled) as i64) // DEFAULT ENABLED (1)
    .bind(object_type)
    .bind(sub_category)
    .bind(metadata_str)
    .bind(hash_db_str)
    .bind(custom_skins_str)
    .bind(thumbnail_path)
    .execute(executor)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments, dead_code)] // Repository insert keeps DB columns explicit at call sites.
pub async fn create_object(
    pool: &SqlitePool,
    id: &str,
    game_id: &str,
    name: &str,
    folder_path: &str,
    object_type: &str,
    sub_category: Option<&String>,
    status: Option<ItemStatus>,
    metadata_str: &str,
    thumbnail_path: Option<&String>,
    hash_db_str: Option<&str>,
    custom_skins_str: Option<&str>,
) -> Result<(), sqlx::Error> {
    create_object_with_executor(
        pool,
        id,
        game_id,
        name,
        folder_path,
        object_type,
        sub_category,
        status,
        metadata_str,
        thumbnail_path,
        hash_db_str,
        custom_skins_str,
    )
    .await
}

/// Atomically delete an object folder and all its child mods from the DB.
///
/// Used when the watcher detects a depth=1 `Removed` event (an entire object
/// folder was deleted from disk). The operation runs inside a single transaction:
/// 1. Delete all `mods` rows whose `folder_path` starts with `{folder_path}/` or `{folder_path}\`
/// 2. Delete the `objects` row with `folder_path = folder_path AND game_id = game_id`
///
/// Idempotent — safe to call even if the object does not exist.
pub async fn delete_object_and_mods_by_folder(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    folder_path: &str,
) -> Result<u64, sqlx::Error> {
    let mods_path: Option<String> = sqlx::query_scalar("SELECT mods_path FROM games WHERE id = ?")
        .bind(game_id)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
    let child_prefix_key = format!(
        "{}/%",
        escape_like(&folder_path_key(folder_path, mods_path.as_deref()))
    );
    let mods_deleted =
        sqlx::query("DELETE FROM mods WHERE game_id = ? AND folder_path_key LIKE ? ESCAPE '\\'")
            .bind(game_id)
            .bind(child_prefix_key)
            .execute(&mut *conn)
            .await?
            .rows_affected();

    // `objects.folder_path_key` stores the relative folder key without `mods_path`
    // (matching create/sync/update writes), whereas `mods.folder_path_key` includes `mods_path`.
    sqlx::query("DELETE FROM objects WHERE game_id = ? AND folder_path_key = ?")
        .bind(game_id)
        .bind(folder_path_key(folder_path, None))
        .execute(&mut *conn)
        .await?;

    log::info!(
        "delete_object_and_mods_by_folder: removed object folder='{}' game='{}', {} child mods deleted",
        folder_path,
        game_id,
        mods_deleted
    );
    Ok(mods_deleted)
}

pub async fn set_is_pinned(
    pool: &SqlitePool,
    id: &str,
    is_pinned: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE objects SET is_pinned = ? WHERE id = ?")
        .bind(is_pinned)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}
