use crate::modules::dashboard::domain::dashboard::{
    CategorySlice, DashboardStats, GameSlice, ObjectModCount, RecentMod,
};
use sqlx::{Row, SqlitePool};
use std::path::{Path, MAIN_SEPARATOR_STR};

// ── Response Structs ────────────────────────────────────────────────────────

// ── Queries ─────────────────────────────────────────────────────────────────

/// Fetch overview stats scoped to the selected game.
pub async fn fetch_game_stats(
    pool: &SqlitePool,
    game_id: Option<&str>,
) -> Result<DashboardStats, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT
            COALESCE(COUNT(*), 0)                                          AS total_mods,
            COALESCE(SUM(CASE WHEN m.status = 1 THEN 1 ELSE 0 END), 0) AS enabled_mods,
            COALESCE(SUM(CASE WHEN m.status = 0 THEN 1 ELSE 0 END), 0) AS disabled_mods,
            COALESCE(SUM(CASE WHEN m.is_favorite = 1 THEN 1 ELSE 0 END), 0) AS favorite_mods,
            (SELECT COUNT(*) FROM games)                                   AS total_games,
            (SELECT COUNT(*) FROM collections WHERE game_id = ?)           AS total_collections,
            (SELECT COUNT(*) FROM objects WHERE game_id = ? AND is_pinned = 1) AS pinned_objects
        FROM mods m
        WHERE m.game_id = ?
        "#,
    )
    .bind(game_id)
    .bind(game_id)
    .bind(game_id)
    .fetch_one(pool)
    .await?;

    Ok(DashboardStats {
        total_mods: row.try_get("total_mods")?,
        enabled_mods: row.try_get("enabled_mods")?,
        disabled_mods: row.try_get("disabled_mods")?,
        favorite_mods: row.try_get("favorite_mods")?,
        total_games: row.try_get("total_games")?,
        total_collections: row.try_get("total_collections")?,
        pinned_objects: row.try_get("pinned_objects")?,
    })
}

