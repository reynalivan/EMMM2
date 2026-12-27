//! Member-reference maintenance: path rewrites after a mod moves or an object
//! is renamed, plus the lookups the auto-heal path needs.

use sqlx::SqliteConnection;

use crate::modules::collections::domain::collection::CollectionPathRewrite;
use crate::shared::errors::CollectionError;
use crate::shared::sql::escape_like;

#[path = "references_staging.rs"]
mod references_staging;
pub use references_staging::*;

fn compute_rewritten_preview_path(
    preview_path: &str,
    mods_path: Option<&str>,
    rewrites: &[CollectionPathRewrite],
) -> Option<String> {
    if std::path::Path::new(preview_path).is_absolute() {
        let mods_root = mods_path.filter(|root| !root.trim().is_empty())?;
        // Enabled/DISABLED aliases apply inside the configured root only.
        // They must not turn a different physical root into this game's root.
        let root_key =
            crate::shared::path_key::exact_location_key_for_path(std::path::Path::new(mods_root));
        let preview_key = crate::shared::path_key::exact_location_key_for_path(
            std::path::Path::new(preview_path),
        );
        if preview_key != root_key && !preview_key.starts_with(&format!("{root_key}/")) {
            return None;
        }
    }
    rewrites
        .iter()
        .find_map(|rewrite| {
            let suffix = crate::shared::path_key::strip_path_prefix_preserve_display(
                preview_path,
                &rewrite.from,
                mods_path,
            )?;
            let replacement = if std::path::Path::new(preview_path).is_absolute() {
                crate::shared::path_key::resolve_collection_path(&rewrite.to, mods_path)?
                    .to_string_lossy()
                    .into_owned()
            } else {
                rewrite.to.clone()
            };
            let separator = if preview_path.contains('/') || !preview_path.contains('\\') {
                "/"
            } else {
                "\\"
            };
            let replacement = replacement.replace(['/', '\\'], separator);
            Some(if suffix.is_empty() {
                replacement
            } else {
                format!("{replacement}{separator}{}", suffix.replace('/', separator))
            })
        })
        .filter(|mapped| mapped != preview_path)
}

