use super::{check_staging_cancelled, copy_payload_bytes};
use crate::shared::errors::AppError;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RootPackageGroup {
    pub(super) root: PathBuf,
    pub(super) is_bundle: bool,
}

pub(super) fn group_mod_roots(
    package_root: &Path,
    roots: &[PathBuf],
    cancellation: Option<&AtomicBool>,
) -> Result<Vec<RootPackageGroup>, AppError> {
    check_staging_cancelled(cancellation)?;
    let canonical_package = package_root.canonicalize()?;
    for root in roots {
        check_staging_cancelled(cancellation)?;
        if !root.canonicalize()?.starts_with(&canonical_package) {
            return Err(AppError::Security(
                "Discovered mod root escaped its source package".to_string(),
            ));
        }
    }
    let requires_grouping = roots
        .iter()
        .map(|root| root_has_external_or_dynamic_reference(root, cancellation))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .any(|requires_grouping| requires_grouping);
    if requires_grouping {
        // Shared assets can sit above the discovered roots' common parent.
        // Keep the selected package boundary without resolving arbitrary references.
        return Ok(vec![RootPackageGroup {
            root: package_root.to_path_buf(),
            is_bundle: true,
        }]);
    }
    Ok(roots
        .iter()
        .cloned()
        .map(|root| RootPackageGroup {
            root,
            is_bundle: false,
        })
        .collect())
}

fn root_has_external_or_dynamic_reference(
    root: &Path,
    cancellation: Option<&AtomicBool>,
) -> Result<bool, AppError> {
    let mut pending = vec![root.to_path_buf()];
    let mut visited_entries = 0_usize;
    while let Some(directory) = pending.pop() {
        check_staging_cancelled(cancellation)?;
        for entry in fs::read_dir(&directory)? {
            check_staging_cancelled(cancellation)?;
            let entry = entry?;
            visited_entries += 1;
            if visited_entries
                > crate::modules::library::api::mods::archive::classify::MOD_ROOT_MAX_ENTRIES
            {
                return Ok(true);
            }
            let path = entry.path();
            let link_meta = fs::symlink_metadata(&path)?;
            if crate::platform::fs::file_utils::is_reparse_or_symlink(&link_meta) {
                return Ok(true);
            }
            let file_type = link_meta.file_type();
            if file_type.is_dir() {
                pending.push(path);
                continue;
            }
            if !file_type.is_file()
                || !path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
            {
                continue;
            }
            let mut input = fs::File::open(path)?;
            let mut bytes = Vec::new();
            copy_payload_bytes(&mut input, &mut bytes, cancellation)?;
            let (contents, _, clean) =
                crate::modules::library::api::ini::document::decode_ini_bytes(&bytes);
            if !clean || ini_has_external_or_dynamic_reference(&contents) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn ini_has_external_or_dynamic_reference(contents: &str) -> bool {
    contents.lines().any(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            return false;
        }
        let Some((key, raw_value)) = line.split_once('=') else {
            return false;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = raw_value
            .split([';', '#'])
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches(['"', '\'']);
        let is_reference = key.contains("include")
            || key.contains("resource")
            || key.contains("filename")
            || key.contains("file");
        is_reference
            && (value.contains("../")
                || value.contains("..\\")
                || value.contains('$')
                || value.contains('%'))
    })
}
