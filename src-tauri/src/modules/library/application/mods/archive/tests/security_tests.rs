use super::*;
use crate::shared::errors::AppError;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

fn create_zip(
    dir: &Path,
    name: &str,
    method: zip::CompressionMethod,
    files: &[(&str, &[u8])],
) -> PathBuf {
    let path = dir.join(name);
    let file = fs::File::create(&path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default().compression_method(method);
    for (entry_name, contents) in files {
        writer.start_file(*entry_name, options).unwrap();
        writer.write_all(contents).unwrap();
    }
    writer.finish().unwrap();
    path
}

fn assert_security(error: AppError) {
    assert!(matches!(error, AppError::Security(_)), "{error}");
}

fn assert_limit(error: AppError, limit_name: &str) {
    assert!(matches!(error, AppError::Validation(_)), "{error}");
    assert!(error.to_string().contains(limit_name), "{error}");
}

#[test]
fn archive_entry_paths_reject_escape_and_windows_aliases() {
    let root = Path::new(r"C:\staging");
    for entry in [
        "/absolute.ini",
        r"C:\prefix.ini",
        r"\\server\share\file.ini",
        "../parent.ini",
        "safe/../parent.ini",
        "nul\0byte.ini",
        "Mod/file.ini:stream",
        "CON",
        "con.txt",
        "AUX/config.ini",
        "PRN.ini",
        "COM1/file.ini",
        "LPT9.txt",
        "trailing-dot./file.ini",
        "trailing-space /file.ini",
        "control\x7fchar/file.ini",
        "control\x07bell.ini",
    ] {
        let error =
            super::security::validate_entry_path(root, entry, super::security::EntryKind::File)
                .unwrap_err();
        assert_security(error);
    }

    assert_eq!(
        super::security::validate_entry_path(
            root,
            "SafeMod/config.ini",
            super::security::EntryKind::File,
        )
        .unwrap(),
        root.join("SafeMod").join("config.ini")
    );
    assert_eq!(
        super::security::validate_entry_path(
            root,
            "SafeMod/",
            super::security::EntryKind::Directory,
        )
        .unwrap(),
        root.join("SafeMod")
    );
    let error =
        super::security::validate_entry_path(root, "SafeMod/", super::security::EntryKind::File)
            .unwrap_err();
    assert_security(error);
    let error = super::security::validate_entry_path(
        root,
        "SafeMod//",
        super::security::EntryKind::Directory,
    )
    .unwrap_err();
    assert_security(error);
}

#[test]
fn staging_accepts_explicit_zip_directory_entries() {
    let dir = TempDir::new().unwrap();
    let archive = dir.path().join("directory.zip");
    let file = fs::File::create(&archive).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.add_directory("Mod/", options).unwrap();
    writer.start_file("Mod/config.ini", options).unwrap();
    writer.write_all(b"[TextureOverride]\n").unwrap();
    writer.finish().unwrap();

    let staging = dir.path().join("staging");
    let result = extract_archive_to_staging(&archive, &staging).unwrap();

    assert_eq!(result.mod_roots, vec![staging.join("Mod")]);
}

#[test]
fn staging_rejects_executable_archive_entries() {
    let dir = TempDir::new().unwrap();
    let archive = create_zip(
        dir.path(),
        "unsafe.zip",
        zip::CompressionMethod::Stored,
        &[
            ("Mod/config.ini", b"[TextureOverride]\n"),
            ("Mod/loader.dll", b"binary"),
        ],
    );
    let staging = dir.path().join("staging");

    let error = extract_archive_to_staging(&archive, &staging).unwrap_err();

    assert_security(error);
    assert!(!staging.exists());
}

#[test]
fn staging_skips_bundled_python_helper_scripts_without_writing_them() {
    let dir = TempDir::new().unwrap();
    let archive = create_zip(
        dir.path(),
        "mod_with_helper.zip",
        zip::CompressionMethod::Stored,
        &[
            ("MikoFace(Aiui)/MikoFace.ini", b"[TextureOverride]\n"),
            (
                "MikoFace(Aiui)/Aiui_Face_Converter.py",
                b"print('helper script')\n",
            ),
        ],
    );
    let staging = dir.path().join("staging");

    let result = extract_archive_to_staging(&archive, &staging).unwrap();

    assert_eq!(result.mod_roots, vec![staging.join("MikoFace(Aiui)")]);
    assert!(staging.join("MikoFace(Aiui)/MikoFace.ini").is_file());
    assert!(!staging
        .join("MikoFace(Aiui)/Aiui_Face_Converter.py")
        .exists());
}

#[test]
fn archive_entry_types_reject_links_and_special_files() {
    assert!(super::security::validate_entry_type(0o100644, 1).is_ok());
    assert!(super::security::validate_entry_type(0o040755, 1).is_ok());

    for (mode, links) in [
        (0o120777, 1),
        (0o100644, 2),
        (0o060600, 1),
        (0o020600, 1),
        (0o010600, 1),
        (0o140600, 1),
    ] {
        let error = super::security::validate_entry_type(mode, links).unwrap_err();
        assert_security(error);
    }
}

#[test]
fn archive_budget_checks_actual_chunks_and_cancellation() {
    let limits = ArchiveLimits {
        max_entries: 2,
        max_single_file_bytes: 8,
        max_total_bytes: 12,
        max_compression_ratio: 10,
    };
    let mut budget = super::security::ExtractionBudget::new(limits, 100);
    budget.start_entry(1).unwrap();
    budget.consume_chunk(8, &None).unwrap();

    let error = budget.consume_chunk(1, &None).unwrap_err();
    assert_limit(error, "single-file");

    let token = Arc::new(AtomicBool::new(true));
    let error = budget.consume_chunk(1, &Some(token)).unwrap_err();
    assert!(matches!(error, AppError::Cancelled));
}

#[test]
fn staging_rejects_symlink_entries_and_removes_partial_output() {
    let dir = TempDir::new().unwrap();
    let archive = dir.path().join("symlink.zip");
    let file = fs::File::create(&archive).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("Mod/config.ini", options).unwrap();
    writer.write_all(b"[TextureOverride]\n").unwrap();
    writer
        .add_symlink("Mod/escape", "../../outside", options)
        .unwrap();
    writer.finish().unwrap();
    let staging = dir.path().join("staging");

    let error = extract_archive_to_staging(&archive, &staging).unwrap_err();

    assert_security(error);
    assert!(!staging.exists());
    assert!(archive.exists());
}

#[test]
fn staging_enforces_configurable_entry_limit() {
    let dir = TempDir::new().unwrap();
    let archive = create_zip(
        dir.path(),
        "entries.zip",
        zip::CompressionMethod::Stored,
        &[
            ("Mod/config.ini", b"[TextureOverride]\n"),
            ("Mod/a.bin", b"a"),
        ],
    );
    let staging = dir.path().join("staging");
    let limits = ArchiveLimits {
        max_entries: 1,
        ..ArchiveLimits::default()
    };

    let error = extract_archive_to_staging_with_limits(
        &archive,
        &staging,
        StagingExtractOptions::default(),
        limits,
    )
    .unwrap_err();

    assert_limit(error, "entry-count");
    assert!(!staging.exists());
}

#[test]
fn staging_enforces_single_total_and_ratio_limits() {
    let dir = TempDir::new().unwrap();
    let compressible = vec![0_u8; 16 * 1024];
    let archive = create_zip(
        dir.path(),
        "limits.zip",
        zip::CompressionMethod::Deflated,
        &[
            ("Mod/config.ini", b"[TextureOverride]\n"),
            ("Mod/data.bin", &compressible),
        ],
    );

    for (name, limits, expected) in [
        (
            "single",
            ArchiveLimits {
                max_single_file_bytes: 1024,
                ..ArchiveLimits::default()
            },
            "single-file",
        ),
        (
            "total",
            ArchiveLimits {
                max_total_bytes: 1024,
                ..ArchiveLimits::default()
            },
            "total-bytes",
        ),
        (
            "ratio",
            ArchiveLimits {
                max_compression_ratio: 1,
                ..ArchiveLimits::default()
            },
            "compression-ratio",
        ),
    ] {
        let staging = dir.path().join(name);
        let error = extract_archive_to_staging_with_limits(
            &archive,
            &staging,
            StagingExtractOptions::default(),
            limits,
        )
        .unwrap_err();
        assert_limit(error, expected);
        assert!(!staging.exists());
    }
}

#[test]
fn multi_volume_archive_names_are_rejected_explicitly() {
    let dir = TempDir::new().unwrap();
    for name in ["pack.part1.rar", "pack.z01", "pack.r00"] {
        let path = dir.path().join(name);
        fs::write(&path, b"not used").unwrap();
        let error = extract_archive_to_staging(&path, &dir.path().join("out")).unwrap_err();
        assert!(matches!(error, AppError::Validation(_)), "{error}");
        assert!(error.to_string().contains("Multi-volume"), "{error}");
    }
}

#[test]
fn numeric_split_archive_joins_and_extracts_end_to_end() {
    let dir = TempDir::new().unwrap();
    let full = create_zip(
        dir.path(),
        "splitmod.zip",
        zip::CompressionMethod::Stored,
        &[("SplitHero/config.ini", b"[TextureOverride]\n")],
    );
    let bytes = fs::read(&full).unwrap();
    let mid = bytes.len() / 2;
    let p1 = dir.path().join("splitmod.zip.001");
    let p2 = dir.path().join("splitmod.zip.002");
    fs::write(&p1, &bytes[..mid]).unwrap();
    fs::write(&p2, &bytes[mid..]).unwrap();
    fs::remove_file(&full).unwrap();

    let staging = dir.path().join("split-out");
    let staged = extract_archive_to_staging(&p1, &staging).unwrap();
    assert_eq!(staged.files_extracted, 1);
    assert!(staging.join("SplitHero/config.ini").is_file());
}

#[test]
fn chunk_budget_observes_cancellation_between_chunks() {
    let token = Arc::new(AtomicBool::new(false));
    let mut budget = super::security::ExtractionBudget::new(ArchiveLimits::default(), 1024);
    budget.start_entry(16).unwrap();
    budget.consume_chunk(8, &Some(token.clone())).unwrap();
    token.store(true, Ordering::SeqCst);

    let error = budget.consume_chunk(8, &Some(token)).unwrap_err();

    assert!(matches!(error, AppError::Cancelled));
}

#[test]
fn staging_enforces_configurable_limits_and_cancellation() {
    let dir = TempDir::new().unwrap();
    let compressible = vec![0_u8; 16 * 1024];
    let archive = create_zip(
        dir.path(),
        "analysis-limits.zip",
        zip::CompressionMethod::Deflated,
        &[
            ("Mod/config.ini", b"[TextureOverride]\n"),
            ("Mod/data.bin", &compressible),
        ],
    );

    for (index, (limits, expected)) in [
        (
            ArchiveLimits {
                max_entries: 1,
                ..ArchiveLimits::default()
            },
            "entry-count",
        ),
        (
            ArchiveLimits {
                max_single_file_bytes: 1024,
                ..ArchiveLimits::default()
            },
            "single-file",
        ),
        (
            ArchiveLimits {
                max_total_bytes: 1024,
                ..ArchiveLimits::default()
            },
            "total-bytes",
        ),
        (
            ArchiveLimits {
                max_compression_ratio: 1,
                ..ArchiveLimits::default()
            },
            "compression-ratio",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let error = extract_archive_to_staging_with_limits(
            &archive,
            &dir.path().join(format!("out-{index}")),
            StagingExtractOptions::default(),
            limits,
        )
        .unwrap_err();
        assert_limit(error, expected);
    }

    let cancel_token = Arc::new(AtomicBool::new(true));
    let error = extract_archive_to_staging_with_limits(
        &archive,
        &dir.path().join("out-cancel"),
        StagingExtractOptions {
            cancel_token: Some(cancel_token),
            ..Default::default()
        },
        ArchiveLimits::default(),
    )
    .unwrap_err();
    assert!(matches!(error, AppError::Cancelled));
}

#[test]
fn nested_extraction_uses_one_entry_and_byte_budget() {
    let dir = TempDir::new().unwrap();
    let payload = vec![7_u8; 1024];
    let inner = create_zip(
        dir.path(),
        "inner.zip",
        zip::CompressionMethod::Stored,
        &[("NestedMod/config.ini", &payload)],
    );
    let inner_bytes = fs::read(inner).unwrap();
    let config = b"[TextureOverride]\n";
    let outer = create_zip(
        dir.path(),
        "outer.zip",
        zip::CompressionMethod::Stored,
        &[("OuterMod/config.ini", config), ("inner.zip", &inner_bytes)],
    );

    let entry_error = extract_archive_to_staging_with_limits(
        &outer,
        &dir.path().join("entry-budget"),
        StagingExtractOptions::default(),
        ArchiveLimits {
            max_entries: 2,
            ..ArchiveLimits::default()
        },
    )
    .unwrap_err();
    assert_limit(entry_error, "entry-count");

    let byte_error = extract_archive_to_staging_with_limits(
        &outer,
        &dir.path().join("byte-budget"),
        StagingExtractOptions::default(),
        ArchiveLimits {
            max_total_bytes: inner_bytes.len() as u64 + config.len() as u64,
            ..ArchiveLimits::default()
        },
    )
    .unwrap_err();
    assert_limit(byte_error, "total-bytes");
}

#[test]
fn nested_archive_rejects_unsafe_destination_stem() {
    let dir = TempDir::new().unwrap();
    let inner = create_zip(
        dir.path(),
        "inner.zip",
        zip::CompressionMethod::Stored,
        &[("NestedMod/config.ini", b"[TextureOverride]\n")],
    );
    let inner_bytes = fs::read(inner).unwrap();
    for bad_name in ["Mod .zip", ".hidden.zip"] {
        let outer = create_zip(
            dir.path(),
            "bad-nested.zip",
            zip::CompressionMethod::Stored,
            &[(bad_name, &inner_bytes)],
        );
        let err =
            extract_archive_to_staging(&outer, &dir.path().join("bad-nested-out")).unwrap_err();
        assert_security(err);
    }
}

#[test]
fn normalize_entry_mode_fills_missing_type_bits_for_non_zip_while_preserving_links() {
    use super::extractors::normalize_entry_mode;
    use super::security::{validate_entry_type, EntryKind};

    let file_mode = normalize_entry_mode(0o644, false);
    assert_eq!(file_mode, 0o100644);
    assert!(matches!(
        validate_entry_type(file_mode, 1),
        Ok(EntryKind::File)
    ));

    let dir_mode = normalize_entry_mode(0, true);
    assert_eq!(dir_mode, 0o040755);
    assert!(matches!(
        validate_entry_type(dir_mode, 1),
        Ok(EntryKind::Directory)
    ));

    let symlink_mode = normalize_entry_mode(0o120777, false);
    assert_eq!(symlink_mode, 0o120777);
    assert_security(validate_entry_type(symlink_mode, 1).unwrap_err());
}
