use crate::shared::errors::ScannerError;
use std::fs;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug)]
pub(in crate::modules::duplicates::application::dedup) struct PreparedHardlinkReplacement {
    pub keeper: std::path::PathBuf,
    pub target: std::path::PathBuf,
    pub backup: std::path::PathBuf,
    pub keeper_identity: String,
    pub sequence: u32,
}

impl PreparedHardlinkReplacement {
    pub fn journal_step(&self) -> crate::modules::mutation::journal::PlannedStep {
        crate::modules::mutation::journal::PlannedStep::hardlink_replace(
            self.sequence,
            self.keeper.clone(),
            self.target.clone(),
            self.backup.clone(),
            self.keeper_identity.clone(),
        )
    }

    pub fn execute(&self) -> Result<(), ScannerError> {
        replace_file_with_hardlink_at(&self.keeper, &self.target, &self.backup)
    }

    pub fn finalize(&self) -> Result<(), ScannerError> {
        if !self.backup.exists() {
            return Ok(());
        }
        crate::platform::fs::recycle_bin::move_path_to_recycle_bin(&self.backup)
            .map_err(|error| ScannerError::Io(error.to_string()))
    }

    pub fn rollback(&self) -> Result<(), ScannerError> {
        if !self.backup.exists() {
            return Ok(());
        }
        if self.target.exists() {
            fs::remove_file(&self.target).map_err(|error| ScannerError::Io(error.to_string()))?;
        }
        crate::platform::fs::rename::rename_no_replace(&self.backup, &self.target)
            .map_err(|error| ScannerError::Io(error.to_string()))
    }
}

fn iter_verified_hardlink_pairs(
    keep_folder: &str,
    target_folder: &str,
) -> Result<Vec<(std::path::PathBuf, std::path::PathBuf)>, ScannerError> {
    let keep_path = Path::new(keep_folder);
    let target_path = Path::new(target_folder);
    if !keep_path.exists() || !target_path.exists() {
        return Err(ScannerError::Validation(
            "One or both folders do not exist for hardlinking".to_string(),
        ));
    }

    let mut pairs = Vec::new();
    let entries = walkdir::WalkDir::new(target_path)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || !entry.file_type().is_dir()
                || !entry.file_name().to_string_lossy().starts_with('.')
        });
    for entry in entries {
        let entry = entry.map_err(|error| {
            ScannerError::Io(format!(
                "failed to inspect hardlink target '{}': {error}",
                target_path.display()
            ))
        })?;
        if !entry.file_type().is_file()
            || super::super::snapshot::is_ignored_file_name(entry.file_name())
        {
            continue;
        }
        let relative_path = entry
            .path()
            .strip_prefix(target_path)
            .map_err(|error| ScannerError::Io(error.to_string()))?;
        let keeper = keep_path.join(relative_path);
        if !keeper.is_file() {
            continue;
        }
        let target_size = entry
            .metadata()
            .map_err(|error| ScannerError::Io(error.to_string()))?
            .len();
        if fs::metadata(&keeper)?.len() != target_size
            || super::super::hashing::full_blake3_hash(&keeper)?
                != super::super::hashing::full_blake3_hash(entry.path())?
        {
            return Err(ScannerError::Validation(format!(
                "File changed after duplicate verification: {}",
                entry.path().display()
            )));
        }
        pairs.push((keeper, entry.path().to_path_buf()));
    }
    Ok(pairs)
}

pub(super) fn prepare_hardlinks(
    keep_folder: &str,
    target_folder: &str,
    next_sequence: &mut u32,
) -> Result<Vec<PreparedHardlinkReplacement>, ScannerError> {
    let mut replacements = Vec::new();
    for (keeper, target) in iter_verified_hardlink_pairs(keep_folder, target_folder)? {
        let keeper_identity = crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(&keeper)
            .ok_or_else(|| ScannerError::Io(format!("Unable to read file identity: {}", keeper.display())))?;
        let target_identity = crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(&target)
            .ok_or_else(|| ScannerError::Io(format!("Unable to read file identity: {}", target.display())))?;
        if super::super::volume_prefix(&keeper_identity)
            != super::super::volume_prefix(&target_identity)
        {
            return Err(ScannerError::Validation(
                "Hardlinks require both folders to be on the same volume".to_string(),
            ));
        }
        if keeper_identity == target_identity {
            continue;
        }
        let backup = backup_path(&target)?;
        replacements.push(PreparedHardlinkReplacement {
            keeper,
            target,
            backup,
            keeper_identity,
            sequence: *next_sequence,
        });
        *next_sequence += 1;
    }
    Ok(replacements)
}