/// Fetch duplicate waste bytes from dedup scanner results.
/// Uses the optimizer's measured report; routine indexing does not size assets.
/// Reads `dedup_jobs.cached_waste_bytes` in O(1) when warm, and lazily computes + caches
/// on miss (invalidated automatically via SQLite triggers when groups or mods change).
pub async fn fetch_duplicate_waste(
    pool: &SqlitePool,
    game_id: Option<&str>,
) -> Result<i64, sqlx::Error> {
    let Some(game_id) = game_id else {
        return Ok(0);
    };

    let latest_job: Option<(String, Option<String>, String, Option<i64>)> = sqlx::query_as(
        r#"
        SELECT jobs.id, jobs.root_path, games.mods_path, jobs.cached_waste_bytes
        FROM dedup_jobs jobs
        JOIN games ON games.id = jobs.game_id
        WHERE jobs.game_id = ?
          AND jobs.status = 'completed'
        ORDER BY jobs.completed_at DESC, jobs.started_at DESC
        LIMIT 1
        "#,
    )
    .bind(game_id)
    .fetch_optional(pool)
    .await?;

    let Some((job_id, stored_root, configured_root, cached_waste)) = latest_job else {
        return Ok(0);
    };
    let Some(stored_root) = stored_root.filter(|root| !root.is_empty()) else {
        return Ok(0);
    };
    if configured_root.is_empty()
        || crate::shared::path_key::exact_location_key_for_path(Path::new(&stored_root))
            != crate::shared::path_key::exact_location_key_for_path(Path::new(&configured_root))
    {
        return Ok(0);
    }
    if let Some(cached) = cached_waste {
        return Ok(cached);
    }

    #[derive(serde::Deserialize)]
    struct MeasuredGroup {
        members: Vec<MeasuredMember>,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct MeasuredMember {
        mod_id: Option<String>,
        #[serde(default)]
        folder_path: Option<String>,
        total_size_bytes: u64,
    }

    fn find_root(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }

    fn union_roots(parent: &mut [usize], left: usize, right: usize) {
        let left_root = find_root(parent, left);
        let right_root = find_root(parent, right);
        if left_root == right_root {
            return;
        }
        // Always keep the earlier-seen member as the component root so every
        // connected component retains at least one surviving mod.
        if left_root < right_root {
            parent[right_root] = left_root;
        } else {
            parent[left_root] = right_root;
        }
    }

    let rows: Vec<(String, String)> = sqlx::query_as(
        r#"
        SELECT dg.reasons_json,
            (SELECT json_group_array(members.folder_id)
             FROM dedup_group_members members
             JOIN mods ON mods.id = members.folder_id
             WHERE members.group_id = dg.id AND mods.game_id = ?)
        FROM dedup_groups dg
        WHERE dg.job_id = ?
          AND dg.resolution_status = 'pending'
        "#,
    )
    .bind(game_id)
    .bind(&job_id)
    .fetch_all(pool)
    .await?;

    let rows_pending_count = i64::try_from(rows.len()).unwrap_or(0);
    let mod_count_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mods WHERE game_id = ?")
        .bind(game_id)
        .fetch_one(pool)
        .await?;
    let mut member_index_by_key: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut member_sizes: Vec<u64> = Vec::new();
    let mut parent: Vec<usize> = Vec::new();

    for (group_idx, (json, live_ids_json)) in rows.into_iter().enumerate() {
        let group: MeasuredGroup =
            serde_json::from_str(&json).map_err(|error| sqlx::Error::Decode(Box::new(error)))?;
        let live_ids: std::collections::HashSet<String> = serde_json::from_str(&live_ids_json)
            .map_err(|error| sqlx::Error::Decode(Box::new(error)))?;
        let mut first_index: Option<usize> = None;
        for (member_idx, member) in group.members.into_iter().enumerate() {
            if member
                .mod_id
                .as_ref()
                .is_some_and(|id| !live_ids.contains(id))
            {
                continue;
            }
            let key = if let Some(id) = member.mod_id.as_deref().filter(|id| !id.is_empty()) {
                format!("id:{id}")
            } else if let Some(path) = member
                .folder_path
                .as_deref()
                .filter(|path| !path.is_empty())
            {
                format!(
                    "path:{}",
                    crate::shared::path_key::exact_location_key_for_path(Path::new(path))
                )
            } else {
                format!("anon:{group_idx}:{member_idx}")
            };
            let idx = *member_index_by_key.entry(key).or_insert_with(|| {
                let next = member_sizes.len();
                member_sizes.push(member.total_size_bytes);
                parent.push(next);
                next
            });
            match first_index {
                Some(first) => union_roots(&mut parent, first, idx),
                None => first_index = Some(idx),
            }
        }
    }

    let mut waste = 0_i64;
    for (idx, size_bytes) in member_sizes.into_iter().enumerate() {
        if find_root(&mut parent, idx) == idx {
            continue;
        }
        let measured =
            i64::try_from(size_bytes).map_err(|error| sqlx::Error::Decode(Box::new(error)))?;
        waste = waste.checked_add(measured).ok_or_else(|| {
            sqlx::Error::Decode(Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Duplicate waste exceeds the supported byte range",
            )))
        })?;
    }

    // Conditional cache write: skip persisting if pending groups or mod count
    // changed concurrently while waste was being computed.
    let _ = sqlx::query(
        "UPDATE dedup_jobs SET cached_waste_bytes = ? \
         WHERE id = ? \
           AND (SELECT COUNT(*) FROM dedup_groups WHERE job_id = ? AND resolution_status = 'pending') = ? \
           AND (SELECT COUNT(*) FROM mods WHERE game_id = ?) = ?",
    )
    .bind(waste)
    .bind(&job_id)
    .bind(&job_id)
    .bind(rows_pending_count)
    .bind(game_id)
    .bind(mod_count_before)
    .execute(pool)
    .await;

    Ok(waste)
}

/// Fetch enabled mods together with the catalog metadata used by the
/// Active Key Mapping widget. The mod classification is a denormalized
/// projection, so fall back to the owning object for older rows.
pub async fn fetch_enabled_mods_for_keybindings(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<(String, String, Option<String>, Option<String>)>, sqlx::Error> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        r#"
        SELECT
            m.actual_name,
            m.folder_path,
            COALESCE(m.object_type, o.object_type) AS object_type,
            o.matched_alias_name
        FROM mods m
        LEFT JOIN objects o ON o.id = m.object_id AND o.game_id = m.game_id
        WHERE m.game_id = ?
          AND m.status = 1
        ORDER BY m.folder_path_key
        "#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .filter(|(_, folder_path, _, _)| {
            crate::modules::workspace::api::is_effectively_enabled_path(folder_path)
        })
        .collect())
}

/// Load persisted active keybinding entries keyed by cache key (`game_id::folder_path_key`).
pub async fn fetch_keybindings_cache(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<std::collections::HashMap<String, (String, String)>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT mod_id, ini_fingerprint, payload_json FROM mod_keybindings_cache WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(mod_id, fingerprint, payload_json)| (mod_id, (fingerprint, payload_json)))
        .collect())
}

