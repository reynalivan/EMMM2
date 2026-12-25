use crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning;
use crate::platform::fs::file_utils::is_reparse_or_symlink as is_symlink_or_reparse_point;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct EmptyModFolderEntry {
    pub path: String,
    pub relative_path: String,
    pub sidecar_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CleanEmptyFolderFailure {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct CleanEmptyFoldersResult {
    pub deleted_paths: Vec<String>,
    pub failed: Vec<CleanEmptyFolderFailure>,
    pub sync_warning: Option<CommittedMutationSyncWarning>,
}

/// Returns `true` for OS/EMMM sidecar metadata files that should not keep an otherwise empty folder alive.
pub fn is_sidecar_file_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower == "info.json"
        || lower == "desktop.ini"
        || lower == "thumbs.db"
        || lower == ".ds_store"
        || lower == ".emmm-preview-visibility.json"
        || lower.starts_with(".emmm")
}

fn relative_forward_slash(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Evaluate a directory cleanly while retaining accurate sidecar paths for both cleanable leaf and collapsed parent entries.
struct TreeEval {
    cleanable: bool,
    sidecars: Vec<String>,
    entries: Vec<EmptyModFolderEntry>,
}

fn evaluate_cleanable_tree(dir: &Path, mods_root: &Path) -> TreeEval {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return TreeEval {
            cleanable: false,
            sidecars: Vec::new(),
            entries: Vec::new(),
        };
    };

    let mut cleanable = true;
    let mut sidecars = Vec::new();
    let mut child_entries = Vec::new();
    let mut dir_children: Vec<(PathBuf, String)> = Vec::new();

    for entry in read_dir {
        let Ok(entry) = entry else {
            cleanable = false;
            continue;
        };
        let child_path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let Ok(meta) = std::fs::symlink_metadata(&child_path) else {
            cleanable = false;
            continue;
        };
        if is_symlink_or_reparse_point(&meta) {
            cleanable = false;
            continue;
        }
        if meta.is_dir() {
            if file_name.starts_with('.') {
                cleanable = false;
                continue;
            }
            dir_children.push((child_path, file_name));
            continue;
        }
        if is_sidecar_file_name(&file_name) {
            sidecars.push(file_name);
        } else {
            cleanable = false;
        }
    }

    for (child_path, child_name) in dir_children {
        let child_eval = evaluate_cleanable_tree(&child_path, mods_root);
        if child_eval.cleanable {
            let mut sorted_child_sidecars = child_eval.sidecars.clone();
            sorted_child_sidecars.sort();
            for rel_sidecar in &sorted_child_sidecars {
                sidecars.push(format!("{child_name}/{rel_sidecar}"));
            }
            child_entries.push(EmptyModFolderEntry {
                path: child_path.to_string_lossy().into_owned(),
                relative_path: relative_forward_slash(mods_root, &child_path),
                sidecar_files: sorted_child_sidecars,
            });
        } else {
            cleanable = false;
            child_entries.extend(child_eval.entries);
        }
    }

    sidecars.sort();
    TreeEval {
        cleanable,
        sidecars,
        entries: child_entries,
    }
}

/// Scan `mods_root` bottom-up for empty or sidecar-only directories safe to move to the OS Recycle Bin.
pub fn scan_empty_mod_folders_in_root(
    mods_root: &Path,
) -> Result<Vec<EmptyModFolderEntry>, AppError> {
    if !mods_root.exists() {
        return Err(AppError::NotFound(format!(
            "Game mods root does not exist: {}",
            mods_root.display()
        )));
    }
    if !mods_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Game mods root is not a directory: {}",
            mods_root.display()
        )));
    }

    let Ok(read_dir) = std::fs::read_dir(mods_root) else {
        return Err(AppError::Io(format!(
            "Could not read game mods root: {}",
            mods_root.display()
        )));
    };

    let mut results = Vec::new();
    for entry in read_dir {
        let Ok(entry) = entry else {
            continue;
        };
        let child_path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&child_path) else {
            continue;
        };
        if is_symlink_or_reparse_point(&meta) || !meta.is_dir() {
            continue;
        }
        let eval = evaluate_cleanable_tree(&child_path, mods_root);
        if eval.cleanable {
            results.push(EmptyModFolderEntry {
                path: child_path.to_string_lossy().into_owned(),
                relative_path: relative_forward_slash(mods_root, &child_path),
                sidecar_files: eval.sidecars,
            });
        } else {
            results.extend(eval.entries);
        }
    }

    results.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(results)
}

