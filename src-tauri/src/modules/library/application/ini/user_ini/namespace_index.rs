use super::MAX_NAMESPACE_INI_BYTES;
use crate::modules::library::application::ini::encoding::decode_ini_source;
use crate::modules::library::application::ini::persist_stash::{
    normalize_namespace_key, parse_explicit_namespace,
};
use crate::platform::fs::file_utils::is_reparse_or_symlink as is_symlink_or_reparse;
use crate::shared::errors::AppError;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedIniTarget {
    pub mod_rel_norm: Vec<String>,
    pub ini_rel_path: String,
}

/// Case-insensitive index mapping explicit `namespace = ...` declarations to `.ini` targets.
#[derive(Debug, Default, Clone)]
pub struct NamespaceIndex {
    by_ns_lower: HashMap<String, Vec<IndexedIniTarget>>,
}

impl NamespaceIndex {
    pub fn build(mods_path: &Path) -> Self {
        let mut by_ns_lower: HashMap<String, Vec<IndexedIniTarget>> = HashMap::new();
        if !mods_path.is_dir() {
            return Self { by_ns_lower };
        }
        let mut stack = vec![mods_path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if is_symlink_or_reparse(&meta) {
                    continue;
                }
                if meta.is_dir() {
                    let is_hidden_system = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with('.'));
                    if !is_hidden_system {
                        stack.push(path);
                    }
                    continue;
                }
                if !meta.is_file() || meta.len() > MAX_NAMESPACE_INI_BYTES {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if file_name.eq_ignore_ascii_case("desktop.ini")
                    || !file_name.to_ascii_lowercase().ends_with(".ini")
                {
                    continue;
                }
                let Ok(bytes) = fs::read(&path) else {
                    continue;
                };
                let decoded = decode_ini_source(&bytes);
                let Some(ns_raw) = parse_explicit_namespace(&decoded.text) else {
                    continue;
                };
                let Some(ns_key) = normalize_namespace_key(&ns_raw) else {
                    continue;
                };
                let Ok(rel) = path.strip_prefix(mods_path) else {
                    continue;
                };
                let rel_norm = normalize_rel_path_key(rel);
                if rel_norm.is_empty() {
                    continue;
                }
                let ini_rel_path = rel.to_string_lossy().replace('/', "\\");
                by_ns_lower
                    .entry(ns_key)
                    .or_default()
                    .push(IndexedIniTarget {
                        mod_rel_norm: rel_norm,
                        ini_rel_path,
                    });
            }
        }
        Self { by_ns_lower }
    }

    pub fn lookup(&self, ns_candidate: &str) -> Option<&[IndexedIniTarget]> {
        let key = normalize_namespace_key(ns_candidate)?;
        self.by_ns_lower.get(&key).map(Vec::as_slice)
    }

    pub fn is_shared_by_distinct_mods(&self, ns_candidate: &str, target_segs: &[String]) -> bool {
        let Some(targets) = self.lookup(ns_candidate) else {
            return false;
        };
        targets
            .iter()
            .any(|t| !prefix_matches(&t.mod_rel_norm, target_segs))
    }
}

pub(super) fn prefix_matches(candidate_norm: &[String], target_segs: &[String]) -> bool {
    candidate_norm.len() >= target_segs.len()
        && candidate_norm[..target_segs.len()] == target_segs[..]
}

pub(super) fn parse_namespace_entry(line: &str) -> Option<(String, String, String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('[') {
        return None;
    }
    let (lhs_raw, rhs_raw) = trimmed.split_once('=')?;
    let lhs = lhs_raw.trim();
    let value = super::super::syntax::strip_3dmigoto_comment(rhs_raw).to_string();
    let body = lhs.strip_prefix("$\\").or_else(|| lhs.strip_prefix("$/"))?;
    let normalized_slashes = body.replace('/', "\\");
    let parts: Vec<&str> = normalized_slashes.split('\\').collect();
    if parts.len() < 2 {
        return None;
    }
    let var_name = parts.last()?.trim().to_string();
    if var_name.is_empty() {
        return None;
    }
    let ns_candidate = parts[..parts.len() - 1].join("\\");
    Some((ns_candidate, var_name, value, lhs.to_string()))
}

