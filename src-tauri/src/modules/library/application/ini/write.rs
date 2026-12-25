//! Stale-safe INI save pipeline with recoverable replacement.

use crate::modules::library::application::ini::document::{IniDocument, IniReadMode};
use crate::modules::library::application::ini::encoding::{
    decode_ini_source, encode_ini_text, render_lines, source_fingerprint, LineTerminator,
};
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const BACKUP_GENERATIONS: usize = 3;
static WRITE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct IniBackupEntry {
    pub backup_name: String,
    #[specta(type = f64)]
    pub generation: usize,
    #[specta(type = f64)]
    pub size_bytes: u64,
    #[specta(type = f64)]
    pub modified_unix_ms: u64,
    pub diff_preview: String,
    pub backup_hash: String,
}

fn sibling_with_suffix(file_path: &Path, suffix: &str) -> Result<PathBuf, AppError> {
    let file_name = file_path
        .file_name()
        .ok_or_else(|| AppError::Internal(format!("Invalid file path: {}", file_path.display())))?
        .to_string_lossy();
    Ok(file_path.with_file_name(format!("{file_name}.{suffix}")))
}

fn unique_sibling(file_path: &Path, label: &str) -> Result<PathBuf, AppError> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| AppError::Internal(format!("System clock error: {error}")))?
        .as_nanos();
    let sequence = WRITE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    sibling_with_suffix(
        file_path,
        &format!("{label}.{}.{}.{}", std::process::id(), timestamp, sequence),
    )
}

pub fn backup_path_for(file_path: &Path) -> Result<PathBuf, AppError> {
    sibling_with_suffix(file_path, "bak")
}

/// Appends `suffix` directly to the file's full name (preserving existing extension).
pub fn backup_path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Returns `{stem}.{ext}.emmm-backup`, defaulting missing extensions to `"ini"`.
pub fn emmm_backup_path_for(path: &Path) -> PathBuf {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("ini");
    path.with_extension(format!("{ext}.emmm-backup"))
}

pub fn numbered_backup_path(file_path: &Path, generation: usize) -> Result<PathBuf, AppError> {
    sibling_with_suffix(file_path, &format!("bak.{generation}"))
}

fn staged_evicted_backup_path(file_path: &Path) -> Result<PathBuf, AppError> {
    unique_sibling(file_path, "bak.evicting")
}

struct StagedBackupRotation {
    file_path: PathBuf,
    evicted_oldest: Option<PathBuf>,
    moved_generations: Vec<(PathBuf, PathBuf)>,
}

impl StagedBackupRotation {
    fn begin(file_path: &Path) -> Result<Self, AppError> {
        let mut evicted_oldest = None;
        let mut moved_generations = Vec::new();
        for generation in (1..=BACKUP_GENERATIONS).rev() {
            let source = if generation == 1 {
                backup_path_for(file_path)?
            } else {
                numbered_backup_path(file_path, generation - 1)?
            };
            if !source.exists() {
                continue;
            }

            let target = numbered_backup_path(file_path, generation)?;
            if target.exists() {
                let staged = staged_evicted_backup_path(file_path)?;
                if let Err(error) = fs::rename(&target, &staged) {
                    Self {
                        file_path: file_path.to_path_buf(),
                        evicted_oldest,
                        moved_generations,
                    }
                    .rollback();
                    return Err(error.into());
                }
                evicted_oldest = Some(staged);
            }
            if let Err(error) = fs::rename(&source, &target) {
                Self {
                    file_path: file_path.to_path_buf(),
                    evicted_oldest,
                    moved_generations,
                }
                .rollback();
                return Err(error.into());
            }
            moved_generations.push((source, target));
        }
        Ok(Self {
            file_path: file_path.to_path_buf(),
            evicted_oldest,
            moved_generations,
        })
    }

    fn rollback(self) {
        for (source, target) in self.moved_generations.into_iter().rev() {
            let _ = fs::rename(&target, &source);
        }
        if let Some(staged) = self.evicted_oldest {
            if let Ok(oldest_target) = numbered_backup_path(&self.file_path, BACKUP_GENERATIONS) {
                let _ = fs::rename(&staged, oldest_target);
            }
        }
    }

