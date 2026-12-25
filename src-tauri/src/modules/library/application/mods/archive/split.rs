//! Detection, validation, and streaming join for numeric split archives
//! (e.g. `mod.zip.001` / `mod.7z.001` / `mod.rar.001`).

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::is_cancelled;
use crate::shared::errors::AppError;

const SPLIT_COPY_BUF_BYTES: usize = 256 * 1024;
const SPLIT_SUFFIX_MAX_DIGITS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitArchiveSpec {
    Numeric {
        base_path: PathBuf,
        parts: Vec<PathBuf>,
    },
    RarPart {
        prefix: String,
        parts: Vec<PathBuf>,
    },
    RarLegacy {
        main_volume: PathBuf,
    },
}

fn is_supported_base_ext(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("zip")
        || ext.eq_ignore_ascii_case("7z")
        || ext.eq_ignore_ascii_case("rar")
}

/// Parse `<base>.<digits>` where `<base>` ends in `.zip`, `.7z`, or `.rar`.
pub fn parse_numeric_split_part(path: &Path) -> Option<(PathBuf, u64)> {
    let suffix = path.extension()?.to_str()?;
    if suffix.is_empty()
        || suffix.len() > SPLIT_SUFFIX_MAX_DIGITS
        || !suffix.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let part_num = suffix.parse::<u64>().ok()?;
    let base = path.with_extension("");
    let base_ext = base.extension()?.to_str()?;
    is_supported_base_ext(base_ext).then_some((base, part_num))
}

fn parse_rar_part_number(path: &Path) -> Option<(String, u64)> {
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("rar") {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let idx = stem.to_ascii_lowercase().rfind(".part")?;
    let digits = &stem[idx + ".part".len()..];
    if digits.is_empty()
        || digits.len() > SPLIT_SUFFIX_MAX_DIGITS
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((stem[..idx].to_string(), digits.parse::<u64>().ok()?))
}

fn parse_rar_legacy_main(path: &Path) -> Option<PathBuf> {
    let ext = path.extension()?.to_str()?.as_bytes();
    if ext.len() == 3
        && ext[0].eq_ignore_ascii_case(&b'r')
        && ext[1].is_ascii_digit()
        && ext[2].is_ascii_digit()
    {
        let main = path.with_extension("rar");
        return main.is_file().then_some(main);
    }
    None
}

fn parent_or_dot(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

pub fn collect_numeric_split_parts(base: &Path) -> Result<Vec<PathBuf>, AppError> {
    let base_name = base
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| AppError::Validation("Split archive has an invalid base name".into()))?;
    let mut parts: Vec<(u64, PathBuf)> = Vec::new();
    for entry in fs::read_dir(parent_or_dot(base))? {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        let Some((cand_base, num)) = parse_numeric_split_part(&path) else {
            continue;
        };
        let same_base = cand_base
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| name.eq_ignore_ascii_case(base_name));
        if same_base {
            parts.push((num, path));
        }
    }
    if parts.is_empty() {
        return Err(AppError::Validation(format!(
            "No volumes found for split archive {base_name}"
        )));
    }
    parts.sort_by_key(|(num, _)| *num);
    for pair in parts.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(AppError::Validation(format!(
                "Conflicting split volumes detected for {base_name}"
            )));
        }
    }
    let first = parts[0].0;
    if first > 1 {
        return Err(AppError::Validation(format!(
            "Split archive {base_name} is missing part 1 (starts at part {first})"
        )));
    }
    for (offset, (num, _)) in parts.iter().enumerate() {
        let expected = first + offset as u64;
        if *num != expected {
            return Err(AppError::Validation(format!(
                "Split archive {base_name} is missing part {expected}"
            )));
        }
    }
    Ok(parts.into_iter().map(|(_, path)| path).collect())
}

pub fn detect_split_archive(path: &Path) -> Result<Option<SplitArchiveSpec>, AppError> {
    if let Some((base_path, _)) = parse_numeric_split_part(path) {
        let parts = collect_numeric_split_parts(&base_path)?;
        return Ok(Some(SplitArchiveSpec::Numeric { base_path, parts }));
    }
    if let Some((prefix, _)) = parse_rar_part_number(path) {
        let mut parts = Vec::new();
        for entry in fs::read_dir(parent_or_dot(path))? {
            let candidate = entry?.path();
            if let Some((cand_prefix, num)) = parse_rar_part_number(&candidate) {
                if cand_prefix.eq_ignore_ascii_case(&prefix) {
                    parts.push((num, candidate));
                }
            }
        }
        parts.sort_by_key(|(num, _)| *num);
        return Ok(Some(SplitArchiveSpec::RarPart {
            prefix,
            parts: parts.into_iter().map(|(_, p)| p).collect(),
        }));
    }
    if let Some(main_volume) = parse_rar_legacy_main(path) {
        return Ok(Some(SplitArchiveSpec::RarLegacy { main_volume }));
    }
    Ok(None)
}

