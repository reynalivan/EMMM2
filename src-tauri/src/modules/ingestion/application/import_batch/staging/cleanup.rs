use crate::shared::errors::AppError;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

const DEFERRED_CLEANUP_DIRECTORY: &str = ".cleanup";

/// Detach startup garbage before import commands can create unreferenced attempts.
/// The event-loop worker only deletes detached payloads, never live staging.
pub fn prepare_startup_staging_cleanup(
    staging_root: &Path,
    terminal_batch_ids: &[String],
    referenced_staging_paths: &[String],
) -> Result<usize, AppError> {
    if !staging_root.exists() {
        return Ok(0);
    }
    let root = staging_root.canonicalize()?;
    let retained_attempts = referenced_attempt_directories(&root, referenced_staging_paths)?;
    let terminal_ids = terminal_batch_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let mut garbage = Vec::new();
    for batch in owned_uuid_directories(&root)? {
        let batch_id = batch.file_name().unwrap_or_default().to_string_lossy();
        if terminal_ids.contains(batch_id.as_ref())
            && !retained_attempts
                .iter()
                .any(|attempt| attempt.starts_with(&batch))
        {
            garbage.push(batch);
            continue;
        }
        for item in owned_uuid_directories(&batch)? {
            for attempt in owned_uuid_directories(&item)? {
                if !retained_attempts.contains(&attempt) {
                    garbage.push(attempt);
                }
            }
        }
    }
    if garbage.is_empty() {
        return Ok(0);
    }
    let cleanup = root.join(DEFERRED_CLEANUP_DIRECTORY);
    std::fs::create_dir_all(&cleanup)?;
    let cleanup = validated_cleanup_directory(&root)?;
    let mut empty_parents = BTreeSet::new();
    for source in &garbage {
        let destination = cleanup.join(uuid::Uuid::new_v4().to_string());
        crate::platform::fs::rename::rename_no_replace(source, &destination)?;
        if let Some(item) = source.parent().filter(|parent| *parent != root) {
            empty_parents.insert(item.to_path_buf());
            if let Some(batch) = item.parent().filter(|parent| *parent != root) {
                empty_parents.insert(batch.to_path_buf());
            }
        }
    }
    for parent in empty_parents.iter().rev() {
        remove_dir_if_empty(parent)?;
    }
    Ok(garbage.len())
}

pub fn cleanup_deferred_staging(staging_root: &Path) -> Result<usize, AppError> {
    if !staging_root.exists() {
        return Ok(0);
    }
    let root = staging_root.canonicalize()?;
    if !root.join(DEFERRED_CLEANUP_DIRECTORY).exists() {
        return Ok(0);
    }
    let cleanup = validated_cleanup_directory(&root)?;
    let payloads = owned_uuid_directories(&cleanup)?;
    for payload in &payloads {
        std::fs::remove_dir_all(payload)?;
    }
    remove_dir_if_empty(&cleanup)?;
    Ok(payloads.len())
}

fn validated_cleanup_directory(root: &Path) -> Result<PathBuf, AppError> {
    let path = root.join(DEFERRED_CLEANUP_DIRECTORY);
    let metadata = std::fs::symlink_metadata(&path)?;
    let canonical = path.canonicalize()?;
    if !metadata.is_dir()
        || crate::platform::fs::file_utils::is_reparse_or_symlink(&metadata)
        || canonical.parent() != Some(root)
    {
        return Err(AppError::Security(
            "Deferred staging cleanup directory escaped its owned root".to_string(),
        ));
    }
    Ok(canonical)
}

pub fn cleanup_batch_staging(staging_root: &Path, batch_id: &str) -> Result<bool, AppError> {
    if uuid::Uuid::parse_str(batch_id).is_err() || !staging_root.exists() {
        return Ok(false);
    }
    let root = staging_root.canonicalize()?;
    let target = root.join(batch_id);
    let metadata = match std::fs::symlink_metadata(&target) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if crate::platform::fs::file_utils::is_reparse_or_symlink(&metadata) {
        return Err(AppError::Security(
            "Import staging cleanup target must not be a symlink or reparse point".to_string(),
        ));
    }
    let canonical_target = target.canonicalize()?;
    if canonical_target.parent() != Some(root.as_path()) {
        return Err(AppError::Security(
            "Import staging cleanup target escaped its owned root".to_string(),
        ));
    }
    std::fs::remove_dir_all(canonical_target)?;
    Ok(true)
}

