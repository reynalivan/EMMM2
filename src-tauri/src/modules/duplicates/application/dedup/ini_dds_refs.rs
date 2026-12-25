//! Read-only analyzer for duplicate `.dds` files referenced by `[Resource*]`
//! sections inside a single mod's `.ini` files.
//!
//! Never mutates `.ini` or `.dds` files; surfaces candidates so users can decide
//! between NTFS hardlinking (default safe path) or manual/future `.ini` remapping.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::hashing::full_blake3_hash;
use crate::shared::errors::AppError;

const MAX_INI_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct IniDdsReferenceDto {
    pub ini_rel_path: String,
    pub section_name: String,
    pub filename_value: String,
    pub resolved_rel_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct IniDdsRemapGroupDto {
    pub blake3: String,
    #[specta(type = f64)]
    pub file_size_bytes: u64,
    #[specta(type = f64)]
    pub reclaimable_bytes: u64,
    pub canonical_rel_path: String,
    pub duplicate_rel_paths: Vec<String>,
    pub references: Vec<IniDdsReferenceDto>,
}

fn parse_resource_dds_refs(ini_content: &str) -> Vec<(String, String)> {
    let mut refs = Vec::new();
    let mut current_section: Option<String> = None;

    for raw_line in ini_content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            if section.to_ascii_lowercase().starts_with("resource") {
                current_section = Some(section.to_string());
            } else {
                current_section = None;
            }
            continue;
        }
        let Some(section) = current_section.as_deref() else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("filename") {
            continue;
        }
        let cleaned = value.trim().trim_matches('"');
        if cleaned.to_ascii_lowercase().ends_with(".dds") {
            refs.push((section.to_string(), cleaned.to_string()));
        }
    }
    refs
}

/// Scans `.ini` files inside `mod_root` and reports identical `.dds` files that are
/// referenced by multiple `[Resource*]` sections (read-only dry-run).
pub fn analyze_ini_dds_refs(mod_root: &Path) -> Result<Vec<IniDdsRemapGroupDto>, AppError> {
    let canonical_root = mod_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mod folder unavailable: {e}")))?;
    if !canonical_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Mod target is not a directory: {}",
            mod_root.display()
        )));
    }

    let mut refs_by_file: HashMap<String, Vec<IniDdsReferenceDto>> = HashMap::new();
    let mut path_by_key: HashMap<String, (std::path::PathBuf, String)> = HashMap::new();

    for entry in WalkDir::new(&canonical_root)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        if meta.len() > MAX_INI_BYTES {
            continue;
        }
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        let ini_dir = path.parent().unwrap_or(&canonical_root);
        let ini_rel = path
            .strip_prefix(&canonical_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");

        for (section_name, filename_value) in parse_resource_dds_refs(&content) {
            let candidate = ini_dir.join(filename_value.replace('\\', "/"));
            let Ok(resolved) = candidate.canonicalize() else {
                continue;
            };
            if !resolved.starts_with(&canonical_root) || !resolved.is_file() {
                continue;
            }
            let resolved_rel = resolved
                .strip_prefix(&canonical_root)
                .unwrap_or(&resolved)
                .to_string_lossy()
                .replace('\\', "/");
            let key = resolved_rel.to_ascii_lowercase();
            path_by_key
                .entry(key.clone())
                .or_insert_with(|| (resolved, resolved_rel.clone()));
            refs_by_file
                .entry(key)
                .or_default()
                .push(IniDdsReferenceDto {
                    ini_rel_path: ini_rel.clone(),
                    section_name,
                    filename_value,
                    resolved_rel_path: resolved_rel,
                });
        }
    }

    let mut by_size: HashMap<u64, Vec<String>> = HashMap::new();
    let mut size_by_key: HashMap<String, u64> = HashMap::new();
    for (key, (abs_path, _)) in &path_by_key {
        let Ok(size) = fs::metadata(abs_path).map(|m| m.len()) else {
            continue;
        };
        size_by_key.insert(key.clone(), size);
        by_size.entry(size).or_default().push(key.clone());
    }

    let mut by_hash: BTreeMap<(u64, String), Vec<String>> = BTreeMap::new();
    for (size, keys) in by_size {
        if keys.len() < 2 {
            continue;
        }
        for key in keys {
            let (abs_path, _) = &path_by_key[&key];
            if let Ok(hash) = full_blake3_hash(abs_path) {
                by_hash.entry((size, hash)).or_default().push(key);
            }
        }
    }

    let mut groups = Vec::new();
    for ((file_size_bytes, blake3), mut keys) in by_hash {
        if keys.len() < 2 {
            continue;
        }
        keys.sort();
        let canonical_key = keys.remove(0);
        let canonical_rel_path = path_by_key[&canonical_key].1.clone();
        let mut duplicate_rel_paths = Vec::with_capacity(keys.len());
        let mut references = refs_by_file.remove(&canonical_key).unwrap_or_default();
        for dup_key in keys {
            duplicate_rel_paths.push(path_by_key[&dup_key].1.clone());
            if let Some(dup_refs) = refs_by_file.remove(&dup_key) {
                references.extend(dup_refs);
            }
        }
        let reclaimable_bytes = file_size_bytes.saturating_mul(duplicate_rel_paths.len() as u64);
        groups.push(IniDdsRemapGroupDto {
            blake3,
            file_size_bytes,
            reclaimable_bytes,
            canonical_rel_path,
            duplicate_rel_paths,
            references,
        });
    }

    groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| a.canonical_rel_path.cmp(&b.canonical_rel_path))
    });
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_duplicate_dds_files_referenced_by_resource_sections() {
        let dir = tempfile::tempdir().unwrap();
        let sub_a = dir.path().join("a");
        let sub_b = dir.path().join("b");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();
        fs::write(sub_a.join("shared.dds"), b"identical-dds-bytes-12345").unwrap();
        fs::write(sub_b.join("copy.dds"), b"identical-dds-bytes-12345").unwrap();
        fs::write(sub_b.join("unique.dds"), b"different-dds-bytes").unwrap();
        fs::write(
            dir.path().join("mod.ini"),
            r#"
[ResourceTexA]
filename = a/shared.dds

[ResourceTexB]
filename = b\copy.dds

[ResourceUnique]
filename = b/unique.dds

[TextureOverrideBody]
filename = a/shared.dds
"#,
        )
        .unwrap();

        let groups = analyze_ini_dds_refs(dir.path()).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].canonical_rel_path, "a/shared.dds");
        assert_eq!(groups[0].duplicate_rel_paths, vec!["b/copy.dds"]);
        assert_eq!(groups[0].references.len(), 2);
        assert_eq!(groups[0].reclaimable_bytes, 25);
    }
}
