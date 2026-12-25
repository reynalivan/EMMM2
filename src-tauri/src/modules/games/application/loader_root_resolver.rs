//! Smart 3DMigoto/XXMI loader root resolver and invalid single-mod folder guards.
//!
//! Resolves user-selected paths (file inside loader, `Mods/` child, or parent wrapper)
//! to a canonical loader root containing `Mods/`, `ShaderFixes/`, and an installation marker.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const INSTALLATION_MARKERS: [&str; 3] = ["d3d11.dll", "d3dx.ini", "d3dx_user.ini"];
const KNOWN_LOADER_CHILDREN: [&str; 6] = ["ZZMI", "GIMI", "SRMI", "WWMI", "HIMI", "XXMI"];
const IGNORED_RUNTIME_FOLDERS: [&str; 1] = ["jiggleforgeshaderfix"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LoaderRootResolution {
    pub requested_path: String,
    pub resolved_path: String,
    pub is_valid: bool,
    pub was_corrected: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum InvalidModTargetReason {
    LoaderRoot,
    ModsRoot,
    RuntimeFolder,
    ManagerContainer,
}

/// Returns true when `path` looks like an XXMI/3DMigoto loader root.
pub fn is_loader_root(path: &Path) -> bool {
    if !path.is_dir() || !path.join("Mods").is_dir() || !path.join("ShaderFixes").is_dir() {
        return false;
    }
    path.join("Core").is_dir()
        || INSTALLATION_MARKERS
            .iter()
            .any(|marker| path.join(marker).is_file())
}

/// Resolves a user-supplied path to a valid loader root if one exists nearby.
pub fn resolve_loader_root(requested_path: &str) -> LoaderRootResolution {
    let trimmed = requested_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return LoaderRootResolution {
            requested_path: String::new(),
            resolved_path: String::new(),
            is_valid: false,
            was_corrected: false,
            reason: "Path is empty.".to_string(),
        };
    }

    let raw = PathBuf::from(trimmed);
    let start = if raw.is_file() {
        raw.parent().map(Path::to_path_buf).unwrap_or(raw)
    } else {
        raw
    };

    if !start.is_dir() {
        let display = start.to_string_lossy().into_owned();
        return LoaderRootResolution {
            requested_path: display.clone(),
            resolved_path: display,
            is_valid: false,
            was_corrected: false,
            reason: "Selected folder does not exist.".to_string(),
        };
    }

    let normalized_start = start.canonicalize().unwrap_or_else(|_| start.clone());
    let mut visited = HashSet::new();

    for candidate in candidate_roots(&normalized_start) {
        let normalized = candidate.canonicalize().unwrap_or(candidate);
        let key = normalized.to_string_lossy().to_ascii_lowercase();
        if !visited.insert(key) || !is_loader_root(&normalized) {
            continue;
        }
        let corrected = normalized != normalized_start;
        return LoaderRootResolution {
            requested_path: start.to_string_lossy().into_owned(),
            resolved_path: normalized.to_string_lossy().into_owned(),
            is_valid: true,
            was_corrected: corrected,
            reason: if corrected {
                "Found your mod loader folder automatically.".to_string()
            } else {
                "Mod loader folder looks good.".to_string()
            },
        };
    }

    let display = start.to_string_lossy().into_owned();
    LoaderRootResolution {
        requested_path: display.clone(),
        resolved_path: display,
        is_valid: false,
        was_corrected: false,
        reason: "Couldn't find a mod loader folder here. Pick your game's XXMI/3DMigoto folder."
            .to_string(),
    }
}

/// Checks whether a dropped folder is a container/root rather than a single mod folder.
pub fn classify_invalid_mod_target(path: &Path) -> Option<InvalidModTargetReason> {
    if is_loader_root(path) {
        return Some(InvalidModTargetReason::LoaderRoot);
    }

    let name = path.file_name()?.to_string_lossy();
    let lower = name.to_ascii_lowercase();

    if lower == "mods" && path.parent().is_some_and(is_loader_root) {
        return Some(InvalidModTargetReason::ModsRoot);
    }
    if IGNORED_RUNTIME_FOLDERS.contains(&lower.as_str()) {
        return Some(InvalidModTargetReason::RuntimeFolder);
    }
    if lower == "_managed_"
        || lower
            .strip_prefix("group_")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    {
        return Some(InvalidModTargetReason::ManagerContainer);
    }
    None
}

fn candidate_roots(start: &Path) -> Vec<PathBuf> {
    let mut out = vec![start.to_path_buf()];
    for child in KNOWN_LOADER_CHILDREN {
        let candidate = start.join(child);
        if candidate.is_dir() {
            out.push(candidate);
        }
    }
    let mut cursor = start.parent();
    while let Some(parent) = cursor {
        out.push(parent.to_path_buf());
        cursor = parent.parent();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn make_fake_loader(root: &Path) {
        fs::create_dir_all(root.join("Mods")).unwrap();
        fs::create_dir_all(root.join("ShaderFixes")).unwrap();
        fs::write(root.join("d3dx.ini"), b"").unwrap();
    }

    #[test]
    fn resolves_self_child_mods_parent_and_quoted_file() {
        let dir = TempDir::new().unwrap();
        let loader = dir.path().join("ZZMI");
        make_fake_loader(&loader);

        let direct = resolve_loader_root(&loader.to_string_lossy());
        assert!(direct.is_valid && !direct.was_corrected);

        let from_mods = resolve_loader_root(&loader.join("Mods").to_string_lossy());
        assert!(from_mods.is_valid && from_mods.was_corrected);

        let from_parent = resolve_loader_root(&dir.path().to_string_lossy());
        assert!(from_parent.is_valid && from_parent.was_corrected);

        let quoted_file = format!("\"{}\"", loader.join("d3dx.ini").to_string_lossy());
        let from_file = resolve_loader_root(&quoted_file);
        assert!(from_file.is_valid);
    }

    #[test]
    fn rejects_invalid_single_mod_targets() {
        let dir = TempDir::new().unwrap();
        let loader = dir.path().join("ZZMI");
        make_fake_loader(&loader);

        assert_eq!(
            classify_invalid_mod_target(&loader),
            Some(InvalidModTargetReason::LoaderRoot)
        );
        assert_eq!(
            classify_invalid_mod_target(&loader.join("Mods")),
            Some(InvalidModTargetReason::ModsRoot)
        );
        assert_eq!(
            classify_invalid_mod_target(&loader.join("Mods").join("_MANAGED_")),
            Some(InvalidModTargetReason::ManagerContainer)
        );
        assert_eq!(
            classify_invalid_mod_target(&loader.join("Mods").join("group_12")),
            Some(InvalidModTargetReason::ManagerContainer)
        );
        assert_eq!(
            classify_invalid_mod_target(&loader.join("Mods").join("JiggleForgeShaderFix")),
            Some(InvalidModTargetReason::RuntimeFolder)
        );
        assert_eq!(
            classify_invalid_mod_target(&loader.join("Mods").join("CoolSkin")),
            None
        );
    }
}
