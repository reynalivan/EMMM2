//! Streaming `EMCS1` / `EMCS2` cold-storage archive format backed by `flate2` gzip + `blake3`.
//!
//! `EMCS2` skips re-compressing already-compressed media/archive formats (`method = 0`)
//! and supports `Fast` vs `Max` gzip presets while keeping `EMCS1` read compatibility.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::modules::duplicates::domain::cold_storage::ColdCompressionPreset;
use crate::platform::fs::file_utils::is_reparse_or_symlink;
use crate::shared::errors::AppError;

pub const COLD_DIR_NAME: &str = ".emmm-cold";
pub const ARCHIVE_EXT: &str = "emcs";
const MAGIC_V1: &[u8; 8] = b"EMCS1\0\0\0";
const MAGIC_V2: &[u8; 8] = b"EMCS2\0\0\0";
const MAGIC_V3: &[u8; 8] = b"EMCS3\0\0\0";
const METHOD_STORE: u8 = 0;
const METHOD_GZIP: u8 = 1;
const METHOD_ZSTD_ZIP: u8 = 2;
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 50_000;
const MAX_UNCOMPRESSED_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const IO_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColdArchiveEntry {
    pub rel_path: String,
    pub size: u64,
    pub blake3: String,
    #[serde(default)]
    pub method: u8,
    #[serde(default)]
    pub stored_size: u64,
}

fn should_store_uncompressed(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
        || lower.ends_with(".zip")
        || lower.ends_with(".7z")
        || lower.ends_with(".rar")
        || lower.ends_with(".gz")
        || lower.ends_with(".mp4")
        || lower.ends_with(".webm")
}

#[derive(Debug, Clone)]
pub struct WrittenArchive {
    pub original_bytes: u64,
    pub compressed_bytes: u64,
    pub file_count: u32,
    pub archive_blake3: String,
}

pub fn cold_storage_dir(mods_root: &Path) -> PathBuf {
    mods_root.join(COLD_DIR_NAME)
}

pub fn archive_filename_for_rel(rel_path: &str) -> String {
    let normalized = rel_path.replace('\\', "/").to_ascii_lowercase();
    let hash = blake3::hash(normalized.as_bytes()).to_hex();
    format!("{}.{ARCHIVE_EXT}", &hash[..24])
}

