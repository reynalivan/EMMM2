//! Deterministic OS Recycle Bin lookup and collision-safe restore via `trash::os_limited`.
//!
//! Because EMMM2 renames deleted folders to unique UUID sibling paths (`.emmm-trash-<uuid>`
//! or `.emmm-duplicate-quarantine-<uuid>`) prior to calling `trash::delete`, matching by
//! `(original_parent, quarantine_name)` identifies the exact deleted item without ambiguity
//! and restores it into a collision-free path before our own `rename_no_replace`.

use std::collections::HashSet;
use std::path::Path;

use crate::shared::errors::AppError;

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn matches_quarantine_path(item: &trash::TrashItem, quarantine_path: &Path) -> bool {
    let Some(expected_parent) = quarantine_path.parent() else {
        return false;
    };
    let Some(expected_name) = quarantine_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(actual_name) = item.name.to_str() else {
        return false;
    };
    #[cfg(target_os = "windows")]
    {
        let exp_p = normalize_win_path(expected_parent);
        let act_p = normalize_win_path(&item.original_parent);
        exp_p.eq_ignore_ascii_case(&act_p) && expected_name.eq_ignore_ascii_case(actual_name)
    }
    #[cfg(not(target_os = "windows"))]
    {
        item.original_parent == expected_parent && actual_name == expected_name
    }
}

#[cfg(target_os = "windows")]
fn normalize_win_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\")
        .unwrap_or(&s)
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
}

/// Builds a case-normalized `(parent, name)` key for deterministic Recycle Bin matching.
pub fn quarantine_key(path: &Path) -> Option<(String, String)> {
    let parent = path.parent()?;
    let name = path.file_name()?.to_str()?;
    #[cfg(target_os = "windows")]
    {
        Some((
            normalize_win_path(parent).to_ascii_lowercase(),
            name.to_ascii_lowercase(),
        ))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Some((parent.to_string_lossy().into_owned(), name.to_string()))
    }
}

/// Lists all `(parent, name)` keys currently present in the OS Recycle Bin in a single scan.
pub fn list_quarantined_keys() -> Result<Option<HashSet<(String, String)>>, AppError> {
    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    {
        let items = trash::os_limited::list()
            .map_err(|e| AppError::Io(format!("Failed to inspect OS Recycle Bin: {e}")))?;
        let keys = items
            .into_iter()
            .filter_map(|item| {
                let name = item.name.to_str()?;
                #[cfg(target_os = "windows")]
                {
                    Some((
                        normalize_win_path(&item.original_parent).to_ascii_lowercase(),
                        name.to_ascii_lowercase(),
                    ))
                }
                #[cfg(not(target_os = "windows"))]
                {
                    Some((
                        item.original_parent.to_string_lossy().into_owned(),
                        name.to_string(),
                    ))
                }
            })
            .collect();
        Ok(Some(keys))
    }
    #[cfg(not(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    )))]
    {
        Ok(None)
    }
}

/// Restores the exact quarantined item from the OS Recycle Bin into `quarantine_path`
/// and then atomically renames it to `target_path` using `rename_no_replace`.
///
/// Precondition: caller holds `MutationCoordinator` + `WatcherSuppressor` and has verified
/// `!target_path.exists()`.
pub fn restore_quarantined_item(
    quarantine_path: &Path,
    target_path: &Path,
    expected_identity: Option<&str>,
) -> Result<(), AppError> {
    if target_path.exists() {
        return Err(AppError::Validation(format!(
            "RestoreCollision: target already exists at {}",
            target_path.display()
        )));
    }
    let Some(target_parent) = target_path.parent() else {
        return Err(AppError::Validation(
            "Restore target has no parent directory".to_string(),
        ));
    };
    if !target_parent.exists() {
        return Err(AppError::Validation(format!(
            "Restore parent folder does not exist: {}",
            target_parent.display()
        )));
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    {
        let items = trash::os_limited::list()
            .map_err(|e| AppError::Io(format!("Failed to inspect OS Recycle Bin: {e}")))?;
        let matched = items
            .into_iter()
            .find(|item| matches_quarantine_path(item, quarantine_path))
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "RecycleBinMissing: item '{}' is no longer in the OS Recycle Bin",
                    quarantine_path.display()
                ))
            })?;

        if quarantine_path.exists() {
            return Err(AppError::Validation(format!(
                "Quarantine restore slot already exists: {}",
                quarantine_path.display()
            )));
        }

        trash::os_limited::restore_all([matched]).map_err(|e| {
            AppError::Io(format!("Failed to restore item from OS Recycle Bin: {e}"))
        })?;

        if !quarantine_path.exists() {
            return Err(AppError::Io(format!(
                "Item restored from OS Recycle Bin did not appear at {}",
                quarantine_path.display()
            )));
        }

        if let Some(expected_id) = expected_identity {
            if let Some(actual_id) =
                crate::platform::fs::file_utils::filesystem_identity(quarantine_path)
            {
                if actual_id != expected_id {
                    log::warn!(
                        "Restored Recycle Bin item identity changed (expected {expected_id}, got {actual_id}); continuing rename to {}",
                        target_path.display()
                    );
                }
            }
        }

        crate::platform::fs::rename::rename_no_replace(quarantine_path, target_path).map_err(
            |e| {
                log::warn!(
                    "Recycle Bin restore left item at '{}' because moving to '{}' failed: {e}",
                    quarantine_path.display(),
                    target_path.display()
                );
                AppError::Io(format!(
                    "Restored item from Recycle Bin at '{}' but failed to move to '{}': {e}. Move or rename that folder once unlocked.",
                    quarantine_path.display(),
                    target_path.display()
                ))
            },
        )?;
        Ok(())
    }
    #[cfg(not(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    )))]
    {
        let _ = (quarantine_path, expected_identity);
        Err(AppError::Validation(
            "Programmatic Recycle Bin restore is not supported on this platform".to_string(),
        ))
    }
}

/// Opens the native Windows Recycle Bin folder for manual inspection.
pub fn open_system_recycle_bin() -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg("shell:RecycleBinFolder")
            .spawn()
            .map_err(|error| AppError::Io(format!("Failed to open Recycle Bin: {error}")))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(AppError::Validation(
            "Opening the system Recycle Bin is only supported on Windows".to_string(),
        ))
    }
}
