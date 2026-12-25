use super::is_cancelled;
use super::progress::emit_throttled_progress;
use super::security::{
    map_archive_error, reject_multi_volume_archive, validate_archive_signature,
    validate_entry_path, validate_entry_type, EntryKind, ExtractionBudget, OutputPathRegistry,
};
use super::types::{ArchiveFormat, ExtractionEvent};
use crate::shared::errors::AppError;
use compress_tools::{ArchiveContents, ArchiveIteratorBuilder, ArchivePassword};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use tauri::ipc::Channel;

pub(crate) fn normalize_entry_mode(raw_mode: u32, is_dir_name: bool) -> u32 {
    if (raw_mode & 0o170000) == 0 {
        if is_dir_name {
            0o040755
        } else {
            0o100644
        }
    } else {
        raw_mode
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_to_dir_with_budget(
    archive_path: &Path,
    dest_path: &Path,
    password: Option<&str>,
    format: ArchiveFormat,
    cancel_token: Option<Arc<AtomicBool>>,
    on_progress: Option<&Channel<ExtractionEvent>>,
    budget: &mut ExtractionBudget,
    prefetched_zip_cd: Option<&super::zip_metadata::ZipCentralDirectory>,
) -> Result<usize, AppError> {
    if is_cancelled(&cancel_token) {
        return Err(AppError::Cancelled);
    }
    reject_multi_volume_archive(archive_path)?;
    validate_archive_signature(archive_path, format)?;

    let owned_zip_cd = if format == ArchiveFormat::Zip && prefetched_zip_cd.is_none() {
        Some(super::zip_metadata::read_zip_central_directory(
            archive_path,
            budget.max_entries(),
        )?)
    } else {
        None
    };
    let zip_cd = prefetched_zip_cd.or(owned_zip_cd.as_ref());
    let total_files = zip_cd
        .as_ref()
        .map(|cd| cd.entries.iter().filter(|entry| !entry.is_dir_name).count())
        .unwrap_or(0);

    let file = fs::File::open(archive_path)?;
    let password_supplied = password.is_some();
    let mut builder = ArchiveIteratorBuilder::new(file).mtree_format(false);
    if format == ArchiveFormat::Zip {
        builder = builder.decoder(|bytes| Ok(String::from_utf8_lossy(bytes).into_owned()));
    }
    if let Some(value) = password {
        let password = ArchivePassword::new(value)
            .map_err(|error| map_archive_error(error, password_supplied))?;
        builder = builder.with_password(password);
    }
    let mut iterator = builder
        .build()
        .map_err(|error| map_archive_error(error, password_supplied))?;
    let root = dest_path.canonicalize()?;
    let mut current: Option<OpenEntry> = None;
    let mut files_extracted = 0_usize;
    let mut last_progress = Instant::now();
    let mut last_file_name = String::new();
    let mut output_paths = OutputPathRegistry::default();
    let mut entry_idx = 0_usize;

    for content in iterator.by_ref() {
        if is_cancelled(&cancel_token) {
            return Err(AppError::Cancelled);
        }
        match content {
            ArchiveContents::StartOfEntry(name, stat) => {
                if current.is_some() {
                    return Err(AppError::Io(
                        "Archive started an entry before ending the previous entry".to_string(),
                    ));
                }
                let (name, effective_mode, announced_size) = if let Some(cd) = zip_cd.as_ref() {
                    let cd_entry = cd.entries.get(entry_idx).ok_or_else(|| {
                        AppError::Validation("ZIP archive is corrupt".to_string())
                    })?;
                    entry_idx += 1;
                    let mode = normalize_entry_mode(stat.st_mode as u32, cd_entry.is_dir_name);
                    let size = (stat.st_size.max(0) as u64).max(cd_entry.uncompressed_size);
                    (cd_entry.name.clone(), mode, size)
                } else {
                    let is_dir = name.ends_with('/') || name.ends_with('\\');
                    let mode = normalize_entry_mode(stat.st_mode as u32, is_dir);
                    (name, mode, stat.st_size.max(0) as u64)
                };
                let kind = validate_entry_type(effective_mode, stat.st_nlink.max(0) as u64)?;
                let relative_path = validate_entry_path(Path::new(""), &name, kind)?;
                if kind == EntryKind::File
                    && crate::shared::payload_security::is_ignorable_mod_helper_script(
                        &relative_path,
                    )
                {
                    budget.start_entry(announced_size)?;
                    log::info!("Skipping bundled helper script in mod archive: {name}");
                    current = Some(OpenEntry {
                        name,
                        output_path: root.join(relative_path),
                        file: None,
                        kind,
                        skipped: true,
                    });
                    continue;
                }
                output_paths.register(&relative_path, kind)?;
                let output_path = root.join(relative_path);
                budget.start_entry(announced_size)?;
                let file = match kind {
                    EntryKind::Directory => {
                        fs::create_dir_all(&output_path)?;
                        None
                    }
                    EntryKind::File => {
                        let parent = output_path.parent().ok_or_else(|| {
                            AppError::Security("Archive output has no parent".to_string())
                        })?;
                        fs::create_dir_all(parent)?;
                        let canonical_parent = parent.canonicalize()?;
                        if !canonical_parent.starts_with(&root) {
                            return Err(AppError::Security(
                                "Archive output escaped the extraction root".to_string(),
                            ));
                        }
                        Some(
                            fs::OpenOptions::new()
                                .write(true)
                                .create_new(true)
                                .open(&output_path)?,
                        )
                    }
                };
                current = Some(OpenEntry {
                    name,
                    output_path,
                    file,
                    kind,
                    skipped: false,
                });
            }
            ArchiveContents::DataChunk(chunk) => {
                let entry = current.as_mut().ok_or_else(|| {
                    AppError::Io("Archive produced data outside an entry".to_string())
                })?;
                if entry.kind != EntryKind::File {
                    return Err(AppError::Security(
                        "Archive directory entry contained file data".to_string(),
                    ));
                }
                budget.consume_chunk(chunk.len(), &cancel_token)?;
                if entry.skipped {
                    continue;
                }
                entry
                    .file
                    .as_mut()
                    .ok_or_else(|| AppError::Io("Archive output file was not open".to_string()))?
                    .write_all(&chunk)?;
            }
            ArchiveContents::EndOfEntry => {
                let Some(mut entry) = current.take() else {
                    continue;
                };
                if let Some(file) = entry.file.as_mut() {
                    file.flush()?;
                    files_extracted += 1;
                    last_file_name = entry
                        .output_path
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                        .unwrap_or(entry.name);
                    if let Some(channel) = on_progress {
                        emit_throttled_progress(
                            channel,
                            &mut last_progress,
                            last_file_name.clone(),
                            files_extracted,
                            total_files,
                        );
                    }
                }
            }
            ArchiveContents::Err(error) => {
                return Err(map_archive_error(error, password_supplied));
            }
        }
    }
    iterator
        .close()
        .map_err(|error| map_archive_error(error, password_supplied))?;
    if current.is_some() {
        return Err(AppError::Io(
            "Archive ended before the current entry completed".to_string(),
        ));
    }
    if let Some(cd) = zip_cd.as_ref() {
        if entry_idx != cd.entries.len() {
            return Err(AppError::Validation("ZIP archive is corrupt".to_string()));
        }
    }
    if let Some(channel) = on_progress {
        if files_extracted > 0 {
            let final_total = if total_files > 0 {
                total_files
            } else {
                files_extracted
            };
            emit_throttled_progress(
                channel,
                &mut last_progress,
                last_file_name,
                files_extracted,
                final_total,
            );
        }
    }
    Ok(files_extracted)
}

struct OpenEntry {
    name: String,
    output_path: PathBuf,
    file: Option<fs::File>,
    kind: EntryKind,
    skipped: bool,
}

pub(super) fn unpack_nested_archives(
    dir: &Path,
    current_depth: usize,
    max_depth: usize,
    cancel_token: &Option<Arc<AtomicBool>>,
    password: Option<&str>,
    budget: &mut ExtractionBudget,
) -> Result<usize, AppError> {
    if current_depth >= max_depth {
        let contains_more_archives = walkdir::WalkDir::new(dir)
            .min_depth(1)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .any(|entry| {
                entry.file_type().is_file() && ArchiveFormat::detect(entry.path()).is_some()
            });
        if contains_more_archives {
            return Err(AppError::Validation(format!(
                "nested_archive_depth_limit: nested archive exceeds the {max_depth}-layer extraction limit in {}",
                dir.display()
            )));
        }
        return Ok(0);
    }

    let entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, std::io::Error>>()?;
    let mut total_extracted = 0_usize;
    for entry in entries {
        if is_cancelled(cancel_token) {
            return Err(AppError::Cancelled);
        }
        let path = entry.path();
        if path.is_dir() {
            total_extracted += unpack_nested_archives(
                &path,
                current_depth,
                max_depth,
                cancel_token,
                password,
                budget,
            )?;
            continue;
        }
        let Some(format) = ArchiveFormat::detect(&path) else {
            continue;
        };
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if stem.is_empty() || stem.starts_with('.') {
            return Err(AppError::Security(format!(
                "Unsafe nested archive directory name: {:?}",
                path.file_name().unwrap_or_default()
            )));
        }
        validate_entry_path(Path::new(""), &stem, EntryKind::Directory)?;
        let sub_dest = dir.join(&stem);
        if sub_dest.exists() {
            return Err(AppError::Validation(format!(
                "nested_archive_destination_collision: nested archive '{}' conflicts with existing folder '{}'",
                path.display(),
                sub_dest.display()
            )));
        }
        fs::create_dir_all(&sub_dest)?;
        let extracted = match extract_to_dir_with_budget(
            &path,
            &sub_dest,
            password,
            format,
            cancel_token.clone(),
            None,
            budget,
            None,
        ) {
            Ok(extracted) => extracted,
            Err(error) => {
                fs::remove_dir_all(&sub_dest).ok();
                return Err(error);
            }
        };
        total_extracted += extracted;
        fs::remove_file(&path)?;
        total_extracted += unpack_nested_archives(
            &sub_dest,
            current_depth + 1,
            max_depth,
            cancel_token,
            password,
            budget,
        )?;
    }
    Ok(total_extracted)
}