/// Validates that an archive entry path is strictly relative with no traversal components.
pub fn validate_relative_entry_path(raw: &str) -> Result<PathBuf, AppError> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(AppError::Security(
            "Cold archive contains an empty or NUL path entry".to_string(),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(AppError::Security(format!(
            "Cold archive contains an absolute path entry: {raw}"
        )));
    }
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(segment) => clean.push(segment),
            Component::CurDir => continue,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(AppError::Security(format!(
                    "Cold archive path traversal blocked: {raw}"
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(AppError::Security(format!(
            "Cold archive resolved to empty path: {raw}"
        )));
    }
    Ok(clean)
}

struct CountingWriter<W> {
    inner: W,
    written: u64,
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.written = self.written.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct HashingWriter<W> {
    inner: W,
    hasher: blake3::Hasher,
    written: u64,
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.written = self.written.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct HashingReader<R> {
    inner: R,
    hasher: blake3::Hasher,
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

fn verify_expected_archive_hash(
    reader: &mut io::BufReader<HashingReader<File>>,
    expected_archive_blake3: Option<&str>,
) -> Result<(), AppError> {
    let Some(expected) = expected_archive_blake3 else {
        return Ok(());
    };
    io::copy(reader, &mut io::sink())?;
    let actual = reader.get_ref().hasher.finalize().to_hex().to_string();
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(AppError::Validation(
            "Cold archive integrity check failed (BLAKE3 mismatch)".to_string(),
        ));
    }
    Ok(())
}

fn hash_file_blake3(path: &Path) -> Result<(u64, String), AppError> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0_u8; IO_BUFFER_BYTES];
    let mut total = 0_u64;
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        total = total.saturating_add(read as u64);
    }
    Ok((total, hasher.finalize().to_hex().to_string()))
}

/// Compresses `source_dir` into `dest_part_path` using `EMCS2`, rejecting symlinks.
/// Callers must atomically rename `dest_part_path` to the final `.emcs` path.
pub fn compress_dir_to_part(
    source_dir: &Path,
    dest_part_path: &Path,
) -> Result<WrittenArchive, AppError> {
    compress_dir_to_part_with_preset(source_dir, dest_part_path, ColdCompressionPreset::Fast)
}

fn collect_archive_files(
    source_dir: &Path,
    compressed_method: u8,
) -> Result<(Vec<(PathBuf, ColdArchiveEntry)>, u64), AppError> {
    collect_archive_files_with_limits(
        source_dir,
        compressed_method,
        MAX_ENTRIES,
        MAX_UNCOMPRESSED_BYTES,
    )
}

fn collect_archive_files_with_limits(
    source_dir: &Path,
    compressed_method: u8,
    max_entries: usize,
    max_uncompressed_bytes: u64,
) -> Result<(Vec<(PathBuf, ColdArchiveEntry)>, u64), AppError> {
    let mut files: Vec<(PathBuf, ColdArchiveEntry)> = Vec::new();
    let mut original_bytes = 0_u64;

    for entry in WalkDir::new(source_dir).follow_links(false) {
        let entry = entry.map_err(|err| AppError::Io(err.to_string()))?;
        let meta =
            fs::symlink_metadata(entry.path()).map_err(|err| AppError::Io(err.to_string()))?;
        if is_reparse_or_symlink(&meta) {
            return Err(AppError::Security(format!(
                "Cannot archive mod containing symlink or reparse point: {}",
                entry.path().display()
            )));
        }
        if !meta.is_file() {
            continue;
        }
        if files.len() >= max_entries {
            return Err(AppError::Security(format!(
                "Cold archive exceeds maximum entry limit ({max_entries})"
            )));
        }
        let abs = entry.path().to_path_buf();
        let rel = abs
            .strip_prefix(source_dir)
            .map_err(|_| AppError::Security("Path escaped source directory".to_string()))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        validate_relative_entry_path(&rel_str)?;
        let projected_bytes = original_bytes.checked_add(meta.len()).ok_or_else(|| {
            AppError::Security("Cold archive uncompressed size overflow".to_string())
        })?;
        if projected_bytes > max_uncompressed_bytes {
            return Err(AppError::Security(
                "Cold archive exceeds maximum uncompressed byte limit".to_string(),
            ));
        }
        let (size, blake3) = hash_file_blake3(&abs)?;
        original_bytes = original_bytes.checked_add(size).ok_or_else(|| {
            AppError::Security("Cold archive uncompressed size overflow".to_string())
        })?;
        if original_bytes > max_uncompressed_bytes {
            return Err(AppError::Security(
                "Cold archive exceeds maximum uncompressed byte limit".to_string(),
            ));
        }
        let method = if should_store_uncompressed(&rel_str) {
            METHOD_STORE
        } else {
            compressed_method
        };
        files.push((
            abs,
            ColdArchiveEntry {
                rel_path: rel_str,
                size,
                blake3,
                method,
                stored_size: 0,
            },
        ));
    }

    if files.is_empty() {
        return Err(AppError::Validation(
            "Cannot archive an empty mod folder".to_string(),
        ));
    }
    files.sort_by(|a, b| a.1.rel_path.cmp(&b.1.rel_path));
    Ok((files, original_bytes))
}

/// Compresses `source_dir` into `dest_part_path` using `EMCS2` with an explicit preset.
pub fn compress_dir_to_part_with_preset(
    source_dir: &Path,
    dest_part_path: &Path,
    preset: ColdCompressionPreset,
) -> Result<WrittenArchive, AppError> {
    if !source_dir.is_dir() {
        return Err(AppError::Validation(format!(
            "Cold storage source is not a directory: {}",
            source_dir.display()
        )));
    }
    if let Some(parent) = dest_part_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let compression = match preset {
        ColdCompressionPreset::Fast => Compression::fast(),
        ColdCompressionPreset::Max => Compression::best(),
        ColdCompressionPreset::Zstd => {
            return compress_dir_to_emcs3_zstd(source_dir, dest_part_path)
        }
    };

    let (mut files, original_bytes) = collect_archive_files(source_dir, METHOD_GZIP)?;

    let payload_temp = dest_part_path.with_extension("emcs.payload.tmp");
    let write_res = (|| -> Result<(u64, String), AppError> {
        let mut payload_writer = io::BufWriter::new(File::create(&payload_temp)?);
        for (abs, entry) in &mut files {
            let mut src = File::open(abs)?;
            if entry.method == METHOD_STORE {
                let copied = io::copy(&mut src, &mut payload_writer)?;
                if copied != entry.size {
                    return Err(AppError::Io(format!(
                        "File changed while archiving: {}",
                        entry.rel_path
                    )));
                }
                entry.stored_size = copied;
            } else {
                let mut counting = CountingWriter {
                    inner: &mut payload_writer,
                    written: 0,
                };
                let mut encoder = GzEncoder::new(&mut counting, compression);
                if io::copy(&mut src, &mut encoder)? != entry.size {
                    return Err(AppError::Io(format!(
                        "File changed while archiving: {}",
                        entry.rel_path
                    )));
                }
                encoder.finish()?;
                entry.stored_size = counting.written;
            }
        }
        payload_writer.flush()?;
        drop(payload_writer);

        let manifest: Vec<&ColdArchiveEntry> = files.iter().map(|(_, m)| m).collect();
        let manifest_bytes = serde_json::to_vec(&manifest)
            .map_err(|err| AppError::Internal(format!("Failed to encode cold manifest: {err}")))?;
        if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(AppError::Validation(
                "Mod manifest exceeds cold storage limit".to_string(),
            ));
        }

        let out_file = File::create(dest_part_path)?;
        let mut writer = io::BufWriter::new(HashingWriter {
            inner: out_file,
            hasher: blake3::Hasher::new(),
            written: 0,
        });
        writer.write_all(MAGIC_V2)?;
        writer.write_all(&(manifest_bytes.len() as u64).to_le_bytes())?;
        writer.write_all(&manifest_bytes)?;
        let mut payload_reader = io::BufReader::new(File::open(&payload_temp)?);
        io::copy(&mut payload_reader, &mut writer)?;
        let inner = writer
            .into_inner()
            .map_err(|err| AppError::Io(err.into_error().to_string()))?;
        Ok((inner.written, inner.hasher.finalize().to_hex().to_string()))
    })();

    let _ = fs::remove_file(&payload_temp);
    let (compressed_bytes, archive_blake3) = match write_res {
        Ok(meta) => meta,
        Err(err) => {
            let _ = fs::remove_file(dest_part_path);
            return Err(err);
        }
    };

    Ok(WrittenArchive {
        original_bytes,
        compressed_bytes,
        file_count: files.len() as u32,
        archive_blake3,
    })
}

