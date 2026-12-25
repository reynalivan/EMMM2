use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum BisectScope {
    Mod,
    Ini,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum BisectStatus {
    Running,
    Found,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BisectHistoryEntry {
    pub version: u32,
    pub disabled_batch: Vec<String>,
    pub remaining: Vec<String>,
    pub verdict_fixed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BisectSession {
    pub session_id: String,
    pub game_id: String,
    pub scope: BisectScope,
    pub root_path: String,
    pub status: BisectStatus,
    pub version: u32,
    pub initial_candidates: Vec<String>,
    pub remaining: Vec<String>,
    pub current_disabled_batch: Vec<String>,
    pub pinned_exclusions: Vec<String>,
    pub culprit: Option<String>,
    pub history: Vec<BisectHistoryEntry>,
    pub started_at_utc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct StartBisectRequest {
    pub game_id: String,
    pub scope: BisectScope,
    pub root_path: String,
    pub candidates: Vec<String>,
    pub pinned_exclusions: Vec<String>,
}

pub fn session_file_path(app_data_dir: &Path, game_id: &str) -> PathBuf {
    let safe_id: String = game_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    app_data_dir.join("bisect").join(format!("{safe_id}.json"))
}

pub fn save_session_file(
    app_data_dir: &Path,
    session: &BisectSession,
) -> Result<PathBuf, AppError> {
    let path = session_file_path(app_data_dir, &session.game_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = serde_json::to_vec_pretty(session)
        .map_err(|e| AppError::Internal(format!("Failed to serialize bisect session: {e}")))?;
    atomic_write(&path, &payload)?;
    Ok(path)
}

pub fn load_session_file(
    app_data_dir: &Path,
    game_id: &str,
) -> Result<Option<BisectSession>, AppError> {
    let path = session_file_path(app_data_dir, game_id);
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&path)?;
    let session = serde_json::from_slice::<BisectSession>(&bytes)
        .map_err(|e| AppError::Validation(format!("Corrupt bisect session file: {e}")))?;
    Ok(Some(session))
}

pub fn delete_session_file(app_data_dir: &Path, game_id: &str) -> Result<(), AppError> {
    let path = session_file_path(app_data_dir, game_id);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(AppError::Io(err.to_string())),
    }
}