/// Persist refreshed active keybinding cache rows in chunked multi-row statements inside one transaction.
pub async fn upsert_keybindings_cache_batch(
    pool: &SqlitePool,
    game_id: &str,
    entries: &[(String, String, String)],
) -> Result<(), sqlx::Error> {
    if entries.is_empty() {
        return Ok(());
    }
    const CHUNK_SIZE: usize = 150;
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut tx = pool.begin().await?;
    for chunk in entries.chunks(CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::new(
            "INSERT INTO mod_keybindings_cache (mod_id, game_id, ini_fingerprint, payload_json, updated_at) ",
        );
        builder.push_values(chunk, |mut b, (mod_id, fingerprint, payload_json)| {
            b.push_bind(mod_id)
                .push_bind(game_id)
                .push_bind(fingerprint)
                .push_bind(payload_json)
                .push_bind(now_secs);
        });
        builder.push(
            " ON CONFLICT(mod_id) DO UPDATE SET \
                ini_fingerprint = excluded.ini_fingerprint, \
                payload_json = excluded.payload_json, \
                updated_at = excluded.updated_at",
        );
        builder.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Fetch mod counts grouped by `object_type` for the category distribution chart.
pub async fn fetch_category_distribution(
    pool: &SqlitePool,
    game_id: Option<&str>,
) -> Result<Vec<CategorySlice>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT
            CASE
                WHEN m.object_id IS NULL THEN 'Unassigned object'
                ELSE COALESCE(NULLIF(TRIM(m.object_type), ''), 'Uncategorized')
            END AS category,
            COUNT(*) AS count
        FROM mods m
        WHERE m.game_id = ?
        GROUP BY CASE
            WHEN m.object_id IS NULL THEN 'Unassigned object'
            ELSE COALESCE(NULLIF(TRIM(m.object_type), ''), 'Uncategorized')
        END
        ORDER BY count DESC
        "#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(CategorySlice {
                category: row.try_get("category")?,
                count: row.try_get("count")?,
            })
        })
        .collect()
}

/// Fetch each object's mod count for the selected game, ordered by count.
pub async fn fetch_object_mod_counts(
    pool: &SqlitePool,
    game_id: Option<&str>,
) -> Result<Vec<ObjectModCount>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT o.name AS object_name, o.thumbnail_path, o.folder_path, COUNT(*) AS count
        FROM mods m
        JOIN objects o ON o.id = m.object_id AND o.game_id = m.game_id
        WHERE m.game_id = ? AND m.object_id IS NOT NULL
        GROUP BY m.object_id, o.name, o.thumbnail_path, o.folder_path
        ORDER BY count DESC, object_name COLLATE NOCASE
        "#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(ObjectModCount {
                object_name: row.try_get("object_name")?,
                thumbnail_path: row.try_get("thumbnail_path")?,
                folder_path: row.try_get("folder_path")?,
                count: row.try_get("count")?,
            })
        })
        .collect()
}

/// Fetch mod counts grouped by game for the game distribution bar chart.
#[allow(dead_code)]
pub async fn fetch_game_distribution(pool: &SqlitePool) -> Result<Vec<GameSlice>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT
            g.id   AS game_id,
            g.name AS game_name,
            COUNT(m.id) AS count
        FROM games g
        LEFT JOIN mods m ON m.game_id = g.id
        GROUP BY g.id, g.name
        ORDER BY count DESC
        "#,
    )
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(GameSlice {
                game_id: row.try_get("game_id")?,
                game_name: row.try_get("game_name")?,
                count: row.try_get("count")?,
            })
        })
        .collect()
}

/// Fetch the N most recently indexed mods for the activity widget.
pub async fn fetch_recent_mods(
    pool: &SqlitePool,
    game_id: Option<&str>,
    limit: i64,
) -> Result<Vec<RecentMod>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT
            m.id,
            m.game_id,
            m.actual_name AS name,
            g.name        AS game_name,
            o.name AS object_name,
            m.folder_path,
            COALESCE(NULLIF(g.mods_path, ''), g.path) AS mods_path,
            m.indexed_at
        FROM mods m
        JOIN games g ON g.id = m.game_id
        LEFT JOIN objects o ON o.id = m.object_id
        WHERE m.game_id = ?
        ORDER BY m.indexed_at DESC
        LIMIT ?
        "#,
    )
    .bind(game_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            let folder_path: String = row.try_get("folder_path")?;
            let mods_path: String = row.try_get("mods_path")?;
            let stored_folder_path = Path::new(&folder_path);
            let resolved_folder_path = if stored_folder_path.is_absolute()
                || stored_folder_path.has_root()
            {
                folder_path
            } else {
                let normalized_relative_path = folder_path.replace(['/', '\\'], MAIN_SEPARATOR_STR);
                Path::new(&mods_path)
                    .join(normalized_relative_path)
                    .to_string_lossy()
                    .to_string()
            };
            Ok(RecentMod {
                id: row.try_get("id")?,
                game_id: row.try_get("game_id")?,
                name: row.try_get("name")?,
                game_name: row.try_get("game_name")?,
                object_name: row.try_get("object_name")?,
                folder_path: resolved_folder_path,
                indexed_at: row.try_get("indexed_at")?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