/// Writes an `EMCS3` archive storing a Zstd-compressed zip payload after the verified manifest.
fn compress_dir_to_emcs3_zstd(
    source_dir: &Path,
    dest_part_path: &Path,
) -> Result<WrittenArchive, AppError> {
    use zip::write::SimpleFileOptions;

    let (files, original_bytes) = collect_archive_files(source_dir, METHOD_ZSTD_ZIP)?;

    let manifest: Vec<&ColdArchiveEntry> = files.iter().map(|(_, m)| m).collect();
    let manifest_bytes = serde_json::to_vec(&manifest)
        .map_err(|err| AppError::Internal(format!("Failed to encode cold manifest: {err}")))?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(AppError::Validation(
            "Mod manifest exceeds cold storage limit".to_string(),
        ));
    }

    let zip_temp = dest_part_path.with_extension("emcs.zstd.tmp");
    let write_res = (|| -> Result<(u64, String), AppError> {
        let zip_file = File::create(&zip_temp)?;
        let mut zip_writer = zip::ZipWriter::new(zip_file);
        for (abs, entry) in &files {
            let method = if entry.method == METHOD_STORE {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Zstd
            };
            let opts = SimpleFileOptions::default().compression_method(method);
            zip_writer
                .start_file(&entry.rel_path, opts)
                .map_err(|err| AppError::Io(err.to_string()))?;
            let mut src = File::open(abs)?;
            if io::copy(&mut src, &mut zip_writer)? != entry.size {
                return Err(AppError::Io(format!(
                    "File changed while archiving: {}",
                    entry.rel_path
                )));
            }
        }
        zip_writer
            .finish()
            .map_err(|err| AppError::Io(err.to_string()))?;

        let out_file = File::create(dest_part_path)?;
        let mut writer = io::BufWriter::new(HashingWriter {
            inner: out_file,
            hasher: blake3::Hasher::new(),
            written: 0,
        });
        writer.write_all(MAGIC_V3)?;
        writer.write_all(&(manifest_bytes.len() as u64).to_le_bytes())?;
        writer.write_all(&manifest_bytes)?;
        let mut zip_reader = io::BufReader::new(File::open(&zip_temp)?);
        io::copy(&mut zip_reader, &mut writer)?;
        let inner = writer
            .into_inner()
            .map_err(|err| AppError::Io(err.into_error().to_string()))?;
        Ok((inner.written, inner.hasher.finalize().to_hex().to_string()))
    })();

    let _ = fs::remove_file(&zip_temp);
    let (compressed_bytes, archive_blake3) = match write_res {
        Ok(meta) => meta,
        Err(err) => {
            let _ = fs::remove_file(dest_part_path);
            return Err(err);
        }
    };

    Ok(WrittenArchive {
        original_bytes,
        compressed_bytes,
        file_count: files.len() as u32,
        archive_blake3,
    })
}