async fn rewrite_member_preview_path(
    conn: &mut SqliteConnection,
    collection_id: &str,
    member_path: &str,
    rewrites: &[CollectionPathRewrite],
) -> Result<(), CollectionError> {
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        r#"SELECT cm.preview_path, g.mods_path
           FROM collection_mods cm
           JOIN collections c ON c.id = cm.collection_id
           LEFT JOIN games g ON g.id = c.game_id
           WHERE cm.collection_id = ? AND cm.mod_path = ?"#,
    )
    .bind(collection_id)
    .bind(member_path)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((Some(preview_path), mods_path)) = row else {
        return Ok(());
    };
    if let Some(mapped) =
        compute_rewritten_preview_path(&preview_path, mods_path.as_deref(), rewrites)
    {
        sqlx::query(
            "UPDATE collection_mods SET preview_path = ? WHERE collection_id = ? AND mod_path = ?",
        )
        .bind(mapped)
        .bind(collection_id)
        .bind(member_path)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct CollectionMemberPathRow {
    pub collection_id: String,
    pub collection_name: String,
    pub mod_path: String,
}

pub async fn list_member_paths_for_game(
    conn: &mut SqliteConnection,
    game_id: &str,
) -> Result<Vec<CollectionMemberPathRow>, CollectionError> {
    Ok(sqlx::query_as::<_, (String, String, String)>(
        r#"SELECT cm.collection_id, c.name, cm.mod_path
           FROM collection_mods cm
           JOIN collections c ON c.id = cm.collection_id
           WHERE c.game_id = ?"#,
    )
    .bind(game_id)
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(
        |(collection_id, collection_name, mod_path)| CollectionMemberPathRow {
            collection_id,
            collection_name,
            mod_path,
        },
    )
    .collect())
}

/// Auto-heal: update mod_path across all collections when a mod is moved/renamed.
pub async fn update_member_paths(
    conn: &mut SqliteConnection,
    game_id: &str,
    old_mod_path: &str,
    new_mod_path: &str,
    new_object_id: Option<&str>,
) -> Result<u64, CollectionError> {
    let new_path_key = crate::shared::path_key::folder_path_key(new_mod_path, None);
    let mods_path: Option<String> = sqlx::query_scalar("SELECT mods_path FROM games WHERE id = ?")
        .bind(game_id)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
    // Collection membership is a logical set. Compare canonical keys in Rust
    // so legacy rows with a NULL/stale `mod_path_key` still merge safely when
    // an offline rename A -> B replaces a deleted B.
    let source_rows: Vec<(String, Option<String>)> = sqlx::query_as(
        r#"SELECT cm.collection_id, cm.preview_path
           FROM collection_mods cm
           JOIN collections c ON c.id = cm.collection_id
           WHERE c.game_id = ? AND cm.mod_path = ?"#,
    )
    .bind(game_id)
    .bind(old_mod_path)
    .fetch_all(&mut *conn)
    .await?;
    if source_rows.is_empty() {
        return Ok(0);
    }
    let source_collection_ids: std::collections::HashSet<&str> =
        source_rows.iter().map(|(id, _)| id.as_str()).collect();
    let sibling_rows: Vec<(String, String)> = sqlx::query_as(
        r#"SELECT cm.collection_id, cm.mod_path
           FROM collection_mods cm
           JOIN collections c ON c.id = cm.collection_id
           WHERE c.game_id = ? AND cm.mod_path <> ?
             AND (cm.mod_path_key = ? OR cm.mod_path_key IS NULL)"#,
    )
    .bind(game_id)
    .bind(old_mod_path)
    .bind(&new_path_key)
    .fetch_all(&mut *conn)
    .await?;
    let delete_pairs: Vec<(String, String)> = sibling_rows
        .into_iter()
        .filter(|(collection_id, mod_path)| {
            source_collection_ids.contains(collection_id.as_str())
                && crate::shared::path_key::folder_path_key(mod_path, None) == new_path_key
        })
        .collect();
    let preview_rewrites = [CollectionPathRewrite {
        from: old_mod_path.to_string(),
        to: new_mod_path.to_string(),
    }];
    let preview_updates: Vec<(String, String)> = source_rows
        .iter()
        .filter_map(|(collection_id, preview_path)| {
            let preview = preview_path.as_deref()?;
            let mapped =
                compute_rewritten_preview_path(preview, mods_path.as_deref(), &preview_rewrites)?;
            Some((collection_id.clone(), mapped))
        })
        .collect();

    let mut merged = 0;
    for chunk in delete_pairs.chunks(200) {
        let mut del = sqlx::QueryBuilder::<sqlx::Sqlite>::new("DELETE FROM collection_mods WHERE ");
        let mut sep = del.separated(" OR ");
        for (collection_id, destination_path) in chunk {
            sep.push("(collection_id = ")
                .push_bind_unseparated(collection_id)
                .push_unseparated(" AND mod_path = ")
                .push_bind_unseparated(destination_path)
                .push_unseparated(")");
        }
        merged += del.build().execute(&mut *conn).await?.rows_affected();
    }
    for chunk in preview_updates.chunks(200) {
        let mut upd = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "UPDATE collection_mods SET preview_path = CASE collection_id ",
        );
        for (collection_id, mapped) in chunk {
            upd.push("WHEN ")
                .push_bind(collection_id)
                .push(" THEN ")
                .push_bind(mapped)
                .push(" ");
        }
        upd.push("END WHERE mod_path = ")
            .push_bind(old_mod_path)
            .push(" AND collection_id IN (");
        let mut sep = upd.separated(", ");
        for (collection_id, _) in chunk {
            sep.push_bind(collection_id);
        }
        upd.push(")");
        upd.build().execute(&mut *conn).await?;
    }
    let result = sqlx::query(
        r#"UPDATE collection_mods
        SET mod_path = ?,
            mod_path_key = ?,
            object_ref_key = ?,
            object_id = COALESCE(?, object_id)
        WHERE mod_path = ?
          AND EXISTS (
              SELECT 1 FROM collections c
              WHERE c.id = collection_mods.collection_id AND c.game_id = ?
          )"#,
    )
    .bind(new_mod_path)
    .bind(new_path_key)
    .bind(
        crate::shared::path_key::folder_path_key(new_mod_path, None)
            .split('/')
            .next()
            .unwrap_or_default(),
    )
    .bind(new_object_id)
    .bind(old_mod_path)
    .bind(game_id)
    .execute(&mut *conn)
    .await?;

    Ok(merged + result.rows_affected())
}

