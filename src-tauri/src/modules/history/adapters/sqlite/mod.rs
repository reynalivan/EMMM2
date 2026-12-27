use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use crate::modules::history::domain::{
    ActionCheckpointSummary, ActionHistoryDetail, ActionHistoryEntry, ActionHistoryFilter,
    ActionHistoryPage, ActionHistoryStep, CheckpointCollectionEntry, CheckpointCollectionMod,
    CheckpointCollectionObject, CheckpointPayload, CollectionRevisionSnapshot,
    CollectionRevisionSummary, HistoryCategory, HistoryStatus, NewHistoryRecord, StepStatus,
};
use crate::modules::system::api::backup::snapshot::{compress_json, decompress_json};
use crate::shared::errors::AppError;
use crate::shared::sql::escape_like;

const DEFAULT_TOGGLE_RETENTION: i64 = 200;
const DEFAULT_STRUCTURAL_RETENTION: i64 = 500;
const DEFAULT_RETENTION_DAYS: i64 = 90;
const DEFAULT_MAX_AUTO_CHECKPOINTS: i64 = 30;
const DEFAULT_MAX_COLLECTION_REVISIONS: i64 = 50;

pub async fn insert_history_record(
    pool: &SqlitePool,
    record: NewHistoryRecord,
) -> Result<String, AppError> {
    if record.category == HistoryCategory::Toggle
        && record.steps.len() == 1
        && record.undo_parent_id.is_none()
    {
        if let Some(coalesced_id) = try_coalesce_recent_toggle(pool, &record).await? {
            return Ok(coalesced_id);
        }
    }

    let id = Uuid::new_v4().to_string();
    let item_count = record.steps.len().max(1) as i64;
    let metadata_json = normalize_metadata_with_safety(&record.metadata_json, &record.steps);
    let mut tx = pool.begin().await?;

    sqlx::query(
        r#"INSERT INTO action_history (
            id, game_id, category, action_kind, summary_text, summary_params_json,
            status, can_undo, item_count, checkpoint_id, undo_parent_id,
            delegated_rollback_ref, source_epoch, metadata_json
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(&id)
    .bind(&record.game_id)
    .bind(record.category.as_str())
    .bind(&record.action_kind)
    .bind(&record.summary_text)
    .bind(&record.summary_params_json)
    .bind(record.status.as_str())
    .bind(i64::from(record.can_undo))
    .bind(item_count)
    .bind(&record.checkpoint_id)
    .bind(&record.undo_parent_id)
    .bind(&record.delegated_rollback_ref)
    .bind(&record.source_epoch)
    .bind(&metadata_json)
    .execute(&mut *tx)
    .await?;

    for step in &record.steps {
        let step_id = Uuid::new_v4().to_string();
        sqlx::query(
            r#"INSERT INTO action_history_steps (
                id, history_id, sequence, step_kind, target_scope,
                old_path, new_path, quarantine_path, expected_identity,
                before_json, after_json, status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'applied')"#,
        )
        .bind(&step_id)
        .bind(&id)
        .bind(i64::from(step.sequence))
        .bind(&step.step_kind)
        .bind(&step.target_scope)
        .bind(&step.old_path)
        .bind(&step.new_path)
        .bind(&step.quarantine_path)
        .bind(&step.expected_identity)
        .bind(&step.before_json)
        .bind(&step.after_json)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(id)
}

/// Coalesces rapid flip-flop single-mod toggles on the exact same mod identity within 10s
/// so spam toggling doesn't flood the Activity timeline.
async fn try_coalesce_recent_toggle(
    pool: &SqlitePool,
    record: &NewHistoryRecord,
) -> Result<Option<String>, AppError> {
    let Some(step) = record.steps.first() else {
        return Ok(None);
    };
    let row = sqlx::query(
        r#"SELECT h.id, s.id AS step_id, s.old_path, s.new_path, s.expected_identity
           FROM action_history h
           JOIN action_history_steps s ON s.history_id = h.id AND s.sequence = 0
           WHERE h.game_id = ?
             AND h.category = 'toggle'
             AND h.action_kind = ?
             AND h.status = 'undoable'
             AND h.item_count = 1
             AND datetime(h.created_at) >= datetime('now', '-10 seconds')
           ORDER BY h.created_at DESC, h.rowid DESC
           LIMIT 1"#,
    )
    .bind(&record.game_id)
    .bind(&record.action_kind)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let prev_id: String = row.get("id");
    let prev_step_id: String = row.get("step_id");
    let prev_old: Option<String> = row.get("old_path");
    let prev_new: Option<String> = row.get("new_path");
    let prev_identity: Option<String> = row.get("expected_identity");

    let same_target = match (&prev_identity, &step.expected_identity) {
        (Some(a), Some(b)) => a == b,
        _ => prev_new == step.old_path || prev_old == step.new_path,
    };
    if !same_target || prev_new != step.old_path {
        return Ok(None);
    }

    // If A -> B -> A returned to the exact origin path, mark superseded so Undo isn't a no-op.
    if prev_old == step.new_path {
        sqlx::query(
            "UPDATE action_history SET status = 'superseded', can_undo = 0, created_at = CURRENT_TIMESTAMP WHERE id = ?",
        )
        .bind(&prev_id)
        .execute(pool)
        .await?;
        return Ok(Some(prev_id));
    }

    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE action_history_steps SET new_path = ?, after_json = ? WHERE id = ?")
        .bind(&step.new_path)
        .bind(&step.after_json)
        .bind(&prev_step_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE action_history SET summary_text = ?, summary_params_json = ?, created_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(&record.summary_text)
    .bind(&record.summary_params_json)
    .bind(&prev_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(prev_id))
}

fn map_entry_row(row: sqlx::sqlite::SqliteRow) -> ActionHistoryEntry {
    let metadata_json: String = row.get("metadata_json");
    let contains_unsafe = serde_json::from_str::<serde_json::Value>(&metadata_json)
        .ok()
        .and_then(|v| v.get("contains_unsafe").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    ActionHistoryEntry {
        id: row.get("id"),
        game_id: row.get("game_id"),
        category: HistoryCategory::from_db(&row.get::<String, _>("category")),
        action_kind: row.get("action_kind"),
        summary_text: row.get("summary_text"),
        summary_params_json: row.get("summary_params_json"),
        status: HistoryStatus::from_db(&row.get::<String, _>("status")),
        can_undo: row.get::<i64, _>("can_undo") != 0,
        item_count: row.get::<i64, _>("item_count").max(0) as u32,
        checkpoint_id: row.get("checkpoint_id"),
        undo_parent_id: row.get("undo_parent_id"),
        delegated_rollback_ref: row.get("delegated_rollback_ref"),
        contains_unsafe,
        created_at: row.get("created_at"),
        undone_at: row.get("undone_at"),
    }
}

fn map_step_row(row: sqlx::sqlite::SqliteRow) -> ActionHistoryStep {
    ActionHistoryStep {
        id: row.get("id"),
        history_id: row.get("history_id"),
        sequence: row.get::<i64, _>("sequence").max(0) as u32,
        step_kind: row.get("step_kind"),
        target_scope: row.get("target_scope"),
        old_path: row.get("old_path"),
        new_path: row.get("new_path"),
        quarantine_path: row.get("quarantine_path"),
        expected_identity: row.get("expected_identity"),
        before_json: row.get("before_json"),
        after_json: row.get("after_json"),
        status: StepStatus::from_db(&row.get::<String, _>("status")),
    }
}

#[cfg(test)]
pub async fn list_history(
    pool: &SqlitePool,
    filter: &ActionHistoryFilter,
) -> Result<ActionHistoryPage, AppError> {
    list_history_with_safety(pool, filter, false).await
}

pub async fn list_history_with_safety(
    pool: &SqlitePool,
    filter: &ActionHistoryFilter,
    safe_mode_active: bool,
) -> Result<ActionHistoryPage, AppError> {
    let limit = i64::from(filter.limit.clamp(1, 200));
    let offset = i64::from(filter.offset);
    let category = filter.category.map(|c| c.as_str().to_string());
    let search_pattern = filter
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", escape_like(s)));
    let only_undoable = i64::from(filter.only_undoable.unwrap_or(false));
    let only_redoable = i64::from(filter.only_redoable.unwrap_or(false));
    let hide_unsafe_in_search = i64::from(safe_mode_active && search_pattern.is_some());

    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM action_history
           WHERE game_id = ?
             AND (? IS NULL OR category = ?)
             AND (? = 0 OR (status = 'undoable' AND can_undo = 1))
             AND (? = 0 OR (status = 'undone' AND delegated_rollback_ref IS NULL AND item_count > 0))
             AND (? = 0 OR COALESCE(json_extract(metadata_json, '$.contains_unsafe'), 0) = 0)
             AND (? IS NULL OR summary_text LIKE ? ESCAPE '\' OR action_kind LIKE ? ESCAPE '\')"#,
    )
    .bind(&filter.game_id)
    .bind(&category)
    .bind(&category)
    .bind(only_undoable)
    .bind(only_redoable)
    .bind(hide_unsafe_in_search)
    .bind(&search_pattern)
    .bind(&search_pattern)
    .bind(&search_pattern)
    .fetch_one(&mut *tx)
    .await?;

    let rows = sqlx::query(
        r#"SELECT id, game_id, category, action_kind, summary_text, summary_params_json,
                  status, can_undo, item_count, checkpoint_id, undo_parent_id,
                  delegated_rollback_ref, metadata_json, created_at, undone_at
           FROM action_history
           WHERE game_id = ?
             AND (? IS NULL OR category = ?)
             AND (? = 0 OR (status = 'undoable' AND can_undo = 1))
             AND (? = 0 OR (status = 'undone' AND delegated_rollback_ref IS NULL AND item_count > 0))
             AND (? = 0 OR COALESCE(json_extract(metadata_json, '$.contains_unsafe'), 0) = 0)
             AND (? IS NULL OR summary_text LIKE ? ESCAPE '\' OR action_kind LIKE ? ESCAPE '\')
           ORDER BY created_at DESC, rowid DESC
           LIMIT ? OFFSET ?"#,
    )
    .bind(&filter.game_id)
    .bind(&category)
    .bind(&category)
    .bind(only_undoable)
    .bind(only_redoable)
    .bind(hide_unsafe_in_search)
    .bind(&search_pattern)
    .bind(&search_pattern)
    .bind(&search_pattern)
    .bind(limit)
    .bind(offset)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let items: Vec<ActionHistoryEntry> = rows.into_iter().map(map_entry_row).collect();
    let total_u64 = total.max(0) as u64;
    let has_more = (offset as u64) + (items.len() as u64) < total_u64;
    Ok(ActionHistoryPage {
        items,
        total: total_u64,
        has_more,
    })
}

pub async fn get_history_detail(
    pool: &SqlitePool,
    history_id: &str,
) -> Result<Option<ActionHistoryDetail>, AppError> {
    let row = sqlx::query(
        r#"SELECT id, game_id, category, action_kind, summary_text, summary_params_json,
                  status, can_undo, item_count, checkpoint_id, undo_parent_id,
                  delegated_rollback_ref, metadata_json, created_at, undone_at
           FROM action_history WHERE id = ?"#,
    )
    .bind(history_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let entry = map_entry_row(row);
    let step_rows = sqlx::query(
        r#"SELECT id, history_id, sequence, step_kind, target_scope,
                  old_path, new_path, quarantine_path, expected_identity,
                  before_json, after_json, status
           FROM action_history_steps
           WHERE history_id = ?
           ORDER BY sequence ASC"#,
    )
    .bind(history_id)
    .fetch_all(pool)
    .await?;
    let steps = step_rows.into_iter().map(map_step_row).collect();
    Ok(Some(ActionHistoryDetail { entry, steps }))
}

pub async fn mark_history_undone(
    pool: &SqlitePool,
    history_id: &str,
    step_ids: &[String],
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE action_history SET status = 'undone', can_undo = 0, undone_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(history_id)
    .execute(&mut *tx)
    .await?;
    for step_id in step_ids {
        sqlx::query("UPDATE action_history_steps SET status = 'undone' WHERE id = ?")
            .bind(step_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn supersede_prior_ini_write_history(
    pool: &SqlitePool,
    game_id: &str,
    folder_path: &str,
    file_name: &str,
) -> Result<u64, AppError> {
    let normalized_folder = folder_path.replace('\\', "/").to_ascii_lowercase();
    let normalized_file = file_name.replace('\\', "/").to_ascii_lowercase();
    let result = sqlx::query(
        r#"UPDATE action_history
           SET status = 'superseded', can_undo = 0
           WHERE game_id = ?
             AND action_kind = 'write-mod-ini'
             AND status = 'undoable'
             AND can_undo = 1
             AND EXISTS (
                 SELECT 1 FROM action_history_steps s
                 WHERE s.history_id = action_history.id
                   AND LOWER(REPLACE(COALESCE(s.new_path, s.old_path, ''), '\', '/')) = ?
                   AND LOWER(REPLACE(COALESCE(json_extract(s.before_json, '$.file_name'), ''), '\', '/')) = ?
             )"#,
    )
    .bind(game_id)
    .bind(normalized_folder)
    .bind(normalized_file)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

pub async fn mark_history_redone(
    pool: &SqlitePool,
    history_id: &str,
    step_ids: &[String],
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE action_history SET status = 'undoable', can_undo = 1, undone_at = NULL WHERE id = ?",
    )
    .bind(history_id)
    .execute(&mut *tx)
    .await?;
    for step_id in step_ids {
        sqlx::query("UPDATE action_history_steps SET status = 'applied' WHERE id = ?")
            .bind(step_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn update_step_quarantine_path(
    pool: &SqlitePool,
    step_id: &str,
    quarantine_path: &str,
) -> Result<(), AppError> {
    sqlx::query("UPDATE action_history_steps SET quarantine_path = ? WHERE id = ?")
        .bind(quarantine_path)
        .bind(step_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn mark_step_status(
    pool: &SqlitePool,
    step_id: &str,
    status: StepStatus,
) -> Result<(), AppError> {
    sqlx::query("UPDATE action_history_steps SET status = ? WHERE id = ?")
        .bind(status.as_str())
        .bind(step_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn insert_checkpoint(
    pool: &SqlitePool,
    game_id: &str,
    trigger_kind: &str,
    label: &str,
    is_pinned: bool,
    payload: &CheckpointPayload,
) -> Result<ActionCheckpointSummary, AppError> {
    let id = Uuid::new_v4().to_string();
    let gz = compress_json(payload)?;
    let digest = blake3::hash(&gz).to_hex().to_string();
    let size_bytes = gz.len() as i64;
    let mod_count = payload.mods.len() as i64;
    let object_count = payload.objects.len() as i64;
    let collection_count = payload.collections.len() as i64;

    sqlx::query(
        r#"INSERT INTO action_checkpoints (
               id, game_id, trigger_kind, label, is_pinned, payload_gz, payload_blake3,
               size_bytes, mod_count, object_count, collection_count
           ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(&id)
    .bind(game_id)
    .bind(trigger_kind)
    .bind(label)
    .bind(i64::from(is_pinned))
    .bind(&gz)
    .bind(&digest)
    .bind(size_bytes)
    .bind(mod_count)
    .bind(object_count)
    .bind(collection_count)
    .execute(pool)
    .await?;

    let created_at: String =
        sqlx::query_scalar("SELECT created_at FROM action_checkpoints WHERE id = ?")
            .bind(&id)
            .fetch_one(pool)
            .await?;

    Ok(ActionCheckpointSummary {
        id,
        game_id: Some(game_id.to_string()),
        trigger_kind: trigger_kind.to_string(),
        label: label.to_string(),
        is_pinned,
        size_bytes: gz.len() as u64,
        mod_count: payload.mods.len() as u32,
        object_count: payload.objects.len() as u32,
        collection_count: payload.collections.len() as u32,
        created_at,
    })
}

pub async fn list_checkpoints(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<ActionCheckpointSummary>, AppError> {
    let rows = sqlx::query(
        r#"SELECT id, game_id, trigger_kind, label, is_pinned, size_bytes,
                  mod_count, object_count, collection_count, created_at
           FROM action_checkpoints
           WHERE game_id = ?
           ORDER BY is_pinned DESC, created_at DESC"#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| ActionCheckpointSummary {
            id: row.get("id"),
            game_id: row.get("game_id"),
            trigger_kind: row.get("trigger_kind"),
            label: row.get("label"),
            is_pinned: row.get::<i64, _>("is_pinned") != 0,
            size_bytes: row.get::<i64, _>("size_bytes").max(0) as u64,
            mod_count: row.get::<i64, _>("mod_count").max(0) as u32,
            object_count: row.get::<i64, _>("object_count").max(0) as u32,
            collection_count: row.get::<i64, _>("collection_count").max(0) as u32,
            created_at: row.get("created_at"),
        })
        .collect())
}

pub async fn load_checkpoint_payload(
    pool: &SqlitePool,
    checkpoint_id: &str,
) -> Result<(String, String, CheckpointPayload), AppError> {
    let row = sqlx::query(
        "SELECT game_id, label, payload_gz, payload_blake3 FROM action_checkpoints WHERE id = ?",
    )
    .bind(checkpoint_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Checkpoint '{checkpoint_id}' not found")))?;

    let game_id: String = row.get("game_id");
    let label: String = row.get("label");
    let gz: Vec<u8> = row.get("payload_gz");
    let expected: String = row.get("payload_blake3");
    let actual = blake3::hash(&gz).to_hex().to_string();
    if actual != expected {
        return Err(AppError::Validation(
            "Checkpoint integrity verification failed (BLAKE3 mismatch)".to_string(),
        ));
    }
    let payload: CheckpointPayload = decompress_json(&gz)?;
    Ok((game_id, label, payload))
}

pub async fn delete_checkpoint(pool: &SqlitePool, checkpoint_id: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM action_checkpoints WHERE id = ?")
        .bind(checkpoint_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_checkpoint_pinned(
    pool: &SqlitePool,
    checkpoint_id: &str,
    is_pinned: bool,
) -> Result<bool, AppError> {
    let result = sqlx::query("UPDATE action_checkpoints SET is_pinned = ? WHERE id = ?")
        .bind(i64::from(is_pinned))
        .bind(checkpoint_id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "Checkpoint '{checkpoint_id}' not found"
        )));
    }
    Ok(is_pinned)
}

pub async fn record_collection_revision_from_db(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    revision_kind: &str,
    history_id: Option<&str>,
) -> Result<Option<String>, AppError> {
    let row = sqlx::query(
        r#"SELECT id, name, is_safe, is_locked, sync_ini_preferences, signature, display_mod_count
           FROM collections WHERE id = ? AND game_id = ?"#,
    )
    .bind(collection_id)
    .bind(game_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let name: String = row.get("name");
    let is_safe: i64 = row.get("is_safe");
    let is_locked: i64 = row.get("is_locked");
    let sync_ini_preferences: i64 = row.get("sync_ini_preferences");
    let signature: Option<String> = row.get("signature");
    let display_mod_count: i64 = row.get("display_mod_count");

    let mod_rows = sqlx::query(
        r#"SELECT mod_path, mod_path_key, object_ref_key, preview_path, node_type,
                  warnings_json, is_safe, safety_source, ini_preferences_json
           FROM collection_mods WHERE collection_id = ?"#,
    )
    .bind(collection_id)
    .fetch_all(pool)
    .await?;
    let mods: Vec<CheckpointCollectionMod> = mod_rows
        .into_iter()
        .map(|r| CheckpointCollectionMod {
            mod_path: r.get("mod_path"),
            mod_path_key: r.get("mod_path_key"),
            object_ref_key: r.get("object_ref_key"),
            preview_path: r.get("preview_path"),
            node_type: r.get("node_type"),
            warnings_json: r.get("warnings_json"),
            is_safe: r.get::<i64, _>("is_safe") != 0,
            safety_source: r.get("safety_source"),
            ini_preferences_json: r.get("ini_preferences_json"),
        })
        .collect();

    let obj_rows = sqlx::query(
        r#"SELECT object_ref_key, object_display_name, is_enabled
           FROM collection_objects WHERE collection_id = ?"#,
    )
    .bind(collection_id)
    .fetch_all(pool)
    .await?;
    let objects: Vec<CheckpointCollectionObject> = obj_rows
        .into_iter()
        .map(|r| CheckpointCollectionObject {
            object_ref_key: r.get("object_ref_key"),
            object_display_name: r.get("object_display_name"),
            is_enabled: r.get::<i64, _>("is_enabled") != 0,
        })
        .collect();

    let snapshot_json = serde_json::to_string(&CollectionRevisionSnapshot { mods, objects })?;
    let rev_id = Uuid::new_v4().to_string();
    sqlx::query(
        r#"INSERT INTO collection_revisions (
            id, collection_id, game_id, revision_kind, name, is_safe, is_locked,
            sync_ini_preferences, snapshot_json, signature, display_mod_count, history_id
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(&rev_id)
    .bind(collection_id)
    .bind(game_id)
    .bind(revision_kind)
    .bind(&name)
    .bind(is_safe)
    .bind(is_locked)
    .bind(sync_ini_preferences)
    .bind(&snapshot_json)
    .bind(&signature)
    .bind(display_mod_count)
    .bind(history_id)
    .execute(pool)
    .await?;
    Ok(Some(rev_id))
}

pub async fn list_collection_revisions(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: Option<&str>,
) -> Result<Vec<CollectionRevisionSummary>, AppError> {
    let rows = sqlx::query(
        r#"SELECT id, collection_id, game_id, revision_kind, name, is_safe, is_locked,
                  sync_ini_preferences, display_mod_count, history_id, created_at
           FROM collection_revisions
           WHERE game_id = ?
             AND (? IS NULL OR collection_id = ?)
           ORDER BY created_at DESC
           LIMIT 100"#,
    )
    .bind(game_id)
    .bind(collection_id)
    .bind(collection_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| CollectionRevisionSummary {
            id: r.get("id"),
            collection_id: r.get("collection_id"),
            game_id: r.get("game_id"),
            revision_kind: r.get("revision_kind"),
            name: r.get("name"),
            is_safe: r.get::<i64, _>("is_safe") != 0,
            is_locked: r.get::<i64, _>("is_locked") != 0,
            sync_ini_preferences: r.get::<i64, _>("sync_ini_preferences") != 0,
            display_mod_count: r.get::<i64, _>("display_mod_count") as i32,
            history_id: r.get("history_id"),
            created_at: r.get("created_at"),
        })
        .collect())
}

pub async fn load_collection_revision(
    pool: &SqlitePool,
    revision_id: &str,
) -> Result<(String, CheckpointCollectionEntry), AppError> {
    let row = sqlx::query(
        r#"SELECT collection_id, game_id, name, is_safe, is_locked,
                  sync_ini_preferences, snapshot_json, signature, display_mod_count
           FROM collection_revisions WHERE id = ?"#,
    )
    .bind(revision_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Collection revision '{revision_id}' not found")))?;

    let game_id: String = row.get("game_id");
    let snapshot_json: String = row.get("snapshot_json");
    let snapshot: CollectionRevisionSnapshot = serde_json::from_str(&snapshot_json)?;
    let entry = CheckpointCollectionEntry {
        id: row.get("collection_id"),
        name: row.get("name"),
        is_safe: row.get::<i64, _>("is_safe") != 0,
        is_locked: row.get::<i64, _>("is_locked") != 0,
        sync_ini_preferences: row.get::<i64, _>("sync_ini_preferences") != 0,
        swaplock_mode: None,
        signature: row.get("signature"),
        display_mod_count: row.get("display_mod_count"),
        snapshot_json: None,
        mods: snapshot.mods,
        objects: snapshot.objects,
    };
    Ok((game_id, entry))
}

pub async fn prune_history_for_game(
    pool: &SqlitePool,
    game_id: &str,
    max_toggles: Option<i64>,
    max_structural: Option<i64>,
    retention_days: Option<i64>,
    max_auto_checkpoints: Option<i64>,
) -> Result<u64, AppError> {
    let toggle_cap = max_toggles.unwrap_or(DEFAULT_TOGGLE_RETENTION).max(20);
    let structural_cap = max_structural
        .unwrap_or(DEFAULT_STRUCTURAL_RETENTION)
        .max(50);
    let days = retention_days.unwrap_or(DEFAULT_RETENTION_DAYS).max(7);
    let checkpoint_cap = max_auto_checkpoints
        .unwrap_or(DEFAULT_MAX_AUTO_CHECKPOINTS)
        .max(5);
    let cutoff_modifier = format!("-{days} days");

    let mut tx = pool.begin().await?;
    let mut deleted = 0u64;
    deleted += sqlx::query(
        r#"DELETE FROM action_history
           WHERE game_id = ? AND category = 'toggle' AND item_count = 1
             AND id NOT IN (
                 SELECT id FROM action_history
                 WHERE game_id = ? AND category = 'toggle' AND item_count = 1
                 ORDER BY created_at DESC, rowid DESC LIMIT ?
             )"#,
    )
    .bind(game_id)
    .bind(game_id)
    .bind(toggle_cap)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    deleted += sqlx::query(
        r#"DELETE FROM action_history
           WHERE game_id = ? AND NOT (category = 'toggle' AND item_count = 1)
             AND (
                 datetime(created_at) < datetime('now', ?)
                 OR id NOT IN (
                     SELECT id FROM action_history
                     WHERE game_id = ? AND NOT (category = 'toggle' AND item_count = 1)
                     ORDER BY created_at DESC, rowid DESC LIMIT ?
                 )
             )"#,
    )
    .bind(game_id)
    .bind(&cutoff_modifier)
    .bind(game_id)
    .bind(structural_cap)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    deleted += sqlx::query(
        r#"DELETE FROM action_checkpoints
           WHERE game_id = ? AND is_pinned = 0 AND trigger_kind != 'manual'
             AND id NOT IN (
                 SELECT checkpoint_id FROM action_history WHERE checkpoint_id IS NOT NULL
             )
             AND id NOT IN (
                 SELECT id FROM action_checkpoints
                 WHERE game_id = ? AND is_pinned = 0 AND trigger_kind != 'manual'
                 ORDER BY created_at DESC, rowid DESC LIMIT ?
             )"#,
    )
    .bind(game_id)
    .bind(game_id)
    .bind(checkpoint_cap)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    deleted += sqlx::query(
        r#"DELETE FROM collection_revisions
           WHERE game_id = ?
             AND id NOT IN (
                 SELECT id FROM collection_revisions
                 WHERE game_id = ?
                 ORDER BY created_at DESC, rowid DESC LIMIT ?
             )"#,
    )
    .bind(game_id)
    .bind(game_id)
    .bind(DEFAULT_MAX_COLLECTION_REVISIONS)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    tx.commit().await?;
    Ok(deleted)
}

pub async fn record_best_effort(pool: &SqlitePool, record: NewHistoryRecord) -> Option<String> {
    let action_kind = record.action_kind.clone();
    match insert_history_record(pool, record).await {
        Ok(id) => Some(id),
        Err(err) => {
            log::warn!("Failed to record '{action_kind}' history entry: {err}");
            None
        }
    }
}

/// Returns `true` if any JSON safety payload marks a mod unsafe or unclassified.
pub fn json_payload_is_unsafe(raw: Option<&str>) -> bool {
    raw.and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .is_some_and(|v| {
            if let Some(explicit) = v.get("contains_unsafe").and_then(|b| b.as_bool()) {
                return explicit;
            }
            let is_safe = v.get("is_safe").and_then(|b| b.as_bool());
            let src = v.get("safety_source").and_then(|s| s.as_str());
            matches!(
                (is_safe, src),
                (Some(false), _) | (_, Some("unknown")) | (Some(true), Some(""))
            )
        })
}

fn normalize_metadata_with_safety(
    metadata_json: &str,
    steps: &[crate::modules::history::domain::NewHistoryStep],
) -> String {
    let step_has_unsafe = steps.iter().any(|s| {
        json_payload_is_unsafe(s.before_json.as_deref())
            || json_payload_is_unsafe(s.after_json.as_deref())
    });
    if !step_has_unsafe {
        return metadata_json.to_string();
    }
    let mut obj = serde_json::from_str::<serde_json::Value>(metadata_json)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    obj.insert("contains_unsafe".to_string(), serde_json::Value::Bool(true));
    serde_json::Value::Object(obj).to_string()
}

pub async fn lookup_mod_safety_for_paths(
    pool: &SqlitePool,
    game_id: &str,
    mods_root: &std::path::Path,
    paths: &[std::path::PathBuf],
) -> Vec<(String, bool, String)> {
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let rel = path
            .strip_prefix(mods_root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/").to_ascii_lowercase())
            .unwrap_or_else(|| {
                path.to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase()
            });
        let row: Option<(i64, String)> = sqlx::query_as(
            "SELECT is_safe, safety_source FROM mods WHERE game_id = ? AND lower(folder_path) = ? LIMIT 1",
        )
        .bind(game_id)
        .bind(&rel)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
        if let Some((is_safe, safety_source)) = row {
            out.push((rel, is_safe != 0, safety_source));
        }
    }
    out
}

pub async fn prune_history_for_all_games(
    pool: &SqlitePool,
    max_toggles: Option<i64>,
    max_structural: Option<i64>,
    retention_days: Option<i64>,
    max_auto_checkpoints: Option<i64>,
) -> Result<u64, AppError> {
    let game_ids: Vec<String> = sqlx::query_scalar("SELECT id FROM games")
        .fetch_all(pool)
        .await?;
    let mut total = 0u64;
    for game_id in game_ids {
        total += prune_history_for_game(
            pool,
            &game_id,
            max_toggles,
            max_structural,
            retention_days,
            max_auto_checkpoints,
        )
        .await?;
    }
    Ok(total)
}

/// Removes rolled-back pre-apply action checkpoint and collection revision records.
pub async fn delete_pre_apply_records(
    pool: &SqlitePool,
    game_id: &str,
    checkpoint_id: Option<&str>,
    revision_id: Option<&str>,
) {
    if let Some(cp_id) = checkpoint_id {
        if let Err(err) = sqlx::query("DELETE FROM action_checkpoints WHERE id = ?")
            .bind(cp_id)
            .execute(pool)
            .await
        {
            log::warn!(
                "Failed to remove rollback action checkpoint '{cp_id}' for game '{game_id}': {err}"
            );
        }
    }
    if let Some(rev_id) = revision_id {
        if let Err(err) = sqlx::query("DELETE FROM collection_revisions WHERE id = ?")
            .bind(rev_id)
            .execute(pool)
            .await
        {
            log::warn!(
                "Failed to remove rollback collection revision '{rev_id}' for game '{game_id}': {err}"
            );
        }
    }
}
