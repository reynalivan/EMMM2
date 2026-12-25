use crate::modules::workspace::domain::normalizer::{is_disabled_folder, normalize_display_name};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PackPartSummary {
    pub name: String,
    pub path: String,
    pub is_enabled: bool,
}

fn dir_contains_ini(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.file_type().is_ok_and(|ft| ft.is_file())
            && entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
    })
}

/// Detects multi-part pack folders (>= 2 direct child folders containing `.ini`
/// files and no root `merged.ini`).
pub fn detect_pack_parts(folder_path: &Path) -> Vec<PackPartSummary> {
    if folder_path.join("merged.ini").is_file() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(folder_path) else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !ft.is_dir() || crate::platform::fs::file_utils::is_reparse_or_symlink(&meta) {
            continue;
        }
        let raw_name = entry.file_name().to_string_lossy().into_owned();
        if raw_name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if !dir_contains_ini(&path) {
            continue;
        }
        let is_enabled = !is_disabled_folder(&raw_name);
        let name = if is_enabled {
            raw_name
        } else {
            // `is_disabled_folder` also matches `disabled`, `DISABLED_x` and multi-space
            // prefixes, so a fixed-width byte slice can panic or cut a character.
            let display = normalize_display_name(&raw_name).into_owned();
            if display.is_empty() {
                continue;
            }
            display
        };
        parts.push(PackPartSummary {
            name,
            path: path.to_string_lossy().into_owned(),
            is_enabled,
        });
    }
    if parts.len() < 2 {
        return Vec::new();
    }
    parts.sort_by_key(|part| part.name.to_lowercase());
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn detects_multipart_pack_and_skips_merged_mod() {
        let dir = TempDir::new().unwrap();
        let pack = dir.path().join("HeroPack");
        fs::create_dir_all(pack.join("Body")).unwrap();
        fs::create_dir_all(pack.join("DISABLED Hair")).unwrap();
        fs::write(pack.join("Body/body.ini"), b"; body").unwrap();
        fs::write(pack.join("DISABLED Hair/hair.ini"), b"; hair").unwrap();

        let parts = detect_pack_parts(&pack);
        assert_eq!(parts.len(), 2);
        assert!(parts[0].is_enabled);
        assert_eq!(parts[1].name, "Hair");
        assert!(!parts[1].is_enabled);

        fs::write(pack.join("merged.ini"), b"; master").unwrap();
        assert!(detect_pack_parts(&pack).is_empty());
    }

    #[test]
    fn disabled_prefix_variants_never_panic() {
        let dir = TempDir::new().unwrap();
        let pack = dir.path().join("Pack");
        for name in [
            "disabled",
            "disabledé",
            "DISABLED_Hair",
            "DISABLED   Coat",
            "Body",
        ] {
            fs::create_dir_all(pack.join(name)).unwrap();
            fs::write(pack.join(name).join("a.ini"), b"; a").unwrap();
        }

        let parts = detect_pack_parts(&pack);
        let names: Vec<_> = parts.iter().map(|part| part.name.as_str()).collect();
        assert!(names.contains(&"Hair"));
        assert!(names.contains(&"Coat"));
        assert!(names.contains(&"Body"));
        assert!(names.iter().all(|name| !name.is_empty()));
    }
}
