//! Whole-snapshot writes: replacing canonical members in one transaction and
//! updating the projected snapshot, signature, and list count.

use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashSet;

use super::mapping::serialize_warnings_json;
use crate::modules::collections::domain::collection::{CollectionMod, CollectionObject};
use crate::shared::errors::CollectionError;

fn object_ref_key_for_mod(member: &CollectionMod) -> String {
    let key = crate::shared::path_key::folder_path_key(&member.mod_path, None);
    key.split('/').next().unwrap_or(&key).to_string()
}

fn object_ref_key_for_object(object: &CollectionObject) -> String {
    crate::shared::path_key::folder_path_key(
        object
            .path_key
            .as_deref()
            .unwrap_or(object.object_id.as_str()),
        None,
    )
}

pub struct CollectionStateSnapshot<'a> {
    pub collection_id: &'a str,
    pub mods: &'a [CollectionMod],
    pub objects: &'a [CollectionObject],
    pub signature: Option<&'a str>,
    pub update_signature: bool,
    pub snapshot_json: Option<&'a str>,
    pub display_mod_count: i32,
}

pub async fn replace_all_state_tx(
    conn: &mut SqliteConnection,
    snapshot: CollectionStateSnapshot<'_>,
) -> Result<(), CollectionError> {
    let existing_mod_ids: HashSet<String> = sqlx::query_scalar(
        "SELECT id FROM mods WHERE game_id = (SELECT game_id FROM collections WHERE id = ?)",
    )
    .bind(snapshot.collection_id)
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    let existing_object_ids: HashSet<String> = sqlx::query_scalar(
        "SELECT id FROM objects WHERE game_id = (SELECT game_id FROM collections WHERE id = ?)",
    )
    .bind(snapshot.collection_id)
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();

    clear_collection_state(conn, snapshot.collection_id).await?;
    insert_mods(conn, snapshot.mods, &existing_mod_ids, &existing_object_ids).await?;
    insert_objects(conn, snapshot.objects, &existing_object_ids).await?;
    update_collection_snapshot(conn, &snapshot).await
}