    fn commit(self) {
        if let Some(staged) = self.evicted_oldest {
            if let Err(error) = fs::remove_file(&staged) {
                log::warn!(
                    "Failed to remove evicted INI backup {}: {error}",
                    staged.display()
                );
            }
        }
    }
}

fn open_save_file(path: &Path, create_new: bool) -> std::io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(create_new);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
            FILE_SHARE_READ,
        };
        options
            .access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() || fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "INI save requires a regular non-linked file",
        ));
    }
    #[cfg(not(windows))]
    file.try_lock()?;
    Ok(file)
}

fn rename_save_file(
    file: &File,
    source: &Path,
    target: &Path,
    parent: &crate::platform::fs::rename::PinnedDirectory,
) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let _ = source;
        crate::platform::fs::rename::rename_handle_into(
            file,
            parent,
            target.file_name().ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid INI destination")
            })?,
        )
    }
    #[cfg(not(windows))]
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let expected = file.metadata()?;
            let actual = fs::symlink_metadata(source)?;
            if (expected.dev(), expected.ino()) != (actual.dev(), actual.ino()) {
                return Err(std::io::Error::other(
                    "INI source ownership changed during save",
                ));
            }
        }
        crate::platform::fs::rename::rename_no_replace_into(
            source,
            parent,
            target.file_name().ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid INI destination")
            })?,
        )
    }
}

fn validate_updates(
    document: &IniDocument,
    line_updates: &[(usize, String)],
) -> Result<(), AppError> {
    let mut seen_indices = HashSet::new();
    for (line_idx, new_line) in line_updates {
        if *line_idx >= document.raw_lines.len() {
            return Err(AppError::Validation(format!(
                "Line index out of bounds: {line_idx} (max {})",
                document.raw_lines.len().saturating_sub(1)
            )));
        }
        if !seen_indices.insert(*line_idx) {
            return Err(AppError::Validation(format!(
                "Duplicate update for INI line {line_idx}"
            )));
        }
        if new_line.contains(['\r', '\n']) {
            return Err(AppError::Validation(format!(
                "INI line {line_idx} must not contain a newline"
            )));
        }
    }
    Ok(())
}

fn restore_after_failed_commit(
    target: &Path,
    recovery: &Path,
    temp: &Path,
    commit_error: std::io::Error,
    source_file: &File,
    parent: &crate::platform::fs::rename::PinnedDirectory,
) -> Result<(), AppError> {
    match rename_save_file(source_file, recovery, target, parent) {
        Ok(()) => {
            if let Err(cleanup_error) = fs::remove_file(temp) {
                log::warn!(
                    "Failed to remove rejected INI temp {}: {cleanup_error}",
                    temp.display()
                );
            }
            Err(crate::platform::fs::retry::map_file_error(
                target,
                "commit INI (original restored)",
                commit_error,
            ))
        }
        Err(restore_error) => Err(AppError::Io(format!(
            "INI commit failed ({commit_error}); automatic restore also failed ({restore_error}). Recovery file: {}",
            recovery.display()
        ))),
    }
}

fn finish_ini_commit(
    source_file: &File,
    temp_file: File,
    target: &Path,
    backup: &Path,
    temp: &Path,
    parent: &crate::platform::fs::rename::PinnedDirectory,
    backup_validation: std::io::Result<()>,
) -> Result<(), AppError> {
    if let Err(error) = backup_validation {
        drop(temp_file);
        return restore_after_failed_commit(target, backup, temp, error, source_file, parent);
    }
    if let Err(error) = rename_save_file(&temp_file, temp, target, parent) {
        drop(temp_file);
        return restore_after_failed_commit(target, backup, temp, error, source_file, parent);
    }
    Ok(())
}