pub(super) fn apply_hardlinks(keep_folder: &str, target_folder: &str) -> Result<(), ScannerError> {
    let mut success_count = 0;
    for (source_file, target_file) in iter_verified_hardlink_pairs(keep_folder, target_folder)? {
        replace_file_with_hardlink(&source_file, &target_file)?;
        success_count += 1;
    }

    log::info!("Created {success_count} hardlinks from {keep_folder} to {target_folder}");
    Ok(())
}

pub(super) fn replace_file_with_hardlink(source: &Path, target: &Path) -> Result<(), ScannerError> {
    replace_file_with_hardlink_using(source, target, |source, target| {
        fs::hard_link(source, target)
    })
}

fn stage_and_hardlink<F>(
    source: &Path,
    target: &Path,
    backup: &Path,
    create_hardlink: F,
) -> Result<(), ScannerError>
where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    fs::rename(target, backup).map_err(|error| {
        ScannerError::Io(format!(
            "failed to stage '{}' for hardlink replacement: {error}",
            target.display()
        ))
    })?;
    if let Err(link_error) = create_hardlink(source, target) {
        return match fs::rename(backup, target) {
            Ok(()) => Err(ScannerError::Io(format!(
                "failed to create hardlink '{}' -> '{}': {link_error}",
                source.display(),
                target.display()
            ))),
            Err(rollback_error) => Err(ScannerError::Io(format!(
                "failed to create hardlink '{}' -> '{}': {link_error}; original file rollback failed: {rollback_error}; preserved backup: {}",
                source.display(),
                target.display(),
                backup.display()
            ))),
        };
    }
    Ok(())
}

fn replace_file_with_hardlink_at(
    source: &Path,
    target: &Path,
    backup: &Path,
) -> Result<(), ScannerError> {
    stage_and_hardlink(source, target, backup, |s, t| fs::hard_link(s, t))
}

pub(in crate::modules::duplicates::application::dedup) fn backup_path(
    target: &Path,
) -> Result<std::path::PathBuf, ScannerError> {
    let parent = target.parent().ok_or_else(|| {
        ScannerError::Io(format!(
            "hardlink target has no parent: {}",
            target.display()
        ))
    })?;
    let file_name = target.file_name().ok_or_else(|| {
        ScannerError::Io(format!(
            "hardlink target has no file name: {}",
            target.display()
        ))
    })?;
    Ok(parent.join(format!(
        ".{}.emmm-hardlink-{}",
        file_name.to_string_lossy(),
        Uuid::new_v4().as_simple()
    )))
}

pub(crate) fn replace_file_with_hardlink_using<F>(
    source: &Path,
    target: &Path,
    create_hardlink: F,
) -> Result<(), ScannerError>
where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    let backup = backup_path(target)?;
    stage_and_hardlink(source, target, &backup, create_hardlink)?;

    if let Err(recycle_error) = crate::platform::fs::recycle_bin::move_path_to_recycle_bin(&backup)
    {
        let rollback_result = fs::remove_file(target).and_then(|_| fs::rename(&backup, target));
        return match rollback_result {
            Ok(()) => Err(ScannerError::Io(format!(
                "failed to move replaced file to the Recycle Bin: {recycle_error}"
            ))),
            Err(rollback_error) => Err(ScannerError::Io(format!(
                "failed to move replaced file to the Recycle Bin: {recycle_error}; hardlink rollback failed: {rollback_error}; preserved backup: {}",
                backup.display()
            ))),
        };
    }

    Ok(())
}
