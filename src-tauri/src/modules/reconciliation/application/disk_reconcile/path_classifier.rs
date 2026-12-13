use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn top_level_root_from_path(path: &Path, mods_path: &Path) -> Option<String> {
    let path = crate::shared::path_key::physical_namespace_path(path).ok()?;
    let mods_path = crate::shared::path_key::physical_namespace_path(mods_path).ok()?;
    let relative = path.strip_prefix(&mods_path).ok()?;
    let first = relative.components().next()?;
    let value = first.as_os_str().to_string_lossy().to_string();
    if value.is_empty() || value.starts_with('.') {
        return None;
    }
    Some(value)
}

pub fn is_thumbnail_path(path: &Path) -> bool {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(crate::platform::images::preview_visibility::VISIBILITY_FILE))
    {
        return true;
    }
    let Some(ext) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    crate::platform::images::IMAGE_EXTENSIONS.contains(&lower.as_str())
}

pub fn is_runtime_relevant_file(path: &Path) -> bool {
    let Some(file_name) = path.file_name().and_then(|value| value.to_str()) else {
        return false;
    };

    if file_name.eq_ignore_ascii_case("d3dx.ini") {
        return true;
    }

    let Some(ext) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };

    ext.eq_ignore_ascii_case("ini")
}

pub fn collect_changed_roots(mods_path: &Path, changed_paths: &[String]) -> Vec<String> {
    let mut roots = BTreeSet::new();

    for changed_path in changed_paths {
        let path = PathBuf::from(changed_path);
        if let Some(root) = top_level_root_from_path(&path, mods_path) {
            roots.insert(root);
        }
    }

    roots.into_iter().collect()
}

pub fn collect_thumbnail_roots(mods_path: &Path, changed_paths: &[String]) -> Vec<String> {
    let mut roots = BTreeSet::new();

    for changed_path in changed_paths {
        let path = PathBuf::from(changed_path);
        if !is_thumbnail_path(&path) {
            continue;
        }

        if let Some(root) = top_level_root_from_path(&path, mods_path) {
            roots.insert(root);
        }
    }

    roots.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::{collect_changed_roots, collect_thumbnail_roots, is_runtime_relevant_file};
    use std::path::Path;

    #[test]
    fn only_effective_ini_files_are_runtime_relevant() {
        assert!(is_runtime_relevant_file(Path::new("E:/Importer/d3dx.ini")));
        assert!(is_runtime_relevant_file(Path::new(
            "E:/Mods/Alice/Blue/mod.ini"
        )));
        assert!(!is_runtime_relevant_file(Path::new(
            "E:/Mods/Alice/Blue/info.json"
        )));
        assert!(!is_runtime_relevant_file(Path::new(
            "E:/Mods/Alice/Blue/notes.txt"
        )));
    }

    #[test]
    fn changed_roots_collect_top_level_roots() {
        let roots = collect_changed_roots(
            Path::new("E:/Mods"),
            &[
                "E:/Mods/Alice/Blue/mod.ini".to_string(),
                "E:/Mods/Alice/Green".to_string(),
                "E:/Mods/Bob".to_string(),
            ],
        );

        assert_eq!(roots, vec!["Alice".to_string(), "Bob".to_string()]);
    }

    #[test]
    fn physical_root_names_keep_trailing_spaces() {
        assert_eq!(
            collect_changed_roots(
                Path::new("E:/Mods"),
                &["E:/Mods/Alice /mod.ini".to_string()]
            ),
            vec!["Alice ".to_string()]
        );
    }

    #[cfg(windows)]
    #[test]
    fn changed_roots_accept_canonical_events_with_regular_configured_root() {
        let roots = collect_changed_roots(
            Path::new(r"C:\Mods"),
            &[r"\\?\C:\Mods\Alice. \DISABLED A".to_string()],
        );
        assert_eq!(roots, vec!["Alice. ".to_string()]);
        assert!(collect_changed_roots(
            Path::new(r"C:\Mods"),
            &[r"\\?\C:\ModsOther\Alice\A".to_string()]
        )
        .is_empty());
    }

    #[test]
    fn thumbnail_roots_only_collect_image_roots() {
        let roots = collect_thumbnail_roots(
            Path::new("E:/Mods"),
            &[
                "E:/Mods/Alice/Blue/thumb.png".to_string(),
                "E:/Mods/Alice/Blue/mod.ini".to_string(),
                "E:/Mods/Bob/Red/poster.webp".to_string(),
                "E:/Mods/Charlie/Green/anim.gif".to_string(),
                "E:/Mods/Delta/Yellow/.emmm-preview-visibility.json".to_string(),
            ],
        );

        assert_eq!(
            roots,
            vec![
                "Alice".to_string(),
                "Bob".to_string(),
                "Charlie".to_string(),
                "Delta".to_string(),
            ]
        );
    }
}
