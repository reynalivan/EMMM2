//! Folder entry listing service for the Scan Review tooltip.
//!
//! Resolves the game's mods_path from the DB and reads the filesystem to
//! return a bounded list of child entries from a given directory.

use crate::shared::errors::ScannerError;
use serde::{Deserialize, Serialize};

/// A single item in a folder listing (used by the Scan Review hover tooltip).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct FolderEntry {
    pub name: String,
    pub is_dir: bool,
}

/// List the immediate children (up to 50) of `folder_path` after verifying it
/// is canonically contained within the game's mods root.
pub async fn list_folder_entries(
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    folder_path: &str,
) -> Result<Vec<FolderEntry>, ScannerError> {
    let validated = crate::platform::fs::guard::validate_path(config, game_id, folder_path)
        .map_err(|error| ScannerError::Validation(error.to_string()))?;
    let dir_path = validated.to_path_buf();

    tokio::task::spawn_blocking(move || {
        if !dir_path.is_dir() {
            return Err(ScannerError::Validation(format!(
                "Not a directory: {}",
                dir_path.display()
            )));
        }

        let read_dir = std::fs::read_dir(&dir_path)?;

        let mut entries: Vec<FolderEntry> = read_dir
            .filter_map(|e| e.ok())
            .map(|e| FolderEntry {
                name: e.file_name().to_string_lossy().to_string(),
                is_dir: e.file_type().map(|ft| ft.is_dir()).unwrap_or(false),
            })
            .take(50)
            .collect();

        // Sort: directories first, then alphabetically
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));

        Ok(entries)
    })
    .await
    .map_err(|error| ScannerError::Io(error.to_string()))?
}