/// Restores `archive_path` into `dest_dir`, verifying archive and per-file BLAKE3 checksums.
pub fn extract_archive_verified(
    archive_path: &Path,
    dest_dir: &Path,
    expected_archive_blake3: Option<&str>,
) -> Result<u32, AppError> {
    let file = File::open(archive_path)?;
    let mut reader = io::BufReader::new(HashingReader {
        inner: file,
        hasher: blake3::Hasher::new(),
    });

    let mut magic = [0_u8; 8];
    reader.read_exact(&mut magic)?;
    let version = if &magic == MAGIC_V1 {
        1_u8
    } else if &magic == MAGIC_V2 {
        2_u8
    } else if &magic == MAGIC_V3 {
        3_u8
    } else {
        return Err(AppError::Validation(
            "Unrecognized cold storage archive header".to_string(),
        ));
    };

    let mut len_buf = [0_u8; 8];
    reader.read_exact(&mut len_buf)?;
    let manifest_len = u64::from_le_bytes(len_buf);
    if manifest_len == 0 || manifest_len > MAX_MANIFEST_BYTES {
        return Err(AppError::Validation(
            "Invalid cold storage manifest size".to_string(),
        ));
    }

    let mut manifest_bytes = vec![0_u8; manifest_len as usize];
    reader.read_exact(&mut manifest_bytes)?;
    let manifest: Vec<ColdArchiveEntry> = serde_json::from_slice(&manifest_bytes)
        .map_err(|err| AppError::Validation(format!("Invalid cold archive manifest: {err}")))?;
    if manifest.len() > MAX_ENTRIES {
        return Err(AppError::Security(format!(
            "Cold archive exceeds maximum entry limit ({MAX_ENTRIES})"
        )));
    }
    let total_uncompressed: u64 = manifest
        .iter()
        .try_fold(0_u64, |acc, entry| acc.checked_add(entry.size))
        .ok_or_else(|| AppError::Security("Cold archive uncompressed size overflow".to_string()))?;
    if total_uncompressed > MAX_UNCOMPRESSED_BYTES {
        return Err(AppError::Security(
            "Cold archive exceeds maximum uncompressed byte limit".to_string(),
        ));
    }

    fs::create_dir_all(dest_dir)?;
    let canonical_dest = dest_dir.canonicalize()?;
    let mut buf = vec![0_u8; IO_BUFFER_BYTES];

    if version == 3 {
        let temp_zip = dest_dir.join(".emmm-extract-v3.tmp");
        let copy_res = (|| -> Result<(), AppError> {
            let mut zf = File::create(&temp_zip)?;
            let copied = io::copy(
                &mut reader.by_ref().take(MAX_UNCOMPRESSED_BYTES + 1),
                &mut zf,
            )?;
            if copied > MAX_UNCOMPRESSED_BYTES {
                return Err(AppError::Security(
                    "Cold archive payload exceeds maximum byte limit".to_string(),
                ));
            }
            zf.flush()?;
            verify_expected_archive_hash(&mut reader, expected_archive_blake3)?;
            Ok(())
        })();
        if let Err(err) = copy_res {
            let _ = fs::remove_file(&temp_zip);
            return Err(err);
        }
        let extract_res = (|| -> Result<u32, AppError> {
            let zf = File::open(&temp_zip)?;
            let mut archive =
                zip::ZipArchive::new(zf).map_err(|err| AppError::Validation(err.to_string()))?;
            for entry in &manifest {
                let target = prepare_extract_target(dest_dir, &canonical_dest, &entry.rel_path)?;
                let mut zip_entry = archive
                    .by_name(&entry.rel_path)
                    .map_err(|err| AppError::Validation(format!("Missing archive entry: {err}")))?;
                extract_stream_verified(&mut zip_entry, &target, entry, &mut buf)?;
            }
            Ok(manifest.len() as u32)
        })();
        let _ = fs::remove_file(&temp_zip);
        return extract_res;
    }

    let mut extracted_targets = Vec::with_capacity(manifest.len());
    let extract_res = (|| -> Result<u32, AppError> {
        if version == 1 {
            let mut decoder = GzDecoder::new(reader.by_ref());
            for entry in &manifest {
                let target = prepare_extract_target(dest_dir, &canonical_dest, &entry.rel_path)?;
                extracted_targets.push(target.clone());
                extract_stream_verified(&mut decoder, &target, entry, &mut buf)?;
            }
            let mut tail = [0_u8; 1];
            if decoder.read(&mut tail)? != 0 {
                return Err(AppError::Validation(
                    "Cold archive contains unexpected trailing uncompressed data".to_string(),
                ));
            }
            drop(decoder);
            verify_expected_archive_hash(&mut reader, expected_archive_blake3)?;
            return Ok(manifest.len() as u32);
        }

        for entry in &manifest {
            let target = prepare_extract_target(dest_dir, &canonical_dest, &entry.rel_path)?;
            extracted_targets.push(target.clone());
            match entry.method {
                METHOD_STORE => {
                    if entry.stored_size != entry.size {
                        return Err(AppError::Validation(format!(
                            "Invalid stored entry size in archive: {}",
                            entry.rel_path
                        )));
                    }
                    extract_stream_verified(&mut reader, &target, entry, &mut buf)?;
                }
                METHOD_GZIP => {
                    let mut limited = reader.by_ref().take(entry.stored_size);
                    let mut decoder = GzDecoder::new(&mut limited);
                    extract_stream_verified(&mut decoder, &target, entry, &mut buf)?;
                    let mut tail = [0_u8; 1];
                    if decoder.read(&mut tail)? != 0 {
                        return Err(AppError::Validation(format!(
                            "Cold archive entry contains unexpected trailing data: {}",
                            entry.rel_path
                        )));
                    }
                    drop(decoder);
                    if limited.limit() != 0 {
                        return Err(AppError::Validation(format!(
                            "Cold archive entry has unconsumed trailing bytes: {}",
                            entry.rel_path
                        )));
                    }
                }
                other => {
                    return Err(AppError::Validation(format!(
                        "Unsupported archive compression method {other} for {}",
                        entry.rel_path
                    )));
                }
            }
        }

        verify_expected_archive_hash(&mut reader, expected_archive_blake3)?;
        Ok(manifest.len() as u32)
    })();

    if let Err(err) = extract_res {
        for target in extracted_targets {
            let _ = fs::remove_file(target);
        }
        return Err(err);
    }

    extract_res
}

