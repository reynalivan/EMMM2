use std::path::Path;

use crate::modules::mutation::journal::{
    MutationStepKind, OperationStep, FOLDER_CREATE_STAGE_PREFIX,
};
use crate::platform::fs::rename::rename_no_replace;
use crate::shared::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DiskStepState {
    AtSource,
    AtTarget,
    AtStage,
    Skipped,
    Ambiguous,
}

pub(super) fn path_is_absent(path: &Path) -> Result<bool, AppError> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn validate_folder_create_step(step: &OperationStep) -> Result<(), AppError> {
    let old = step.old_path.as_deref().expect("validated old_path");
    let new = step.new_path.as_deref().expect("validated new_path");
    let stage_id = old
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(FOLDER_CREATE_STAGE_PREFIX));
    if step.kind != MutationStepKind::Rename
        || step.stage_path.is_some()
        || step
            .expected_identity
            .as_deref()
            .is_none_or(|value| value.is_empty())
        || old.parent() != new.parent()
        || stage_id.is_none_or(|id| uuid::Uuid::parse_str(id).is_err())
    {
        return Err(AppError::Security(
            "Folder creation journal has no valid owned sibling staging path; retained for review"
                .to_string(),
        ));
    }
    Ok(())
}

pub(super) fn rollback_folder_create(
    step: &OperationStep,
    state: DiskStepState,
) -> Result<(), AppError> {
    let stage = step.old_path.as_deref().expect("validated staging path");
    let expected = step
        .expected_identity
        .as_deref()
        .expect("validated creation identity");
    let path = match state {
        DiskStepState::AtSource if path_is_absent(stage)? => return Ok(()),
        DiskStepState::AtSource => stage,
        DiskStepState::AtTarget => step.new_path.as_deref().expect("validated target path"),
        _ => {
            return Err(AppError::Validation(
                "Invalid folder creation recovery state".to_string(),
            ));
        }
    };
    let parent = crate::platform::fs::rename::PinnedDirectory::open(
        path.parent().expect("validated creation parent"),
    )?;
    if step
        .source_root_identity
        .as_deref()
        .is_some_and(|expected| expected != parent.identity())
    {
        return Err(AppError::Security(
            "Folder creation recovery parent was replaced".to_string(),
        ));
    }
    let owned = crate::platform::fs::rename::PinnedDirectory::open_for_mutation(path)?;
    if owned.identity() != expected {
        return Err(AppError::Security(
            "Folder creation recovery directory was replaced".to_string(),
        ));
    }
    owned.remove_empty(&parent).map_err(AppError::from)
}

pub(super) fn classify_rename(
    old_path: &Path,
    new_path: &Path,
    stage_path: Option<&Path>,
    expected_identity: Option<&str>,
) -> Result<DiskStepState, AppError> {
    if stage_path.is_some() && expected_identity.is_none() {
        return Ok(DiskStepState::Ambiguous);
    }
    let old_exists = old_path.try_exists()?;
    let new_exists = new_path.try_exists()?;
    let stage_exists = match stage_path {
        Some(path) => path.try_exists()?,
        None => false,
    };
    let old_matches = old_exists
        && expected_identity
            .is_none_or(|expected| filesystem_identity(old_path).as_deref() == Some(expected));
    let new_matches = new_exists
        && expected_identity
            .is_none_or(|expected| filesystem_identity(new_path).as_deref() == Some(expected));
    let stage_matches = stage_exists
        && expected_identity.is_some_and(|expected| {
            stage_path.and_then(filesystem_identity).as_deref() == Some(expected)
        });
    Ok(match (old_exists, new_exists, stage_exists) {
        (true, false, false) if old_matches => DiskStepState::AtSource,
        (false, true, false) if new_matches => DiskStepState::AtTarget,
        (false, false, true) if stage_matches => DiskStepState::AtStage,
        _ => DiskStepState::Ambiguous,
    })
}

pub(super) fn classify_hardlink(
    keeper: &Path,
    target: &Path,
    backup: &Path,
    expected_identity: &str,
    projection_committed: bool,
) -> Result<DiskStepState, AppError> {
    if !keeper.try_exists()? {
        return Ok(DiskStepState::Ambiguous);
    }
    if filesystem_identity(keeper).as_deref() != Some(expected_identity) {
        return Ok(DiskStepState::Ambiguous);
    }
    let target_exists = target.try_exists()?;
    let backup_exists = backup.try_exists()?;
    let target_is_keeper =
        target_exists && filesystem_identity(target).as_deref() == Some(expected_identity);
    Ok(match (target_exists, backup_exists, target_is_keeper) {
        (true, false, false) => DiskStepState::AtSource,
        (false, true, false) => DiskStepState::AtStage,
        (true, true, true) => DiskStepState::AtTarget,
        (true, false, true) if projection_committed => DiskStepState::AtTarget,
        _ => DiskStepState::Ambiguous,
    })
}

pub(super) fn filesystem_identity(path: &Path) -> Option<String> {
    crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(path)
}