/// Stream-join numeric split volumes into `destination`, respecting cancellation and `max_total_bytes`.
pub fn join_split_parts(
    parts: &[PathBuf],
    destination: &Path,
    cancel_token: &Option<Arc<AtomicBool>>,
    max_total_bytes: u64,
) -> Result<u64, AppError> {
    let mut output = File::create(destination)?;
    let mut buf = vec![0_u8; SPLIT_COPY_BUF_BYTES];
    let mut total_written = 0_u64;

    for part in parts {
        let mut input = File::open(part)?;
        loop {
            if is_cancelled(cancel_token) {
                return Err(AppError::Cancelled);
            }
            let read = input.read(&mut buf)?;
            if read == 0 {
                break;
            }
            total_written = total_written
                .checked_add(read as u64)
                .ok_or_else(|| AppError::Validation("Split archive size overflow".into()))?;
            if total_written > max_total_bytes {
                return Err(AppError::Validation(
                    "Split archive exceeds maximum allowed size".into(),
                ));
            }
            output.write_all(&buf[..read])?;
        }
    }
    output.flush()?;
    Ok(total_written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn numeric_split_collects_and_joins_contiguous_parts() {
        let dir = TempDir::new().unwrap();
        let p1 = dir.path().join("mod.zip.001");
        let p2 = dir.path().join("mod.zip.002");
        fs::write(&p1, b"hello ").unwrap();
        fs::write(&p2, b"world").unwrap();

        let spec = detect_split_archive(&p2).unwrap().unwrap();
        let SplitArchiveSpec::Numeric { base_path, parts } = spec else {
            panic!("expected numeric split");
        };
        assert_eq!(base_path.file_name().unwrap(), "mod.zip");
        assert_eq!(parts.len(), 2);

        let joined = dir.path().join("joined.zip");
        let size = join_split_parts(&parts, &joined, &None, 1024).unwrap();
        assert_eq!(size, 11);
        assert_eq!(fs::read(&joined).unwrap(), b"hello world");
    }

    #[test]
    fn numeric_split_handles_case_zero_index_size_cap_and_cancel() {
        let dir = TempDir::new().unwrap();
        let z0 = dir.path().join("PACK.ZIP.000");
        let z1 = dir.path().join("PACK.ZIP.001");
        fs::write(&z0, b"12345").unwrap();
        fs::write(&z1, b"67890").unwrap();
        let spec = detect_split_archive(&z0).unwrap().unwrap();
        let SplitArchiveSpec::Numeric { parts, .. } = spec else {
            panic!("expected numeric split");
        };
        assert_eq!(parts.len(), 2);

        let too_big = join_split_parts(&parts, &dir.path().join("cap.zip"), &None, 8).unwrap_err();
        assert!(
            too_big.to_string().contains("maximum allowed size"),
            "{too_big}"
        );

        let cancel = Some(Arc::new(AtomicBool::new(true)));
        let cancelled =
            join_split_parts(&parts, &dir.path().join("cancel.zip"), &cancel, 1024).unwrap_err();
        assert!(matches!(cancelled, AppError::Cancelled));

        assert!(super::super::types::ArchiveFormat::detect_or_split(&z1).is_some());
        assert!(parse_numeric_split_part(&dir.path().join("a.part1.rar")).is_none());
        assert_eq!(
            super::super::types::ArchiveFormat::detect_or_split(&dir.path().join("a.part1.rar")),
            Some(super::super::types::ArchiveFormat::Rar),
        );
        assert!(
            super::super::types::ArchiveFormat::detect_or_split(&dir.path().join("a.txt.001"))
                .is_none()
        );
    }

    #[test]
    fn numeric_split_rejects_missing_middle_or_first_part() {
        let dir = TempDir::new().unwrap();
        let p1 = dir.path().join("mod.7z.001");
        let p3 = dir.path().join("mod.7z.003");
        fs::write(&p1, b"a").unwrap();
        fs::write(&p3, b"c").unwrap();
        let err = detect_split_archive(&p1).unwrap_err();
        assert!(err.to_string().contains("missing part 2"), "{err}");

        let dir2 = TempDir::new().unwrap();
        let p2 = dir2.path().join("mod.7z.002");
        fs::write(&p2, b"b").unwrap();
        let err2 = detect_split_archive(&p2).unwrap_err();
        assert!(err2.to_string().contains("missing part 1"), "{err2}");
    }
}