pub async fn update_member_mod_id_for_path(
    conn: &mut SqliteConnection,
    game_id: &str,
    mod_path: &str,
    mod_id: &str,
) -> Result<(), CollectionError> {
    sqlx::query(
        r#"UPDATE collection_mods
           SET mod_id = ?
           WHERE mod_path = ?
             AND EXISTS (
                 SELECT 1 FROM collections c
                 WHERE c.id = collection_mods.collection_id AND c.game_id = ?
             )"#,
    )
    .bind(mod_id)
    .bind(mod_path)
    .bind(game_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// `(collection_id, collection_name, mod_path)` for members whose path starts with `prefix`.
pub async fn find_mods_with_path_prefix(
    conn: &mut SqliteConnection,
    game_id: &str,
    prefix: &str,
) -> Result<Vec<(String, String, String)>, CollectionError> {
    Ok(sqlx::query_as(
        r#"
        SELECT cm.collection_id, c.name, cm.mod_path
        FROM collection_mods cm
        INNER JOIN collections c ON c.id = cm.collection_id
        WHERE c.game_id = ? AND cm.mod_path LIKE ? ESCAPE '\'
        "#,
    )
    .bind(game_id)
    .bind(format!("{}%", escape_like(prefix)))
    .fetch_all(&mut *conn)
    .await?)
}

/// Rewrite one member path (and matching preview paths) after an object rename.
pub async fn rewrite_member_path(
    conn: &mut SqliteConnection,
    collection_id: &str,
    old_path: &str,
    new_path: &str,
    old_sep: &str,
    new_sep: &str,
) -> Result<(), CollectionError> {
    rewrite_member_preview_path(
        conn,
        collection_id,
        old_path,
        &[CollectionPathRewrite {
            from: old_sep.to_string(),
            to: new_sep.trim_end_matches(['/', '\\']).to_string(),
        }],
    )
    .await?;
    let new_path_key = crate::shared::path_key::folder_path_key(new_path, None);
    let new_object_key = new_path_key
        .split('/')
        .next()
        .unwrap_or_default()
        .to_string();
    sqlx::query(
        r#"
        DELETE FROM collection_mods
        WHERE collection_id = ? AND mod_path_key = ? AND mod_path <> ?
        "#,
    )
    .bind(collection_id)
    .bind(&new_path_key)
    .bind(old_path)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        r#"
        UPDATE collection_mods
        SET
            mod_path = ?,
            mod_path_key = ?,
            object_ref_key = ?
        WHERE collection_id = ? AND mod_path = ?
        "#,
    )
    .bind(new_path)
    .bind(&new_path_key)
    .bind(&new_object_key)
    .bind(collection_id)
    .bind(old_path)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn rewrite_object_references(
    conn: &mut SqliteConnection,
    game_id: &str,
    old_ref_key: &str,
    legacy_old_ref: &str,
    new_ref_key: &str,
    new_display_name: &str,
) -> Result<Vec<(String, String)>, CollectionError> {
    let references = sqlx::query_as(
        r#"SELECT c.id, c.name
           FROM collection_objects co
           JOIN collections c ON c.id = co.collection_id
           WHERE c.game_id = ? AND (co.object_ref_key = ? OR co.object_ref_key = ?)"#,
    )
    .bind(game_id)
    .bind(old_ref_key)
    .bind(legacy_old_ref)
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query(
        r#"UPDATE collection_objects
           SET object_ref_key = ?, object_display_name = ?
           WHERE (object_ref_key = ? OR object_ref_key = ?)
             AND EXISTS (
                 SELECT 1 FROM collections c
                 WHERE c.id = collection_objects.collection_id AND c.game_id = ?
             )"#,
    )
    .bind(new_ref_key)
    .bind(new_display_name)
    .bind(old_ref_key)
    .bind(legacy_old_ref)
    .bind(game_id)
    .execute(&mut *conn)
    .await?;
    Ok(references)
}

/// `(collection_id, collection_name)` of collections referencing the given mod path.
pub async fn get_references_by_mod_path(
    conn: &mut SqliteConnection,
    game_id: &str,
    mod_path: &str,
) -> Result<Vec<(String, String)>, CollectionError> {
    Ok(sqlx::query_as(
        r#"
        SELECT DISTINCT c.id, c.name
        FROM collections c
        INNER JOIN collection_mods cm ON cm.collection_id = c.id
        WHERE c.game_id = ? AND cm.mod_path = ?
        ORDER BY c.name ASC, c.id ASC
        "#,
    )
    .bind(game_id)
    .bind(mod_path)
    .fetch_all(&mut *conn)
    .await?)
}

/// Mods root for signature recomputation, retaining a missing collection error.
pub async fn get_projection_context(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Option<String>, CollectionError> {
    Ok(sqlx::query_scalar(
        r#"
        SELECT g.mods_path
        FROM collections c
        LEFT JOIN games g ON g.id = c.game_id
        WHERE c.id = ?
        "#,
    )
    .bind(collection_id)
    .fetch_one(&mut *conn)
    .await?)
}

/// Canonical path, key, and owning object ref key for a collection member.
pub fn collection_path_keys(mod_path: &str) -> (String, String, String) {
    let logical =
        crate::modules::collections::domain::collection::logical_collection_path(mod_path);
    let path_key = crate::shared::path_key::folder_path_key(&logical, None);
    let object_ref_key = path_key.split('/').next().unwrap_or_default().to_string();
    (logical, path_key, object_ref_key)
}

/// Returns `(collection_id, collection_name, mod_path)` for all unlocked collections referencing `mod_id`.
pub async fn get_unlocked_mod_references_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
    mod_id: &str,
) -> Result<Vec<(String, String, String)>, CollectionError> {
    Ok(sqlx::query_as(
        r#"SELECT cm.collection_id, c.name, cm.mod_path
           FROM collection_mods cm
           INNER JOIN collections c ON c.id = cm.collection_id
           WHERE c.game_id = ?
             AND c.is_locked = 0
             AND cm.mod_id = ?"#,
    )
    .bind(game_id)
    .bind(mod_id)
    .fetch_all(&mut *conn)
    .await?)
}

/// Returns `(is_safe, safety_source)` for a replacement mod row.
pub async fn get_mod_safety_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
    mod_id: &str,
) -> Result<Option<(i64, Option<String>)>, CollectionError> {
    Ok(
        sqlx::query_as("SELECT is_safe, safety_source FROM mods WHERE game_id = ? AND id = ?")
            .bind(game_id)
            .bind(mod_id)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// Shared transactional helper that replaces a collection member row, clears
/// stale `preview_path`, resets `node_type` to `FlatModRoot`, deduplicates any
/// colliding `new_path_key`, and ensures `collection_objects` contains `new_object_id`.
#[allow(clippy::too_many_arguments)]
pub async fn replace_member_row_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
    collection_id: &str,
    old_mod_path: &str,
    new_mod_id: &str,
    new_mod_path: &str,
    new_object_id: Option<&str>,
    is_safe: i64,
    safety_source: Option<&str>,
) -> Result<(String, bool), CollectionError> {
    let (logical_new_path, new_path_key, new_object_ref_key) = collection_path_keys(new_mod_path);
    let old_path_key = crate::shared::path_key::folder_path_key(old_mod_path, None);
    let deleted = sqlx::query(
        r#"DELETE FROM collection_mods
           WHERE collection_id = ? AND (mod_path = ? OR mod_path_key = ?)"#,
    )
    .bind(collection_id)
    .bind(old_mod_path)
    .bind(&old_path_key)
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 0 {
        return Ok((logical_new_path, false));
    }
    sqlx::query("DELETE FROM collection_mods WHERE collection_id = ? AND mod_path_key = ?")
        .bind(collection_id)
        .bind(&new_path_key)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        r#"INSERT INTO collection_mods
               (collection_id, mod_id, mod_path, mod_path_key, object_ref_key, object_id,
                preview_path, node_type, warnings_json, is_safe, safety_source)
           VALUES (?, ?, ?, ?, ?, ?, NULL, 'FlatModRoot', '[]', ?, ?)"#,
    )
    .bind(collection_id)
    .bind(new_mod_id)
    .bind(&logical_new_path)
    .bind(&new_path_key)
    .bind(&new_object_ref_key)
    .bind(new_object_id)
    .bind(is_safe)
    .bind(safety_source)
    .execute(&mut *conn)
    .await?;
    if let Some(obj_id) = new_object_id {
        let obj_display_name: Option<String> =
            sqlx::query_scalar("SELECT name FROM objects WHERE id = ? AND game_id = ?")
                .bind(obj_id)
                .bind(game_id)
                .fetch_optional(&mut *conn)
                .await?;
        sqlx::query(
            r#"INSERT OR IGNORE INTO collection_objects
                   (collection_id, object_id, object_ref_key, object_display_name, is_enabled)
               VALUES (?, ?, ?, ?, 1)"#,
        )
        .bind(collection_id)
        .bind(obj_id)
        .bind(&new_object_ref_key)
        .bind(obj_display_name.unwrap_or_else(|| new_object_ref_key.clone()))
        .execute(&mut *conn)
        .await?;
    }
    Ok((logical_new_path, true))
}

#[cfg(test)]
#[path = "references_tests.rs"]
mod rebind_tests;
