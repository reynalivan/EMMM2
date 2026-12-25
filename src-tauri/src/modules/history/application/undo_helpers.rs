use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use crate::modules::history::adapters::sqlite as repo;
use crate::modules::history::domain::{ActionHistoryStep, UndoStepPreview};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::file_utils::is_reserved_windows_name;
use crate::shared::errors::AppError;

pub(super) fn base_name_without_disabled(name: &str) -> &str {
    name.strip_prefix(crate::DISABLED_PREFIX).unwrap_or(name)
}

pub(super) fn plan_rename_undo_target(old_path: &Path, current_path: &Path) -> Option<PathBuf> {
    let old_base = old_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(base_name_without_disabled)?;
    let current_name = current_path.file_name().and_then(|n| n.to_str())?;
    let target_name = if is_disabled_folder(current_name) {
        format!("{}{}", crate::DISABLED_PREFIX, old_base)
    } else {
        old_base.to_string()
    };
    Some(old_path.with_file_name(target_name))
}

pub(super) async fn is_collection_locked(
    pool: &SqlitePool,
    collection_id: &str,
) -> Result<bool, AppError> {
    let locked: Option<i64> = sqlx::query_scalar("SELECT is_locked FROM collections WHERE id = ?")
        .bind(collection_id)
        .fetch_optional(pool)
        .await?;
    Ok(locked == Some(1))
}

pub(super) async fn load_locked_collection_ids(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<HashSet<String>, AppError> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM collections WHERE game_id = ? AND is_locked = 1")
            .bind(game_id)
            .fetch_all(pool)
            .await?;
    Ok(ids.into_iter().collect())
}

pub(super) async fn load_cold_storage_paths(pool: &SqlitePool, game_id: &str) -> HashSet<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT lower(original_rel_path) FROM mod_cold_storage WHERE game_id = ? AND storage_state = 'cold'",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|p| p.replace('\\', "/"))
    .collect()
}

pub(super) fn step_label(step: &ActionHistoryStep) -> String {
    step.new_path
        .as_deref()
        .or(step.old_path.as_deref())
        .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
        .unwrap_or(&step.step_kind)
        .to_string()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_step_preview(
    planned: &mut Vec<UndoStepPreview>,
    blockers: &mut Vec<String>,
    step: &ActionHistoryStep,
    can_undo: bool,
    blocker: Option<String>,
    warning: Option<String>,
    requires_recycle_bin: bool,
    recycle_bin_found: Option<bool>,
) {
    if let Some(ref b) = blocker {
        blockers.push(b.clone());
    }
    planned.push(UndoStepPreview {
        step_id: step.id.clone(),
        sequence: step.sequence,
        step_kind: step.step_kind.clone(),
        label: step_label(step),
        can_undo,
        blocker,
        warning,
        requires_recycle_bin,
        recycle_bin_found,
    });
}

pub(super) fn extract_json_str(raw: &Option<String>, key: &str) -> Option<String> {
    raw.as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| v.get(key).and_then(|x| x.as_str()).map(ToOwned::to_owned))
}

pub(super) fn step_is_unsafe(step: &ActionHistoryStep) -> bool {
    repo::json_payload_is_unsafe(step.before_json.as_deref())
        || repo::json_payload_is_unsafe(step.after_json.as_deref())
}

pub(super) fn validate_leaf_file_name(
    file_name: &std::ffi::OsStr,
    raw_path: &str,
) -> Result<(), AppError> {
    let name = file_name.to_str().ok_or_else(|| {
        AppError::Security(format!("History path has non-UTF-8 file name: {raw_path}"))
    })?;
    if name.is_empty() || name == "." || name == ".." {
        return Err(AppError::Security(format!(
            "History path has invalid file name: {raw_path}"
        )));
    }
    if name.contains([':', '\0', '/', '\\']) {
        return Err(AppError::Security(format!(
            "History path file name contains forbidden characters: {raw_path}"
        )));
    }
    if name.ends_with(['.', ' ']) {
        return Err(AppError::Security(format!(
            "History path file name has trailing dot or space: {raw_path}"
        )));
    }
    if is_reserved_windows_name(name) {
        return Err(AppError::Security(format!(
            "History path uses a reserved Windows device name: {raw_path}"
        )));
    }
    Ok(())
}

/// Rejects any SQLite-stored path that escapes the game's configured `mods_root`,
/// including non-existent destinations (lexical `..` + leaf validation + canonicalized parent check).
pub(super) fn ensure_under_mods_root(
    config: &ConfigService,
    game_id: &str,
    raw_path: &str,
) -> Result<PathBuf, AppError> {
    let target = PathBuf::from(raw_path);
    if target.exists() {
        return Ok(
            crate::platform::fs::guard::validate_path(config, game_id, raw_path)?.into_path_buf(),
        );
    }
    let parent = target.parent().ok_or_else(|| {
        AppError::Security(format!("History path has no parent directory: {raw_path}"))
    })?;
    let file_name = target
        .file_name()
        .ok_or_else(|| AppError::Security(format!("History path has no file name: {raw_path}")))?;
    validate_leaf_file_name(file_name, raw_path)?;
    if target
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::Security(format!(
            "History path contains traversal segments: {raw_path}"
        )));
    }
    let validated_parent =
        crate::platform::fs::guard::validate_path(config, game_id, &parent.to_string_lossy())?
            .into_path_buf();
    Ok(validated_parent.join(file_name))
}