async fn clear_collection_state(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<(), CollectionError> {
    sqlx::query("DELETE FROM collection_mods WHERE collection_id = ?")
        .bind(collection_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM collection_objects WHERE collection_id = ?")
        .bind(collection_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn insert_mods(
    conn: &mut SqliteConnection,
    mods: &[CollectionMod],
    existing_mod_ids: &HashSet<String>,
    existing_object_ids: &HashSet<String>,
) -> Result<(), CollectionError> {
    if mods.is_empty() {
        return Ok(());
    }

    const MOD_INSERT_CHUNK_SIZE: usize = 2_000;
    for chunk in mods.chunks(MOD_INSERT_CHUNK_SIZE) {
        let warnings_json = chunk
            .iter()
            .map(|member| serialize_warnings_json(&member.warnings))
            .collect::<Result<Vec<_>, _>>()?;
        let mut query_builder = sqlx::QueryBuilder::new(
            "INSERT INTO collection_mods (collection_id, mod_id, mod_path, mod_path_key, object_ref_key, object_id, preview_path, node_type, warnings_json, is_safe, safety_source) ",
        );
        query_builder.push_values(
            chunk.iter().zip(warnings_json.iter()),
            |mut bindings, (member, warnings)| {
                bindings
                    .push_bind(&member.collection_id)
                    .push_bind(
                        member
                            .mod_id
                            .as_ref()
                            .filter(|id| existing_mod_ids.contains(*id)),
                    )
                    .push_bind(&member.mod_path)
                    .push_bind(&member.mod_path_key)
                    .push_bind(object_ref_key_for_mod(member))
                    .push_bind(
                        existing_object_ids
                            .contains(&member.object_id)
                            .then_some(member.object_id.as_str()),
                    )
                    .push_bind(&member.preview_path)
                    .push_bind(&member.node_type)
                    .push_bind(warnings)
                    .push_bind(member.is_safe)
                    .push_bind(&member.safety_source);
            },
        );
        query_builder.build().execute(&mut *conn).await?;
    }
    Ok(())
}

async fn insert_objects(
    conn: &mut SqliteConnection,
    objects: &[CollectionObject],
    existing_object_ids: &HashSet<String>,
) -> Result<(), CollectionError> {
    if objects.is_empty() {
        return Ok(());
    }

    const OBJECT_INSERT_CHUNK_SIZE: usize = 5_000;
    for chunk in objects.chunks(OBJECT_INSERT_CHUNK_SIZE) {
        let mut query_builder = sqlx::QueryBuilder::new(
            "INSERT INTO collection_objects (collection_id, object_ref_key, object_id, object_display_name, is_enabled) ",
        );
        query_builder.push_values(chunk, |mut bindings, object| {
            bindings
                .push_bind(&object.collection_id)
                .push_bind(object_ref_key_for_object(object))
                .push_bind(
                    existing_object_ids
                        .contains(&object.object_id)
                        .then_some(object.object_id.as_str()),
                )
                .push_bind(&object.display_name)
                .push_bind(if object.is_enabled { 1i32 } else { 0i32 });
        });
        query_builder.build().execute(&mut *conn).await?;
    }
    Ok(())
}

async fn update_collection_snapshot(
    conn: &mut SqliteConnection,
    snapshot: &CollectionStateSnapshot<'_>,
) -> Result<(), CollectionError> {
    sqlx::query("UPDATE collections SET signature = CASE WHEN ? THEN ? ELSE signature END, snapshot_json = ?, display_mod_count = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(snapshot.update_signature)
        .bind(snapshot.signature)
        .bind(snapshot.snapshot_json)
        .bind(snapshot.display_mod_count)
        .bind(snapshot.collection_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

pub async fn update_display_counts(
    pool: &SqlitePool,
    collection_id: &str,
    active_root_count: i32,
) -> Result<(), CollectionError> {
    sqlx::query(
        "UPDATE collections SET display_mod_count = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(active_root_count)
    .bind(collection_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_snapshot(
    pool: &SqlitePool,
    collection_id: &str,
    snapshot_json: Option<&str>,
    signature: &str,
    active_root_count: i32,
) -> Result<(), CollectionError> {
    sqlx::query(
        "UPDATE collections SET snapshot_json = ?, signature = ?, display_mod_count = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(snapshot_json)
    .bind(signature)
    .bind(active_root_count)
    .bind(collection_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn replace_all_state_tx_chunks_over_3000_mods_below_sqlite_bind_limit() {
        let context = crate::test_utils::init_test_db().await;
        let pool = &context.pool;
        sqlx::query("INSERT INTO games (id, name, game_type, path, mods_path) VALUES ('g1', 'Game', 1, 'E:/Game', 'E:/Mods')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO collections (id, game_id, name, is_safe, signature, display_mod_count) VALUES ('c1', 'g1', 'Col', 1, 'sig', 0)")
            .execute(pool)
            .await
            .unwrap();

        let mods: Vec<CollectionMod> = (0..3_050)
            .map(|i| CollectionMod {
                kind: crate::modules::collections::domain::collection::MemberKind::Mod,
                collection_id: "c1".to_string(),
                mod_id: None,
                mod_path: format!("Char/Mod{i}"),
                mod_path_key: Some(format!("char/mod{i}")),
                object_id: "obj-missing".to_string(),
                display_name: None,
                preview_path: None,
                node_type: Some("mod".to_string()),
                warnings: Vec::new(),
                is_enabled: true,
                is_safe: true,
                safety_source: Some("auto".to_string()),
            })
            .collect();

        let mut tx = pool.begin().await.unwrap();
        replace_all_state_tx(
            &mut tx,
            CollectionStateSnapshot {
                collection_id: "c1",
                mods: &mods,
                objects: &[],
                snapshot_json: None,
                signature: Some("sig-3050"),
                update_signature: true,
                display_mod_count: 3_050,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let persisted: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM collection_mods WHERE collection_id = 'c1'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(persisted, 3_050);
    }
}
