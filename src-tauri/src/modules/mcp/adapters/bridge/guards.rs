use crate::modules::mcp::domain::{
    resolve_contained_file_path, resolve_contained_mod_path, validate_safe_relative_path,
};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;
use serde_json::Value;
use std::path::PathBuf;

pub(crate) fn require_confirm(args: &Value, tool_name: &str) -> Result<(), AppError> {
    if !args
        .get("confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(AppError::Validation(format!(
            "Guardrail blocked '{tool_name}': confirm=true is required."
        )));
    }
    Ok(())
}

pub(crate) fn req_str(args: &Value, key: &str) -> Result<String, AppError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| AppError::Validation(format!("Missing '{key}'")))
}

pub(crate) fn req_non_empty_str(args: &Value, key: &str) -> Result<String, AppError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| AppError::Validation(format!("Missing non-empty '{key}'")))
}

pub(crate) fn req_bool(args: &Value, key: &str) -> Result<bool, AppError> {
    args.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| AppError::Validation(format!("Missing boolean '{key}'")))
}

pub(super) fn req_str_vec(args: &Value, key: &str) -> Result<Vec<String>, AppError> {
    let arr = args
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::Validation(format!("Missing array '{key}'")))?;
    let values: Vec<String> = arr
        .iter()
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();
    Ok(values)
}

pub(super) fn parse_arg<T: serde::de::DeserializeOwned>(
    args: &Value,
    key: &str,
) -> Result<T, AppError> {
    let value = args
        .get(key)
        .ok_or_else(|| AppError::Validation(format!("Missing '{key}'")))?;
    serde_json::from_value(value.clone())
        .map_err(|err| AppError::Validation(format!("Invalid '{key}': {err}")))
}

pub(super) fn require_contained_mod_path(
    config: &ConfigService,
    game_id: &str,
    folder_path: &str,
) -> Result<PathBuf, AppError> {
    let mods_root = config.require_mods_root(game_id)?;
    resolve_contained_mod_path(&mods_root, folder_path)
}

pub(super) fn require_contained_mod_str(
    config: &ConfigService,
    game_id: &str,
    folder_path: &str,
) -> Result<String, AppError> {
    Ok(require_contained_mod_path(config, game_id, folder_path)?
        .to_string_lossy()
        .to_string())
}

pub(super) fn require_contained_file_str(
    config: &ConfigService,
    game_id: &str,
    file_path: &str,
) -> Result<String, AppError> {
    let mods_root = config.require_mods_root(game_id)?;
    Ok(resolve_contained_file_path(&mods_root, file_path)?
        .to_string_lossy()
        .to_string())
}

/// Validates a relative path stays inside `mods_root` (no traversal, root, or NUL bytes)
/// and checks canonical containment when the target exists.
pub(super) fn require_contained_relative_ini(
    config: &ConfigService,
    game_id: &str,
    relative_ini_path: &str,
) -> Result<String, AppError> {
    let rel = validate_safe_relative_path(relative_ini_path)?;
    let mods_root = config.require_mods_root(game_id)?;
    let canonical_root = mods_root.canonicalize().map_err(|err| {
        AppError::NotFound(format!(
            "Mods root is inaccessible ({}): {err}",
            mods_root.display()
        ))
    })?;
    let candidate = mods_root.join(&rel);
    if candidate.exists() {
        let canonical_target = candidate.canonicalize().map_err(|_| {
            AppError::NotFound(format!("INI file not found: '{relative_ini_path}'"))
        })?;
        if !canonical_target.starts_with(&canonical_root) {
            return Err(AppError::Validation(format!(
                "INI path escapes configured Mods root: {relative_ini_path}"
            )));
        }
    }
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

pub(crate) fn require_safe_relative_filename(raw: &str) -> Result<String, AppError> {
    let rel = validate_safe_relative_path(raw)?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}