fn commit_ini_bytes(
    parent: &crate::platform::fs::rename::PinnedDirectory,
    file_path: &Path,
    current_bytes: &[u8],
    current_hash: &str,
    output: &[u8],
) -> Result<(), AppError> {
    if output == current_bytes {
        return Ok(());
    }
    if output.is_empty() && !current_bytes.is_empty() {
        return Err(AppError::Validation(
            "Refusing to overwrite a non-empty INI file with empty content".to_string(),
        ));
    }

    let mut source_file = open_save_file(file_path, false).map_err(|error| {
        crate::platform::fs::retry::map_file_error(file_path, "acquire INI save ownership", error)
    })?;
    let mut protected_bytes = Vec::new();
    source_file
        .read_to_end(&mut protected_bytes)
        .map_err(|error| {
            crate::platform::fs::retry::map_file_error(file_path, "read protected INI", error)
        })?;
    if protected_bytes != current_bytes {
        return Err(AppError::Validation(
            "INI changed before save ownership could be acquired; reload it before saving"
                .to_string(),
        ));
    }

    let temp_path = unique_sibling(file_path, "tmp")?;
    let mut temp_file = open_save_file(&temp_path, true)?;
    temp_file.write_all(output)?;
    temp_file.sync_all()?;

    let rotation = StagedBackupRotation::begin(file_path)?;
    let backup_path = backup_path_for(file_path)?;
    source_file.sync_all()?;
    if let Err(error) = rename_save_file(&source_file, file_path, &backup_path, parent) {
        drop(temp_file);
        rotation.rollback();
        if let Err(cleanup_error) = fs::remove_file(&temp_path) {
            log::warn!(
                "Failed to remove rejected INI temp {}: {cleanup_error}",
                temp_path.display()
            );
        }
        return Err(crate::platform::fs::retry::map_file_error(
            file_path,
            "retain INI backup",
            error,
        ));
    }
    rotation.commit();

    // Retain the original inode as the backup, including writes through old
    // handles on platforms where file locks are advisory.
    let validation = fs::read(&backup_path).and_then(|bytes| {
        if source_fingerprint(&bytes) == current_hash {
            Ok(())
        } else {
            Err(std::io::Error::other(
                "INI changed during save; concurrent bytes preserved",
            ))
        }
    });
    finish_ini_commit(
        &source_file,
        temp_file,
        file_path,
        &backup_path,
        &temp_path,
        parent,
        validation,
    )
}

/// Save full transformed lines/terminators through the stale-safe, backup-rotating INI commit pipeline.
pub fn save_ini_with_transformed_lines(
    document: &IniDocument,
    expected_source_hash: &str,
    lines: &[String],
    terminators: &[LineTerminator],
) -> Result<(), AppError> {
    if document.mode == IniReadMode::RawFallback {
        return Err(AppError::Validation(
            "Cannot save INI while parser is in raw fallback mode".to_string(),
        ));
    }
    if lines.iter().any(|line| line.contains(['\r', '\n'])) {
        return Err(AppError::Validation(
            "INI lines must not contain embedded newlines".to_string(),
        ));
    }
    let text = render_lines(lines, terminators)?;
    let output = encode_ini_text(&text, document.encoding, document.had_bom)?;

    let parent_path = document
        .file_path
        .parent()
        .ok_or_else(|| AppError::Validation("INI has no parent directory".to_string()))?;
    let parent = crate::platform::fs::rename::PinnedDirectory::open(parent_path)?;
    let file_path = parent.stable_path().join(
        document
            .file_path
            .file_name()
            .ok_or_else(|| AppError::Validation("INI has no filename".to_string()))?,
    );
    let current_bytes = fs::read(&file_path).map_err(|error| {
        crate::platform::fs::retry::map_file_error(&file_path, "read INI before save", error)
    })?;
    let current_hash = source_fingerprint(&current_bytes);
    if current_hash != expected_source_hash || current_hash != document.source_hash {
        return Err(AppError::Validation(
            "INI changed on disk after it was opened; reload it before saving".to_string(),
        ));
    }

    commit_ini_bytes(&parent, &file_path, &current_bytes, &current_hash, &output)
}

