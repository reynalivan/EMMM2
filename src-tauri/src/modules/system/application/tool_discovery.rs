//! Auto-discovery of `.exe` utility tools bundled inside a game's `mods_root`,
//! linked to their deepest enclosing mod folder and filtered by a per-game blacklist.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

const MAX_TOOL_SCAN_ENTRIES: usize = 12_000;
const MAX_TOOL_SCAN_DEPTH: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DiscoveredInModToolDto {
    pub exe_path: String,
    pub display_name: String,
    pub parent_mod_path: Option<String>,
    pub parent_mod_name: Option<String>,
    pub is_blacklisted: bool,
}

fn normalize_key(raw: &str) -> String {
    raw.trim().replace('\\', "/").to_ascii_lowercase()
}

fn find_deepest_mod_parent(exe_path: &Path, mods_root: &Path) -> Option<PathBuf> {
    let mut cur = exe_path.parent()?;
    while cur.starts_with(mods_root) && cur != mods_root {
        if let Ok(entries) = std::fs::read_dir(cur) {
            let has_ini = entries.flatten().any(|e| {
                e.path().is_file()
                    && e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("ini"))
            });
            if has_ini {
                return Some(cur.to_path_buf());
            }
        }
        cur = cur.parent()?;
    }
    None
}

/// Scan `mods_root` for bundled `.exe` tools, associating each with its deepest mod folder
/// and marking any entries present in the per-game `blacklist`.
pub fn discover_in_mod_tools(
    mods_root: &Path,
    blacklist: &[String],
) -> Vec<DiscoveredInModToolDto> {
    if !mods_root.is_dir() {
        return Vec::new();
    }
    let blocked: BTreeSet<String> = blacklist.iter().map(|s| normalize_key(s)).collect();
    let mut found = Vec::new();

    for entry in WalkDir::new(mods_root)
        .max_depth(MAX_TOOL_SCAN_DEPTH)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            !name.starts_with('.')
                && !name.eq_ignore_ascii_case(".backup")
                && !name.eq_ignore_ascii_case("shaderfixes")
        })
        .flatten()
        .take(MAX_TOOL_SCAN_ENTRIES)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            continue;
        }
        let exe_str = path.to_string_lossy().into_owned();
        let norm_exe = normalize_key(&exe_str);
        let rel_norm = path
            .strip_prefix(mods_root)
            .ok()
            .map(|p| normalize_key(&p.to_string_lossy()))
            .unwrap_or_default();
        let is_blacklisted =
            blocked.contains(&norm_exe) || (!rel_norm.is_empty() && blocked.contains(&rel_norm));
        let display_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("tool")
            .to_string();
        let parent_mod = find_deepest_mod_parent(path, mods_root);
        let parent_mod_path = parent_mod
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned());
        let parent_mod_name = parent_mod
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned());

        found.push(DiscoveredInModToolDto {
            exe_path: exe_str,
            display_name,
            parent_mod_path,
            parent_mod_name,
            is_blacklisted,
        });
    }

    found.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn discovers_exe_tools_links_parent_mod_and_applies_blacklist() {
        let dir = TempDir::new().unwrap();
        let mod_dir = dir.path().join("Ayaka").join("SkinWithHelper");
        let tools_dir = mod_dir.join("helper");
        fs::create_dir_all(&tools_dir).unwrap();
        fs::write(mod_dir.join("mod.ini"), "[TextureOverride]\n").unwrap();
        let exe = tools_dir.join("ToggleHelper.exe");
        fs::write(&exe, b"MZ").unwrap();

        let tools = discover_in_mod_tools(
            dir.path(),
            &["ayaka/skinwithhelper/helper/togglehelper.exe".into()],
        );
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].display_name, "ToggleHelper");
        assert_eq!(tools[0].parent_mod_name.as_deref(), Some("SkinWithHelper"));
        assert!(tools[0].is_blacklisted);
    }
}
