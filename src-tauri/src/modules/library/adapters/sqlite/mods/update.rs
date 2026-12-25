//! Single-row updates: folder path and user flags. Status is reconcile-owned.

#[cfg(test)]
use super::paths::get_game_mod_path;
use crate::shared::path_key::{folder_path_key, strip_path_prefix_preserve_display};
use sqlx::{Row, SqlitePool};

pub async fn set_mod_is_safe_by_folder_key(
    pool: &SqlitePool,
    game_id: &str,
    folder_path_key: &str,
    is_safe: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE mods SET is_safe = ? WHERE game_id = ? AND folder_path_key = ?")
        .bind(if is_safe { 1_i32 } else { 0_i32 })
        .bind(game_id)
        .bind(folder_path_key)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_mod_target_skin_by_folder_key(
    pool: &SqlitePool,
    game_id: &str,
    folder_path_key: &str,
    target_skin: Option<&str>,
    source: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE mods SET target_skin = ?, target_skin_source = ? WHERE game_id = ? AND folder_path_key = ?",
    )
    .bind(target_skin)
    .bind(source)
    .bind(game_id)
    .bind(folder_path_key)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_mod_target_skin_fields(
    pool: &SqlitePool,
    game_id: &str,
    mod_id: &str,
    target_skin: Option<&str>,
    source: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE mods SET target_skin = ?, target_skin_source = ? WHERE game_id = ? AND id = ?",
    )
    .bind(target_skin)
    .bind(source)
    .bind(game_id)
    .bind(mod_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[allow(dead_code)]
pub async fn set_filesystem_identity_tx(
    conn: &mut sqlx::SqliteConnection,
    mod_id: &str,
    filesystem_identity: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE mods SET filesystem_identity = ? WHERE id = ?")
        .bind(filesystem_identity)
        .bind(mod_id)
        .execute(conn)
        .await?;
    Ok(())
}

#[cfg(test)]
pub async fn update_mod_path_by_old_path_in_game(
    pool: &SqlitePool,
    game_id: &str,
    old_path: &str,
    new_path: &str,
) -> Result<(), sqlx::Error> {
    let mods_path = get_game_mod_path(pool, game_id).await?;
    sqlx::query(
        "UPDATE mods SET folder_path = ?, folder_path_key = ? WHERE folder_path_key = ? AND game_id = ?",
    )
    .bind(new_path)
    .bind(folder_path_key(new_path, mods_path.as_deref()))
    .bind(folder_path_key(old_path, mods_path.as_deref()))
    .bind(game_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[allow(dead_code)]
pub async fn update_child_paths(
    pool: &SqlitePool,
    game_id: &str,
    old_prefix: &str,
    new_prefix: &str,
    mods_path: Option<&str>,
) -> Result<(), sqlx::Error> {
    // A transaction, not a bare connection: this rewrites one row per nested
    // mod, and a half-applied rewrite leaves the index pointing at paths that
    // no longer exist. It also collapses N autocommits into one.
    let mut tx = pool.begin().await?;
    update_child_paths_tx(&mut tx, game_id, old_prefix, new_prefix, mods_path).await?;
    tx.commit().await
}

/// Rewrites every mod path nested under `old_prefix` to sit under `new_prefix`.
/// Pass the bare folder paths: any trailing separator is stripped here and the
/// rebuilt paths always use `/`, so calling this once per separator only repeats
/// the same query.
#[allow(dead_code)]
pub async fn update_child_paths_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    old_prefix: &str,
    new_prefix: &str,
    mods_path: Option<&str>,
) -> Result<(), sqlx::Error> {
    let old_root = old_prefix.trim_end_matches(['\\', '/']);
    let new_root = new_prefix.trim_end_matches(['\\', '/']);
    let old_path_key = folder_path_key(old_root, mods_path);
    let (lower_bound, upper_bound) =
        crate::shared::path_key::descendant_path_key_bounds(&old_path_key);
    let rows = sqlx::query(
        "SELECT id, folder_path FROM mods WHERE game_id = ? AND folder_path_key >= ? AND folder_path_key < ?",
    )
    .bind(game_id)
    .bind(&lower_bound)
    .bind(&upper_bound)
    .fetch_all(&mut *conn)
    .await?;

    for row in rows {
        let id: String = row.try_get("id")?;
        let folder_path: String = row.try_get("folder_path")?;
        // `path_starts_with_key` is `strip_path_prefix_preserve_display(..).is_some()`,
        // so the `else` arm below already rejects non-matching rows.
        let Some(suffix) = strip_path_prefix_preserve_display(&folder_path, old_root, mods_path)
        else {
            continue;
        };
        if suffix.is_empty() {
            continue;
        }

        let new_path = format!("{new_root}/{suffix}");
        sqlx::query("UPDATE mods SET folder_path = ?, folder_path_key = ? WHERE id = ?")
            .bind(&new_path)
            .bind(folder_path_key(&new_path, mods_path))
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}