pub fn save_ini_with_updates(
    document: &IniDocument,
    expected_source_hash: &str,
    line_updates: &[(usize, String)],
) -> Result<(), AppError> {
    if document.mode == IniReadMode::RawFallback {
        return Err(AppError::Validation(
            "Cannot save INI while parser is in raw fallback mode".to_string(),
        ));
    }
    validate_updates(document, line_updates)?;
    if line_updates.is_empty() {
        return Ok(());
    }

    let mut lines = document.raw_lines.clone();
    for (line_idx, new_line) in line_updates {
        lines[*line_idx] = new_line.clone();
    }
    save_ini_with_transformed_lines(
        document,
        expected_source_hash,
        &lines,
        &document.line_terminators,
    )
}

fn format_compact_diff(live_text: &str, backup_text: &str) -> String {
    let live_lines: Vec<&str> = live_text.lines().collect();
    let backup_lines: Vec<&str> = backup_text.lines().collect();
    let live_set: HashSet<&str> = live_lines.iter().copied().collect();
    let backup_set: HashSet<&str> = backup_lines.iter().copied().collect();

    let mut lines = Vec::new();
    for line in &live_lines {
        if !backup_set.contains(line) {
            lines.push(format!("- {line}"));
        }
    }
    for line in &backup_lines {
        if !live_set.contains(line) {
            lines.push(format!("+ {line}"));
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    const MAX_DIFF_LINES: usize = 24;
    if lines.len() > MAX_DIFF_LINES {
        lines.truncate(MAX_DIFF_LINES);
        lines.push("...".to_string());
    }
    lines.join("\n")
}

/// List existing rotating `.bak` / `.bak.1..3` backups for `file_path` alongside compact diffs.
pub fn list_ini_backups_for_file(file_path: &Path) -> Result<Vec<IniBackupEntry>, AppError> {
    let live_bytes = fs::read(file_path).map_err(|error| {
        crate::platform::fs::retry::map_file_error(file_path, "read live INI for backups", error)
    })?;
    let live_text = decode_ini_source(&live_bytes).text;

    let mut entries = Vec::new();
    for generation in 0..=BACKUP_GENERATIONS {
        let backup_path = if generation == 0 {
            backup_path_for(file_path)?
        } else {
            numbered_backup_path(file_path, generation)?
        };
        let Ok(meta) = fs::symlink_metadata(&backup_path) else {
            continue;
        };
        if !meta.is_file() || meta.file_type().is_symlink() {
            continue;
        }
        let Ok(backup_bytes) = fs::read(&backup_path) else {
            continue;
        };
        let backup_text = decode_ini_source(&backup_bytes).text;
        let modified_unix_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let backup_name = backup_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("backup.{generation}"));

        entries.push(IniBackupEntry {
            backup_name,
            generation,
            size_bytes: meta.len(),
            modified_unix_ms,
            diff_preview: format_compact_diff(&live_text, &backup_text),
            backup_hash: source_fingerprint(&backup_bytes),
        });
    }
    Ok(entries)
}

/// Atomically restore `.bak` (`generation = 0`) or `.bak.N` onto `file_path`, rotating live bytes into `.bak`.
pub fn restore_ini_backup_file(
    file_path: &Path,
    generation: usize,
    expected_live_hash: Option<&str>,
) -> Result<(), AppError> {
    if generation > BACKUP_GENERATIONS {
        return Err(AppError::Validation(format!(
            "Unsupported INI backup generation: {generation}"
        )));
    }
    let parent_path = file_path
        .parent()
        .ok_or_else(|| AppError::Validation("INI has no parent directory".to_string()))?;
    let parent = crate::platform::fs::rename::PinnedDirectory::open(parent_path)?;
    let pinned_target = parent.stable_path().join(
        file_path
            .file_name()
            .ok_or_else(|| AppError::Validation("INI has no filename".to_string()))?,
    );
    let backup_path = if generation == 0 {
        backup_path_for(&pinned_target)?
    } else {
        numbered_backup_path(&pinned_target, generation)?
    };
    let backup_meta = fs::symlink_metadata(&backup_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound(format!("INI backup not found: {}", backup_path.display()))
        } else {
            AppError::Io(error.to_string())
        }
    })?;
    if !backup_meta.is_file() || backup_meta.file_type().is_symlink() {
        return Err(AppError::Validation(
            "INI backup must be a regular file".to_string(),
        ));
    }
    let backup_bytes = fs::read(&backup_path)?;
    let current_bytes = fs::read(&pinned_target).map_err(|error| {
        crate::platform::fs::retry::map_file_error(
            &pinned_target,
            "read live INI before restore",
            error,
        )
    })?;
    let current_hash = source_fingerprint(&current_bytes);
    if let Some(expected) = expected_live_hash {
        if current_hash != expected {
            return Err(AppError::Validation(
                "INI changed on disk after it was opened; reload it before restoring backup"
                    .to_string(),
            ));
        }
    }
    commit_ini_bytes(
        &parent,
        &pinned_target,
        &current_bytes,
        &current_hash,
        &backup_bytes,
    )
}

