use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Compact stat-only manifest recording every traversed directory mtime and
/// every tracked file's `(len, mtime_ns)` under a mod root.
///
/// Checking `is_fresh` issues only `metadata()` calls — zero `read_dir`, zero
/// recursive `WalkDir`, and zero file reads on cache hits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDirFileManifest {
    pub dirs: Vec<(String, i64)>,
    pub files: Vec<(String, u64, i64)>,
}

pub fn path_mtime_ns(path: &Path) -> Option<i64> {
    let meta = std::fs::metadata(path).ok()?;
    Some(metadata_mtime_ns(&meta))
}

pub fn metadata_mtime_ns(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

pub fn relative_slash_path(root: &Path, path: &Path) -> String {
    if path == root {
        return String::new();
    }
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

impl ModDirFileManifest {
    pub fn is_fresh(&self, mod_root: &Path) -> bool {
        if self.dirs.is_empty() {
            return false;
        }
        for (rel_dir, expected_mtime) in &self.dirs {
            if *expected_mtime <= 0 {
                return false;
            }
            let dir_path = if rel_dir.is_empty() {
                mod_root.to_path_buf()
            } else {
                mod_root.join(rel_dir)
            };
            let Ok(meta) = std::fs::metadata(&dir_path) else {
                return false;
            };
            if !meta.is_dir() || metadata_mtime_ns(&meta) != *expected_mtime {
                return false;
            }
        }
        for (rel_file, expected_len, expected_mtime) in &self.files {
            if *expected_mtime <= 0 {
                return false;
            }
            let Ok(meta) = std::fs::metadata(mod_root.join(rel_file)) else {
                return false;
            };
            if !meta.is_file()
                || meta.len() != *expected_len
                || metadata_mtime_ns(&meta) != *expected_mtime
            {
                return false;
            }
        }
        true
    }
}