fn prepare_extract_target(
    dest_dir: &Path,
    canonical_dest: &Path,
    rel_path: &str,
) -> Result<PathBuf, AppError> {
    let clean_rel = validate_relative_entry_path(rel_path)?;
    let target = dest_dir.join(clean_rel);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
        let canonical_parent = parent.canonicalize()?;
        if !canonical_parent.starts_with(canonical_dest) {
            return Err(AppError::Security(format!(
                "Cold archive symlink parent traversal blocked: {rel_path}"
            )));
        }
    }
    Ok(target)
}

fn extract_stream_verified<R: Read>(
    stream: &mut R,
    target: &Path,
    entry: &ColdArchiveEntry,
    buf: &mut [u8],
) -> Result<(), AppError> {
    let mut out = File::create(target)?;
    let mut hasher = blake3::Hasher::new();
    let mut remaining = entry.size;
    while remaining > 0 {
        let to_read = remaining.min(buf.len() as u64) as usize;
        stream.read_exact(&mut buf[..to_read])?;
        out.write_all(&buf[..to_read])?;
        hasher.update(&buf[..to_read]);
        remaining -= to_read as u64;
    }
    out.flush()?;
    let actual_hash = hasher.finalize().to_hex().to_string();
    if !actual_hash.eq_ignore_ascii_case(&entry.blake3) {
        return Err(AppError::Validation(format!(
            "Corrupt file inside cold archive: {}",
            entry.rel_path
        )));
    }
    Ok(())
}