/// Normalize a path segment string by trimming and repeatedly stripping leading
/// `DISABLED` prefixes so enabled and disabled folder states match identically.
pub fn normalize_segment_ignoring_disabled(segment: &str) -> String {
    crate::modules::workspace::api::domain::normalizer::normalize_display_name(segment)
        .trim()
        .to_ascii_lowercase()
}

/// Strip `mod_folder`'s relative path under `mods_path` from a `UserIniVarEntry::ini_rel_path`,
/// yielding the INI path relative to `mod_folder` (e.g. `"sub/skin.ini"`).
pub fn strip_mod_prefix_from_entry_rel(
    mods_path: &Path,
    mod_folder: &Path,
    entry_ini_rel: &str,
) -> String {
    let mod_segs_len = mod_folder
        .strip_prefix(mods_path)
        .map(normalize_rel_path_key)
        .map(|v| v.len())
        .unwrap_or(0);
    let normalized = entry_ini_rel.replace('\\', "/");
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if mod_segs_len > 0 && parts.len() > mod_segs_len {
        parts[mod_segs_len..].join("/")
    } else {
        parts.join("/")
    }
}

pub fn normalize_rel_path_key(rel_path: &Path) -> Vec<String> {
    rel_path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(os) => {
                let s = normalize_segment_ignoring_disabled(&os.to_string_lossy());
                (!s.is_empty()).then_some(s)
            }
            _ => None,
        })
        .collect()
}

/// Locate `<instance_path>/d3dx_user.ini` safely inside `instance_path`.
pub fn resolve_user_ini_path(instance_path: &Path) -> Result<PathBuf, AppError> {
    if instance_path.as_os_str().is_empty() {
        return Err(AppError::Validation(
            "Game instance path is not configured".to_string(),
        ));
    }
    let user_ini = instance_path.join("d3dx_user.ini");
    if let Ok(meta) = fs::symlink_metadata(&user_ini) {
        if meta.file_type().is_symlink() {
            return Err(AppError::Security(
                "Refusing to operate on symlinked d3dx_user.ini".to_string(),
            ));
        }
    }
    Ok(user_ini)
}

pub(super) fn mods_dir_prefix(mods_path: &Path) -> String {
    mods_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(normalize_segment_ignoring_disabled)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "mods".to_string())
}

/// Parse `[Constants]` `$\<mods_dir>\<rel_mod_path>\...\<ini>\<var> = <val>` lines.
pub(super) fn parse_constants_entry(
    raw_line: &str,
    expected_mods_dir: &str,
) -> Option<(Vec<String>, String, String, String, String)> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('[') {
        return None;
    }
    let (lhs_raw, rhs_raw) = trimmed.split_once('=')?;
    let lhs = lhs_raw.trim();
    let value = super::super::syntax::strip_3dmigoto_comment(rhs_raw).to_string();
    let body = lhs.strip_prefix("$\\").or_else(|| lhs.strip_prefix("$/"))?;
    let normalized_slashes = body.replace('/', "\\");
    let parts: Vec<&str> = normalized_slashes.split('\\').collect();
    if parts.len() < 3 {
        return None;
    }
    if normalize_segment_ignoring_disabled(parts[0]) != expected_mods_dir {
        return None;
    }
    let var_name = parts.last()?.trim().to_string();
    if var_name.is_empty() {
        return None;
    }
    let ini_rel = parts[1..parts.len() - 1].join("\\");
    let normalized_middle: Vec<String> = parts[1..parts.len() - 1]
        .iter()
        .map(|p| normalize_segment_ignoring_disabled(p))
        .collect();
    Some((normalized_middle, ini_rel, var_name, value, lhs.to_string()))
}
