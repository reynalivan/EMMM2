use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) struct ActiveFileEntry<'a> {
    pub path: PathBuf,
    pub file_name: String,
    pub entry: &'a fs::DirEntry,
}

fn is_reparse_point(entry: &fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        entry
            .metadata()
            .is_ok_and(|meta| (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = entry;
        false
    }
}

/// Walks active (non-hidden, non-disabled, non-symlink) files under an already-canonicalized root.
/// Calls `canonicalize()` only for reparse-point directories (e.g. NTFS junctions) to avoid
/// per-directory handle opens while still preventing directory cycles.
pub(super) fn walk_active_tree(
    canonical_root: &Path,
    max_entries: usize,
    skip_core_disabled_prefix: bool,
    mut should_descend: impl FnMut(&Path) -> bool,
    mut on_file: impl FnMut(ActiveFileEntry<'_>),
) {
    let mut stack = vec![canonical_root.to_path_buf()];
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    visited_dirs.insert(canonical_root.to_path_buf());
    let mut visited = 0_usize;

    'outer: while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > max_entries {
                break 'outer;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let name_str = entry.file_name().to_string_lossy().into_owned();
            let is_core_disabled = skip_core_disabled_prefix
                && name_str
                    .get(..8)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("disabled"));
            if name_str.starts_with('.') || is_disabled_folder(&name_str) || is_core_disabled {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                if !should_descend(&path) {
                    continue;
                }
                if is_reparse_point(&entry) {
                    let canonical_dir = path.canonicalize().unwrap_or_else(|_| path.clone());
                    if !visited_dirs.insert(canonical_dir) {
                        continue;
                    }
                }
                stack.push(path);
                continue;
            }
            if ft.is_file() {
                on_file(ActiveFileEntry {
                    path,
                    file_name: name_str,
                    entry: &entry,
                });
            }
        }
    }
}