/// Returns `true` only if `dir` sits strictly inside `mods_root`, has no dot/symlink segments, and is currently empty/sidecar-only.
pub fn is_cleanable_empty_folder(dir: &Path, mods_root: &Path) -> Result<bool, AppError> {
    if dir == mods_root {
        return Ok(false);
    }
    let Ok(rel) = dir.strip_prefix(mods_root) else {
        return Ok(false);
    };
    if rel.as_os_str().is_empty()
        || rel.components().any(|component| match component {
            Component::Normal(part) => part.to_string_lossy().starts_with('.'),
            _ => true,
        })
    {
        return Ok(false);
    }
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return Ok(false);
    };
    if !meta.is_dir() || is_symlink_or_reparse_point(&meta) {
        return Ok(false);
    }
    Ok(evaluate_cleanable_tree(dir, mods_root).cleanable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scans_empty_and_sidecar_only_folders_while_protecting_assets_and_dot_dirs() {
        let dir = tempdir().unwrap();
        let mods_root = dir.path().join("Mods");
        std::fs::create_dir_all(&mods_root).unwrap();

        // Cleanable: completely empty folder
        let completely_empty = mods_root.join("CharA").join("CompletelyEmpty");
        std::fs::create_dir_all(&completely_empty).unwrap();

        // Cleanable: sidecar-only folder inside same character with a real active mod
        let sidecar_only = mods_root.join("CharA").join("SidecarOnly");
        std::fs::create_dir_all(&sidecar_only).unwrap();
        std::fs::write(sidecar_only.join("info.json"), "{}").unwrap();
        std::fs::write(sidecar_only.join("desktop.ini"), "[.ShellClassInfo]").unwrap();

        // Non-cleanable: active mod in CharA
        let real_mod = mods_root.join("CharA").join("RealMod");
        std::fs::create_dir_all(&real_mod).unwrap();
        std::fs::write(real_mod.join("mod.ini"), "[Constants]").unwrap();

        // Cleanable collapsed tree: EmptyChar/NestedEmpty -> should collapse to EmptyChar
        let nested_empty = mods_root.join("EmptyChar").join("NestedEmpty");
        std::fs::create_dir_all(&nested_empty).unwrap();
        std::fs::write(nested_empty.join(".emmm-preview-visibility.json"), "{}").unwrap();

        // Protected: parent holding a dot-prefixed system folder MUST NOT be marked cleanable
        let dot_protected_parent = mods_root.join("HasDotFolder");
        std::fs::create_dir_all(dot_protected_parent.join(".SystemShader")).unwrap();
        std::fs::create_dir_all(mods_root.join(".emmm_data")).unwrap();

        // Non-cleanable: nested asset inside subfolder blocks parent & subfolder
        let texture_only = mods_root.join("HasTexture").join("Sub");
        std::fs::create_dir_all(&texture_only).unwrap();
        std::fs::write(texture_only.join("diffuse.dds"), "DDS").unwrap();

        let entries = scan_empty_mod_folders_in_root(&mods_root).unwrap();
        let rels: Vec<&str> = entries.iter().map(|e| e.relative_path.as_str()).collect();
        assert_eq!(
            rels,
            vec!["CharA/CompletelyEmpty", "CharA/SidecarOnly", "EmptyChar",]
        );
        assert_eq!(
            entries[1].sidecar_files,
            vec!["desktop.ini".to_string(), "info.json".to_string()]
        );
        assert_eq!(
            entries[2].sidecar_files,
            vec!["NestedEmpty/.emmm-preview-visibility.json".to_string()]
        );
        assert!(!is_cleanable_empty_folder(&mods_root, &mods_root).unwrap());
        assert!(!is_cleanable_empty_folder(&dot_protected_parent, &mods_root).unwrap());
        assert!(!is_cleanable_empty_folder(&real_mod, &mods_root).unwrap());
        assert!(is_cleanable_empty_folder(&sidecar_only, &mods_root).unwrap());
    }
}