pub fn orig_backup_path_for(file_path: &Path) -> Result<PathBuf, AppError> {
    sibling_with_suffix(file_path, "emmm.orig")
}

/// Preserve the untouched original INI once at `<file>.emmm.orig` before EMMM edits it.
/// Never overwrites an existing `.emmm.orig` and refuses symlinked targets/backups.
pub fn ensure_orig_backup_for_file(file_path: &Path) -> Result<bool, AppError> {
    let orig_path = orig_backup_path_for(file_path)?;
    match fs::symlink_metadata(&orig_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(AppError::Security(format!(
                    "Original INI backup path must be a regular non-linked file: {}",
                    orig_path.display()
                )));
            }
            return Ok(false);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let live_meta = fs::symlink_metadata(file_path)?;
    if live_meta.file_type().is_symlink() || !live_meta.is_file() {
        return Err(AppError::Security(format!(
            "Cannot create original backup for non-regular or symlinked INI: {}",
            file_path.display()
        )));
    }
    let live_bytes = fs::read(file_path)?;
    crate::platform::fs::atomic_file::atomic_write(&orig_path, &live_bytes)?;
    Ok(true)
}

/// Returns true when `<file>.emmm.orig` exists and differs from the current live file bytes.
pub fn has_pending_orig_diff(file_path: &Path) -> bool {
    let Ok(orig_path) = orig_backup_path_for(file_path) else {
        return false;
    };
    let Ok(orig_meta) = fs::symlink_metadata(&orig_path) else {
        return false;
    };
    if orig_meta.file_type().is_symlink() || !orig_meta.is_file() {
        return false;
    }
    let Ok(orig_bytes) = fs::read(&orig_path) else {
        return false;
    };
    let Ok(live_bytes) = fs::read(file_path) else {
        return false;
    };
    orig_bytes != live_bytes
}

/// Atomically restore `<file>.emmm.orig` onto `file_path` (keeping the replaced live file in `.bak`).
pub fn restore_orig_backup_for_file(file_path: &Path) -> Result<bool, AppError> {
    let parent_path = file_path
        .parent()
        .ok_or_else(|| AppError::Validation("INI has no parent directory".to_string()))?;
    let parent = crate::platform::fs::rename::PinnedDirectory::open(parent_path)?;
    let pinned_target = parent.stable_path().join(
        file_path
            .file_name()
            .ok_or_else(|| AppError::Validation("INI has no filename".to_string()))?,
    );
    let orig_path = orig_backup_path_for(&pinned_target)?;
    let orig_meta = match fs::symlink_metadata(&orig_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if orig_meta.file_type().is_symlink() || !orig_meta.is_file() {
        return Err(AppError::Security(format!(
            "Original INI backup path must be a regular non-linked file: {}",
            orig_path.display()
        )));
    }
    let orig_bytes = fs::read(&orig_path)?;
    let current_bytes = fs::read(&pinned_target).map_err(|error| {
        crate::platform::fs::retry::map_file_error(
            &pinned_target,
            "read live INI before restoring original",
            error,
        )
    })?;
    if orig_bytes == current_bytes {
        return Ok(false);
    }
    let current_hash = source_fingerprint(&current_bytes);
    commit_ini_bytes(
        &parent,
        &pinned_target,
        &current_bytes,
        &current_hash,
        &orig_bytes,
    )?;
    Ok(true)
}

#[cfg(test)]
#[path = "tests/write_tests.rs"]
mod tests;