/// Checks whether any regular file inside `dir` appears exclusively locked by another process.
pub fn ensure_no_locked_files(dir: &Path) -> Result<(), AppError> {
    for entry in WalkDir::new(dir).follow_links(false) {
        let entry = entry.map_err(|err| AppError::Io(err.to_string()))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let meta = entry.metadata().map_err(|err| {
            AppError::Io(format!(
                "Unable to inspect file ({}): {err}",
                entry.path().display()
            ))
        })?;
        let mut opts = fs::OpenOptions::new();
        opts.read(true);
        if !meta.permissions().readonly() {
            opts.write(true);
        }
        opts.open(entry.path()).map_err(|err| {
            AppError::Io(format!(
                "File appears locked or in use ({}): {err}",
                entry.path().display()
            ))
        })?;
    }
    Ok(())
}

/// Removes orphaned `.part` and `.tmp` staging files inside `<mods_root>/.emmm-cold/`
/// and orphaned `.restore-*` / `.removing-*` directories inside `<mods_root>` (depth <= 4).
pub fn cleanup_orphan_part_files(mods_root: &Path) {
    if let Ok(canonical_dir) = cold_storage_dir(mods_root).canonicalize() {
        for entry in fs::read_dir(&canonical_dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let is_staging = matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("part" | "tmp")
            );
            if is_staging
                && fs::symlink_metadata(&path)
                    .is_ok_and(|m| !is_reparse_or_symlink(&m) && m.is_file())
                && path
                    .canonicalize()
                    .is_ok_and(|p| p.starts_with(&canonical_dir) && p.is_file())
            {
                let _ = fs::remove_file(path);
            }
        }
    }

    let Ok(canonical_root) = mods_root.canonicalize() else {
        return;
    };
    let mut orphans: Vec<PathBuf> = Vec::new();
    let mut iter = WalkDir::new(&canonical_root)
        .max_depth(4)
        .follow_links(false)
        .into_iter();
    while let Some(item) = iter.next() {
        let Ok(entry) = item else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if is_reparse_or_symlink(&meta) {
            if meta.is_dir() {
                iter.skip_current_dir();
            }
            continue;
        }
        if meta.is_dir()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(".restore-") || n.starts_with(".removing-"))
        {
            orphans.push(entry.into_path());
            iter.skip_current_dir();
        }
    }
    for orphan in orphans {
        if fs::symlink_metadata(&orphan).is_ok_and(|m| is_reparse_or_symlink(&m)) {
            continue;
        }
        if let Ok(resolved) = orphan.canonicalize() {
            if resolved.starts_with(&canonical_root) && resolved != canonical_root {
                let _ = fs::remove_dir_all(resolved);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_unicode_nested_mod_and_verifies_integrity() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let restore = tempfile::tempdir().unwrap();

        fs::create_dir_all(src.path().join("textures")).unwrap();
        fs::write(src.path().join("mod.ini"), "[TextureOverrideBody]\n").unwrap();
        fs::write(
            src.path().join("textures/角色贴图.dds"),
            b"texture-payload-12345",
        )
        .unwrap();

        let part = out.path().join("test.emcs.part");
        let final_archive = out.path().join("test.emcs");
        let written = compress_dir_to_part(src.path(), &part).unwrap();
        fs::rename(&part, &final_archive).unwrap();
        assert_eq!(written.file_count, 2);

        let restored = extract_archive_verified(
            &final_archive,
            restore.path(),
            Some(&written.archive_blake3),
        )
        .unwrap();
        assert_eq!(restored, 2);
        assert_eq!(
            fs::read(restore.path().join("textures/角色贴图.dds")).unwrap(),
            b"texture-payload-12345"
        );
    }

    #[test]
    fn rejects_zip_slip_and_checksum_mismatch() {
        assert!(validate_relative_entry_path("../escape.dds").is_err());
        assert!(validate_relative_entry_path("/etc/passwd").is_err());
        assert!(validate_relative_entry_path("a/../../b").is_err());
        assert!(validate_relative_entry_path("sub/body.dds").is_ok());

        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let restore = tempfile::tempdir().unwrap();
        fs::write(src.path().join("a.ini"), "ok").unwrap();
        let archive = out.path().join("a.emcs");
        compress_dir_to_part(src.path(), &archive).unwrap();

        assert!(extract_archive_verified(&archive, restore.path(), Some("0000")).is_err());
    }

    #[test]
    fn cleans_orphan_part_restore_and_removing_directories_safely() {
        let root = tempfile::tempdir().unwrap();
        let cold = cold_storage_dir(root.path());
        fs::create_dir_all(&cold).unwrap();
        let part = cold.join("abc.emcs.part");
        let payload_tmp = cold.join("abc.emcs.payload.tmp");
        let zstd_tmp = cold.join("abc.emcs.zstd.tmp");
        let kept = cold.join("abc.emcs");
        let orphan_restore = root.path().join("Ayaka/.restore-test-123");
        let orphan_removing = root.path().join("Ayaka/.removing-test-456");
        fs::write(&part, b"partial").unwrap();
        fs::write(&payload_tmp, b"payload-tmp").unwrap();
        fs::write(&zstd_tmp, b"zstd-tmp").unwrap();
        fs::write(&kept, b"complete").unwrap();
        fs::create_dir_all(&orphan_restore).unwrap();
        fs::create_dir_all(&orphan_removing).unwrap();
        fs::write(orphan_restore.join("temp.dds"), b"tmp").unwrap();
        fs::write(orphan_removing.join("old.dds"), b"old").unwrap();

        cleanup_orphan_part_files(root.path());

        assert!(!part.exists());
        assert!(!payload_tmp.exists());
        assert!(!zstd_tmp.exists());
        assert!(kept.exists());
        assert!(!orphan_restore.exists());
        assert!(!orphan_removing.exists());
    }

    #[test]
    fn rejects_manifest_exceeding_uncompressed_limit() {
        let dir = tempfile::tempdir().unwrap();
        let restore = tempfile::tempdir().unwrap();
        let archive = dir.path().join("bomb.emcs");
        let manifest = vec![ColdArchiveEntry {
            rel_path: "huge.bin".to_string(),
            size: MAX_UNCOMPRESSED_BYTES + 1,
            blake3: "00".repeat(32),
            method: METHOD_GZIP,
            stored_size: 0,
        }];
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let mut out = File::create(&archive).unwrap();
        out.write_all(MAGIC_V1).unwrap();
        out.write_all(&(manifest_bytes.len() as u64).to_le_bytes())
            .unwrap();
        out.write_all(&manifest_bytes).unwrap();
        out.flush().unwrap();

        assert!(extract_archive_verified(&archive, restore.path(), None).is_err());
    }

    #[test]
    fn restores_legacy_emcs1_and_round_trips_emcs2_with_stored_media() {
        let dir = tempfile::tempdir().unwrap();
        let restore_v1 = tempfile::tempdir().unwrap();
        let legacy_archive = dir.path().join("legacy.emcs");
        let payload = b"legacy-ini-contents";
        let payload_hash = blake3::hash(payload).to_hex().to_string();
        let manifest = vec![ColdArchiveEntry {
            rel_path: "mod.ini".to_string(),
            size: payload.len() as u64,
            blake3: payload_hash,
            method: METHOD_GZIP,
            stored_size: 0,
        }];
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        {
            let mut out = File::create(&legacy_archive).unwrap();
            out.write_all(MAGIC_V1).unwrap();
            out.write_all(&(manifest_bytes.len() as u64).to_le_bytes())
                .unwrap();
            out.write_all(&manifest_bytes).unwrap();
            let mut gz = GzEncoder::new(out, Compression::fast());
            gz.write_all(payload).unwrap();
            gz.finish().unwrap().flush().unwrap();
        }
        assert_eq!(
            extract_archive_verified(&legacy_archive, restore_v1.path(), None).unwrap(),
            1
        );
        assert_eq!(
            fs::read(restore_v1.path().join("mod.ini")).unwrap(),
            payload
        );

        let src = tempfile::tempdir().unwrap();
        let restore_v2 = tempfile::tempdir().unwrap();
        fs::write(src.path().join("preview.png"), b"\x89PNG-raw-bytes").unwrap();
        fs::write(
            src.path().join("body.ini"),
            "[TextureOverride]\n".repeat(40),
        )
        .unwrap();
        let v2_archive = dir.path().join("modern.emcs");
        let written =
            compress_dir_to_part_with_preset(src.path(), &v2_archive, ColdCompressionPreset::Max)
                .unwrap();
        assert_eq!(written.file_count, 2);
        assert_eq!(
            extract_archive_verified(
                &v2_archive,
                restore_v2.path(),
                Some(&written.archive_blake3)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            fs::read(restore_v2.path().join("preview.png")).unwrap(),
            b"\x89PNG-raw-bytes"
        );
        assert_eq!(
            fs::read(restore_v2.path().join("body.ini")).unwrap(),
            "[TextureOverride]\n".repeat(40).as_bytes()
        );

        let restore_v3 = tempfile::tempdir().unwrap();
        let v3_archive = dir.path().join("solid.emcs");
        let written_v3 =
            compress_dir_to_part_with_preset(src.path(), &v3_archive, ColdCompressionPreset::Zstd)
                .unwrap();
        assert_eq!(written_v3.file_count, 2);
        assert_eq!(
            extract_archive_verified(
                &v3_archive,
                restore_v3.path(),
                Some(&written_v3.archive_blake3)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            fs::read(restore_v3.path().join("body.ini")).unwrap(),
            "[TextureOverride]\n".repeat(40).as_bytes()
        );
    }

    #[test]
    fn writer_enforces_entry_and_byte_limits() {
        let src = tempfile::tempdir().unwrap();
        fs::write(src.path().join("a.ini"), b"12345").unwrap();
        fs::write(src.path().join("b.ini"), b"67890").unwrap();

        assert!(collect_archive_files_with_limits(src.path(), METHOD_GZIP, 1, 100).is_err());
        assert!(collect_archive_files_with_limits(src.path(), METHOD_GZIP, 10, 9).is_err());
        let (files, total) =
            collect_archive_files_with_limits(src.path(), METHOD_GZIP, 2, 10).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(total, 10);
    }

    #[test]
    fn emcs2_extraction_cleans_up_earlier_files_on_later_error() {
        let dir = tempfile::tempdir().unwrap();
        let restore = tempfile::tempdir().unwrap();
        let archive = dir.path().join("broken_second.emcs");
        let first_payload = b"ok-first";
        let manifest = vec![
            ColdArchiveEntry {
                rel_path: "first.bin".to_string(),
                size: first_payload.len() as u64,
                blake3: blake3::hash(first_payload).to_hex().to_string(),
                method: METHOD_STORE,
                stored_size: first_payload.len() as u64,
            },
            ColdArchiveEntry {
                rel_path: "second.bin".to_string(),
                size: 4,
                blake3: "00".repeat(32),
                method: 99,
                stored_size: 4,
            },
        ];
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let mut out = File::create(&archive).unwrap();
        out.write_all(MAGIC_V2).unwrap();
        out.write_all(&(manifest_bytes.len() as u64).to_le_bytes())
            .unwrap();
        out.write_all(&manifest_bytes).unwrap();
        out.write_all(first_payload).unwrap();
        out.flush().unwrap();

        assert!(extract_archive_verified(&archive, restore.path(), None).is_err());
        assert!(!restore.path().join("first.bin").exists());
        assert!(!restore.path().join("second.bin").exists());
    }
}
