use sqlx::SqliteConnection;

use super::rewrite_member_preview_path;
use crate::modules::collections::domain::collection::CollectionPathRewrite;
use crate::shared::errors::CollectionError;

pub async fn stage_member_path(
    conn: &mut SqliteConnection,
    collection_id: &str,
    old_path: &str,
    staged_path: &str,
    preview_rewrites: &[CollectionPathRewrite],
) -> Result<(), CollectionError> {
    // Preview metadata follows the original identity directly to its final
    // namespace; staging it through member paths would lose ancestor pack roots.
    rewrite_member_preview_path(conn, collection_id, old_path, preview_rewrites).await?;
    sqlx::query(
        r#"UPDATE collection_mods
           SET mod_path = ?,
               mod_path_key = ?
           WHERE collection_id = ? AND mod_path = ?"#,
    )
    .bind(staged_path)
    .bind(crate::shared::path_key::folder_path_key(staged_path, None))
    .bind(collection_id)
    .bind(old_path)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn finalize_staged_member_path(
    conn: &mut SqliteConnection,
    collection_id: &str,
    staged_path: &str,
    final_path: &str,
) -> Result<(), CollectionError> {
    let final_key = crate::shared::path_key::folder_path_key(final_path, None);
    let destination_paths: Vec<String> = sqlx::query_scalar(
        r#"SELECT mod_path FROM collection_mods
           WHERE collection_id = ? AND mod_path <> ? AND (mod_path_key = ? OR mod_path_key IS NULL)"#,
    )
    .bind(collection_id)
    .bind(staged_path)
    .bind(&final_key)
    .fetch_all(&mut *conn)
    .await?;
    let matching_destination = destination_paths
        .iter()
        .find(|path| crate::shared::path_key::folder_path_key(path, None) == final_key);
    if let Some(destination_path) = matching_destination {
        // The physical source identity won the replacement, so its durable
        // preview/node/warning fields must win too. Remove the obsolete
        // destination membership, then finalize the staged source below.
        sqlx::query("DELETE FROM collection_mods WHERE collection_id = ? AND mod_path = ?")
            .bind(collection_id)
            .bind(destination_path)
            .execute(&mut *conn)
            .await?;
    }

    sqlx::query(
        r#"UPDATE collection_mods
           SET mod_path = ?,
               mod_path_key = ?,
               object_ref_key = ?
           WHERE collection_id = ? AND mod_path = ?"#,
    )
    .bind(final_path)
    .bind(&final_key)
    .bind(final_key.split('/').next().unwrap_or_default())
    .bind(collection_id)
    .bind(staged_path)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn stage_object_reference(
    conn: &mut SqliteConnection,
    game_id: &str,
    old_ref_key: &str,
    legacy_old_ref: &str,
    staged_ref_key: &str,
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
           SET object_ref_key = ?
           WHERE (object_ref_key = ? OR object_ref_key = ?)
             AND EXISTS (
                 SELECT 1 FROM collections c
                 WHERE c.id = collection_objects.collection_id AND c.game_id = ?
             )"#,
    )
    .bind(staged_ref_key)
    .bind(old_ref_key)
    .bind(legacy_old_ref)
    .bind(game_id)
    .execute(&mut *conn)
    .await?;
    Ok(references)
}

pub async fn finalize_staged_object_reference(
    conn: &mut SqliteConnection,
    game_id: &str,
    staged_ref_key: &str,
    final_ref_key: &str,
    final_display_name: &str,
) -> Result<(), CollectionError> {
    sqlx::query(
        r#"DELETE FROM collection_objects
           WHERE object_ref_key = ?
             AND EXISTS (
                 SELECT 1 FROM collection_objects source
                 WHERE source.collection_id = collection_objects.collection_id
                   AND source.object_ref_key = ?
             )
             AND EXISTS (
                 SELECT 1 FROM collections c
                 WHERE c.id = collection_objects.collection_id AND c.game_id = ?
             )"#,
    )
    .bind(final_ref_key)
    .bind(staged_ref_key)
    .bind(game_id)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        r#"UPDATE collection_objects
           SET object_ref_key = ?, object_display_name = ?
           WHERE object_ref_key = ?
             AND EXISTS (
                 SELECT 1 FROM collections c
                 WHERE c.id = collection_objects.collection_id AND c.game_id = ?
             )"#,
    )
    .bind(final_ref_key)
    .bind(final_display_name)
    .bind(staged_ref_key)
    .bind(game_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn detach_mod_runtime_id(
    conn: &mut SqliteConnection,
    game_id: &str,
    mod_id: &str,
) -> Result<(), CollectionError> {
    sqlx::query(
        r#"UPDATE collection_mods
           SET mod_id = NULL
           WHERE mod_id = ?
             AND EXISTS (
                 SELECT 1 FROM collections c
                 WHERE c.id = collection_mods.collection_id AND c.game_id = ?
             )"#,
    )
    .bind(mod_id)
    .bind(game_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn rebind_object_references(
    conn: &mut SqliteConnection,
    game_id: &str,
    object_ref_key: &str,
    object_id: &str,
) -> Result<(), CollectionError> {
    for table in ["collection_objects", "collection_mods"] {
        let sql = format!(
            "UPDATE {table} SET object_id = ? WHERE object_ref_key = ? AND object_id IS NOT ? AND EXISTS (SELECT 1 FROM collections c WHERE c.id = {table}.collection_id AND c.game_id = ?)"
        );
        sqlx::query(&sql)
            .bind(object_id)
            .bind(object_ref_key)
            .bind(object_id)
            .bind(game_id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

#[allow(dead_code)]
pub async fn rebind_mod_references(
    conn: &mut SqliteConnection,
    game_id: &str,
    exact_path_key: &str,
    logical_path_key: &str,
    mod_id: &str,
    object_id: &str,
) -> Result<(), CollectionError> {
    rebind_mod_references_batch(
        conn,
        game_id,
        &[(
            exact_path_key.to_string(),
            logical_path_key.to_string(),
            mod_id.to_string(),
            object_id.to_string(),
        )],
    )
    .await
}

/// Batched rebind of `collection_mods` rows for a game in chunks of 150 entries,
/// preserving exact `EXISTS (SELECT 1 FROM collections ...)` scoping.
pub async fn rebind_mod_references_batch(
    conn: &mut SqliteConnection,
    game_id: &str,
    entries: &[(String, String, String, String)],
) -> Result<(), CollectionError> {
    const CHUNK_SIZE: usize = 150;
    for chunk in entries.chunks(CHUNK_SIZE) {
        if chunk.is_empty() {
            continue;
        }
        let mut builder =
            sqlx::QueryBuilder::new("WITH rebinds(exact_key, logical_key, mod_id, object_id) AS (");
        builder.push_values(
            chunk,
            |mut b, (exact_key, logical_key, mod_id, object_id)| {
                b.push_bind(exact_key)
                    .push_bind(logical_key)
                    .push_bind(mod_id)
                    .push_bind(object_id);
            },
        );
        builder.push(
            ") UPDATE collection_mods \
             SET mod_id = (SELECT r.mod_id FROM rebinds r WHERE collection_mods.mod_path_key = r.exact_key OR collection_mods.mod_path_key = r.logical_key LIMIT 1), \
                 object_id = (SELECT r.object_id FROM rebinds r WHERE collection_mods.mod_path_key = r.exact_key OR collection_mods.mod_path_key = r.logical_key LIMIT 1) \
             WHERE EXISTS (SELECT 1 FROM collections c WHERE c.id = collection_mods.collection_id AND c.game_id = ",
        );
        builder.push_bind(game_id);
        builder.push(
            ") AND EXISTS (SELECT 1 FROM rebinds r \
               WHERE (collection_mods.mod_path_key = r.exact_key OR collection_mods.mod_path_key = r.logical_key) \
                 AND (collection_mods.mod_id IS NOT r.mod_id OR collection_mods.object_id IS NOT r.object_id))",
        );
        builder.build().execute(&mut *conn).await?;
    }
    Ok(())
}