pub(super) fn rollback_rename(
    source: &Path,
    destination: &Path,
    expected_identity: Option<&str>,
) -> Result<(), AppError> {
    if let Some(expected_identity) = expected_identity {
        if filesystem_identity(source).as_deref() != Some(expected_identity) {
            return Err(AppError::Io(format!(
                "Recovery source changed before rollback: {}",
                source.display()
            )));
        }
    }
    match std::fs::symlink_metadata(destination) {
        Ok(_) => {
            return Err(AppError::Io(format!(
                "Recovery destination is occupied: {}",
                destination.display()
            )));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(AppError::Io(format!(
                "Could not inspect recovery destination {}: {error}",
                destination.display()
            )));
        }
    }
    rename_no_replace(source, destination).map_err(AppError::from)
}

pub(super) fn rollback_rename_into_pinned_parent(
    source: &Path,
    destination: &Path,
    expected_identity: Option<&str>,
    destination_parent: &crate::platform::fs::rename::PinnedDirectory,
) -> Result<(), AppError> {
    let name = destination
        .file_name()
        .ok_or_else(|| AppError::Validation("Recovery destination has no file name".to_string()))?;
    let requested_parent = destination
        .parent()
        .ok_or_else(|| AppError::Validation("Recovery destination has no parent".to_string()))?;
    let requested_parent = crate::shared::path_key::physical_namespace_path(requested_parent)?;
    let pinned_parent =
        crate::shared::path_key::physical_namespace_path(destination_parent.path())?;
    if requested_parent != pinned_parent {
        return Err(AppError::Security(
            "Recovery destination parent changed after validation".to_string(),
        ));
    }
    let owned = crate::platform::fs::rename::PinnedDirectory::open_for_rename(source)?;
    if expected_identity.is_some_and(|expected| owned.identity() != expected) {
        return Err(AppError::Io(format!(
            "Recovery source changed before rollback: {}",
            source.display()
        )));
    }
    let stable_destination = destination_parent.stable_path().join(name);
    match std::fs::symlink_metadata(&stable_destination) {
        Ok(_) => {
            return Err(AppError::Io(format!(
                "Recovery destination is occupied: {}",
                destination.display()
            )));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    owned
        .rename_into(destination_parent, name)
        .map_err(AppError::from)
}

pub(super) fn rollback_hardlink(target: &Path, backup: &Path) -> Result<(), AppError> {
    let backup_meta = std::fs::symlink_metadata(backup)?;
    if !backup_meta.file_type().is_file() {
        return Err(AppError::Security(format!(
            "Recovery backup is not a regular file: {}",
            backup.display()
        )));
    }
    if target.exists() {
        std::fs::remove_file(target)?;
    }
    crate::platform::fs::rename::rename_no_replace(backup, target)?;
    Ok(())
}

pub(super) fn finalize_committed_step(step: &OperationStep) -> Result<(), AppError> {
    match step.kind {
        MutationStepKind::HardlinkReplace => {
            if let Some(backup) = step.stage_path.as_deref().filter(|path| path.exists()) {
                std::fs::remove_file(backup)?;
            }
        }
        MutationStepKind::Quarantine => {
            if let Some(quarantine) = step.new_path.as_deref().filter(|path| path.exists()) {
                crate::platform::fs::recycle_bin::move_path_to_recycle_bin(quarantine)?;
            }
        }
        MutationStepKind::Rename => {}
    }
    Ok(())
}

pub(super) fn validate_recovery_path(path: &Path, allowed_root: &Path) -> Result<(), AppError> {
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(AppError::Validation(format!(
            "Recovery path must be absolute without parent traversal: {}",
            path.display()
        )));
    }
    let canonical_root = std::fs::canonicalize(allowed_root).map_err(|error| {
        AppError::Validation(format!(
            "Recovery root {} is unavailable: {error}",
            allowed_root.display()
        ))
    })?;
    let existing = nearest_existing_ancestor(path).ok_or_else(|| {
        AppError::Validation(format!(
            "Recovery path has no existing ancestor: {}",
            path.display()
        ))
    })?;
    if std::fs::symlink_metadata(existing)?
        .file_type()
        .is_symlink()
    {
        return Err(AppError::Security(format!(
            "Recovery path traverses a symlink: {}",
            existing.display()
        )));
    }
    let canonical_existing = std::fs::canonicalize(existing)?;
    if !canonical_existing.starts_with(&canonical_root)
        || (std::fs::symlink_metadata(path).is_ok() && canonical_existing == canonical_root)
    {
        return Err(AppError::Security(format!(
            "Recovery path escapes its configured root: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn validate_external_source_path(
    path: &Path,
    allowed_root: &Path,
) -> Result<(), AppError> {
    let path = crate::shared::path_key::physical_namespace_path(path)?;
    let allowed_root = crate::shared::path_key::physical_namespace_path(allowed_root)?;
    if path == allowed_root || !path.starts_with(&allowed_root) {
        return Err(AppError::Security(format!(
            "Recovery path escapes its configured source root: {}",
            path.display()
        )));
    }
    validate_recovery_path(&path, &allowed_root)
}

fn nearest_existing_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors()
        .find(|candidate| std::fs::symlink_metadata(candidate).is_ok())
}