fn referenced_attempt_directories(
    root: &Path,
    referenced_staging_paths: &[String],
) -> Result<HashSet<PathBuf>, AppError> {
    let mut attempts = HashSet::new();

    for staging_path in referenced_staging_paths {
        let path = Path::new(staging_path);
        if !path.exists() {
            continue;
        }

        let canonical_path = path.canonicalize()?;
        let relative = canonical_path.strip_prefix(root).map_err(|_| {
            AppError::Security("Import staging reference escaped its owned root".to_string())
        })?;
        let components = relative.components().collect::<Vec<_>>();
        let [std::path::Component::Normal(batch_id), std::path::Component::Normal(item_id), std::path::Component::Normal(attempt_id), std::path::Component::Normal(kind), ..] =
            components.as_slice()
        else {
            return Err(AppError::Security(
                "Import staging reference has an invalid owned layout".to_string(),
            ));
        };
        if uuid::Uuid::parse_str(&batch_id.to_string_lossy()).is_err()
            || uuid::Uuid::parse_str(&item_id.to_string_lossy()).is_err()
            || uuid::Uuid::parse_str(&attempt_id.to_string_lossy()).is_err()
            || !matches!(kind.to_str(), Some("extracted" | "roots"))
        {
            return Err(AppError::Security(
                "Import staging reference has an invalid owned layout".to_string(),
            ));
        }

        let attempt = root
            .join(batch_id)
            .join(item_id)
            .join(attempt_id)
            .canonicalize()?;
        attempts.insert(attempt);
    }

    Ok(attempts)
}

fn owned_uuid_directories(parent: &Path) -> Result<Vec<PathBuf>, AppError> {
    let mut directories = Vec::new();
    for entry in std::fs::read_dir(parent)? {
        let entry = entry?;
        if uuid::Uuid::parse_str(&entry.file_name().to_string_lossy()).is_err() {
            continue;
        }
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if crate::platform::fs::file_utils::is_reparse_or_symlink(&metadata) {
            return Err(AppError::Security(
                "Import staging directory must not be a symlink or reparse point".to_string(),
            ));
        }
        if !metadata.is_dir() {
            continue;
        }
        let canonical = path.canonicalize()?;
        if canonical.parent() != Some(parent) {
            return Err(AppError::Security(
                "Import staging directory escaped its owned root".to_string(),
            ));
        }
        directories.push(canonical);
    }
    Ok(directories)
}

fn remove_dir_if_empty(path: &Path) -> Result<(), AppError> {
    if std::fs::read_dir(path)?.next().is_none() {
        std::fs::remove_dir(path)?;
    }
    Ok(())
}

pub(super) fn cleanup_item_staging(
    staging_root: &Path,
    batch_id: &str,
    item_id: &str,
) -> Result<bool, AppError> {
    if uuid::Uuid::parse_str(batch_id).is_err()
        || uuid::Uuid::parse_str(item_id).is_err()
        || !staging_root.exists()
    {
        return Ok(false);
    }
    let root = staging_root.canonicalize()?;
    let batch = root.join(batch_id);
    let target = batch.join(item_id);
    let batch_metadata = match std::fs::symlink_metadata(&batch) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if crate::platform::fs::file_utils::is_reparse_or_symlink(&batch_metadata) {
        return Err(AppError::Security(
            "Import item staging cleanup batch must not be a symlink or reparse point".to_string(),
        ));
    }
    let target_metadata = match std::fs::symlink_metadata(&target) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if crate::platform::fs::file_utils::is_reparse_or_symlink(&target_metadata) {
        return Err(AppError::Security(
            "Import item staging cleanup target must not be a symlink or reparse point".to_string(),
        ));
    }
    let canonical_batch = batch.canonicalize()?;
    let canonical_target = target.canonicalize()?;
    if canonical_batch.parent() != Some(root.as_path())
        || canonical_target.parent() != Some(canonical_batch.as_path())
    {
        return Err(AppError::Security(
            "Import item staging cleanup target escaped its owned root".to_string(),
        ));
    }
    std::fs::remove_dir_all(canonical_target)?;
    Ok(true)
}
