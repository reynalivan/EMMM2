use std::path::{Path, PathBuf};

pub(crate) fn has_hidden_path_component(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str().to_string_lossy().starts_with('.'))
}

pub(crate) fn rebase_path(mut path: PathBuf, rewrites: &[(PathBuf, PathBuf)]) -> PathBuf {
    for (old_path, new_path) in rewrites {
        if let Ok(suffix) = path.strip_prefix(old_path) {
            path = if suffix.as_os_str().is_empty() {
                new_path.clone()
            } else {
                new_path.join(suffix)
            };
        }
    }
    path
}

/// Align Windows namespaces lexically while preserving native filesystem names.
/// Historical rename sources may no longer exist, so they cannot be canonicalized.
pub(crate) fn physical_namespace_path(path: &Path) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let absolute = std::path::absolute(path)?;
        let mut components = absolute.components();
        let Some(Component::Prefix(prefix)) = components.next() else {
            return Ok(absolute);
        };
        let mut root = match prefix.kind() {
            Prefix::Disk(drive) => PathBuf::from(format!(r"\\?\{}:\", char::from(drive))),
            Prefix::UNC(server, share) => {
                let mut root = std::ffi::OsString::from(r"\\?\UNC\");
                root.push(server);
                root.push(r"\");
                root.push(share);
                root.push(r"\");
                PathBuf::from(root)
            }
            _ => return Ok(absolute),
        };
        root.extend(components.filter(|component| !matches!(component, Component::RootDir)));
        Ok(root)
    }
    #[cfg(not(windows))]
    {
        Ok(path.to_path_buf())
    }
}

pub(crate) fn canonical_collection_path_key(
    folder_path: &str,
    mods_path: Option<&str>,
) -> Option<String> {
    let resolved = resolve_collection_path(folder_path, mods_path)?;
    Some(canonical_path_key_for_path(&resolved))
}

pub(crate) fn canonical_path_key_for_path(path: &Path) -> String {
    let path = normalize_verbatim_path(path);
    // Built into one buffer: `Components` already normalizes, so the previous
    // `normalize_path(path).components()` allocated a whole `PathBuf` only to
    // re-iterate it, then a `Vec<String>` only to `join` it away.
    let mut key = String::with_capacity(path.as_os_str().len());
    for component in path.components() {
        if !key.is_empty() {
            key.push('/');
        }
        let raw = component.as_os_str().to_string_lossy();
        let normalized =
            crate::modules::workspace::domain::normalizer::normalize_display_name(&raw);
        key.extend(normalized.chars().map(|ch| ch.to_ascii_lowercase()));
    }
    key
}

/// Physical location spelling, not a logical enabled/disabled alias or filesystem identity.
pub(crate) fn exact_location_key_for_path(path: &Path) -> String {
    let path = normalize_verbatim_path(path);
    let mut key = String::with_capacity(path.as_os_str().len());
    for component in path.components() {
        if !key.is_empty() {
            key.push('/');
        }
        key.extend(
            component
                .as_os_str()
                .to_string_lossy()
                .chars()
                .map(|ch| ch.to_ascii_lowercase()),
        );
    }
    key
}

fn normalize_verbatim_path(path: &Path) -> PathBuf {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let display_path = if let Some(unc_path) = normalized.strip_prefix("//?/UNC/") {
        format!("//{unc_path}")
    } else if let Some(path) = normalized.strip_prefix("//?/") {
        path.to_string()
    } else {
        normalized
    };

    PathBuf::from(display_path)
}

pub(crate) fn canonical_name_key(value: &str) -> String {
    crate::modules::workspace::domain::normalizer::normalize_display_name(value)
        .to_ascii_lowercase()
}

pub(crate) fn names_equal_by_key(left: &str, right: &str) -> bool {
    // Compare without allocating either key.
    crate::modules::workspace::domain::normalizer::normalize_display_name(left)
        .eq_ignore_ascii_case(
            &crate::modules::workspace::domain::normalizer::normalize_display_name(right),
        )
}

pub fn folder_path_key(folder_path: &str, mods_path: Option<&str>) -> String {
    canonical_collection_path_key(folder_path, mods_path)
        .unwrap_or_else(|| canonical_path_key_for_path(Path::new(folder_path)))
}

pub(crate) fn resolve_collection_path(
    folder_path: &str,
    mods_path: Option<&str>,
) -> Option<PathBuf> {
    let path = Path::new(folder_path);
    if path.is_absolute() {
        return Some(normalize_path(path));
    }

    let mods_root = mods_path.map(Path::new)?;
    Some(normalize_path(&mods_root.join(path)))
}

pub(crate) fn path_file_name_lossy(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
}

pub(crate) fn path_starts_with_key(path: &str, prefix: &str, mods_path: Option<&str>) -> bool {
    strip_path_prefix_preserve_display(path, prefix, mods_path).is_some()
}

pub(crate) fn is_same_parent_toggle_rename_in_root(
    normalized_mods_root: &Path,
    old_path: &Path,
    new_path: &Path,
) -> bool {
    let (Ok(old), Ok(new)) = (
        physical_namespace_path(old_path),
        physical_namespace_path(new_path),
    ) else {
        return false;
    };
    old.starts_with(normalized_mods_root)
        && new.starts_with(normalized_mods_root)
        && old.parent() == new.parent()
        && folder_path_key(
            &old.strip_prefix(normalized_mods_root)
                .unwrap_or(&old)
                .to_string_lossy(),
            None,
        ) == folder_path_key(
            &new.strip_prefix(normalized_mods_root)
                .unwrap_or(&new)
                .to_string_lossy(),
            None,
        )
}

pub(crate) fn strip_path_prefix_preserve_display(
    path: &str,
    prefix: &str,
    mods_path: Option<&str>,
) -> Option<String> {
    let path_components = normalized_components(path, mods_path);
    let prefix_components = normalized_components(prefix, mods_path);
    if prefix_components.is_empty() || prefix_components.len() > path_components.len() {
        return None;
    }

    let matches_prefix = path_components.iter().zip(prefix_components.iter()).all(
        |(path_component, prefix_component)| {
            canonical_name_key(path_component) == canonical_name_key(prefix_component)
        },
    );
    if !matches_prefix {
        return None;
    }

    Some(path_components[prefix_components.len()..].join("/"))
}

fn normalize_path(path: &Path) -> PathBuf {
    path.components().collect()
}

fn normalized_components(path: &str, mods_path: Option<&str>) -> Vec<String> {
    let resolved =
        resolve_collection_path(path, mods_path).unwrap_or_else(|| normalize_path(Path::new(path)));

    resolved
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect()
}

/// A path expressed relative to the mods root, falling back to the input.
///
/// Written as an inline `strip_prefix(..).ok().map(..).unwrap_or_else(..)`
/// chain at seven sites, almost always twice in a row for an old/new pair.
pub fn relative_to_root(path: &str, mods_root: &Path) -> String {
    Path::new(path)
        .strip_prefix(mods_root)
        .map(|relative| relative.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string())
}

/// Exclusive upper and inclusive lower bounds for an index-friendly B-tree
/// prefix range (`folder_path_key >= lower AND folder_path_key < upper`).
pub fn descendant_path_key_bounds(key: &str) -> (String, String) {
    (format!("{key}/"), format!("{key}0"))
}

/// A normalized folder key followed by each ancestor key, deepest first.
pub fn key_and_ancestors(key: &str) -> impl Iterator<Item = &str> {
    std::iter::successors((!key.is_empty()).then_some(key), |current| {
        current
            .rsplit_once('/')
            .map(|(parent, _)| parent)
            .filter(|parent| !parent.is_empty())
    })
}

fn is_non_symlink_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| {
        !crate::platform::fs::file_utils::is_reparse_or_symlink(&meta) && meta.is_dir()
    })
}

fn is_contained_in_base(base: &Path, candidate: &Path) -> bool {
    let (Ok(canonical_base), Ok(canonical_candidate)) =
        (base.canonicalize(), candidate.canonicalize())
    else {
        return false;
    };
    canonical_candidate.starts_with(&canonical_base)
}

/// Resolves a relative directory path beneath `base` segment-by-segment, falling
/// back at any segment to a case/DISABLED-prefix equivalent directory on disk.
pub fn resolve_relative_dir_with_disabled_fallback(base: &Path, sub_path: &str) -> Option<PathBuf> {
    let trimmed = sub_path.trim();
    if trimmed.is_empty() {
        return is_non_symlink_dir(base).then(|| base.to_path_buf());
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return None;
    }
    if Path::new(trimmed).components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_)
        )
    }) {
        return None;
    }

    let mut current = base.to_path_buf();
    let mut direct_ok = true;
    for segment in trimmed.split(['/', '\\']) {
        let segment = segment.trim();
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return None;
        }
        let next = current.join(segment);
        if !is_non_symlink_dir(&next) {
            direct_ok = false;
            break;
        }
        current = next;
    }
    if direct_ok {
        return is_contained_in_base(base, &current).then_some(current);
    }

    let mut current = base.to_path_buf();
    for segment in trimmed.split(['/', '\\']) {
        let segment = segment.trim();
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return None;
        }
        let exact = current.join(segment);
        if is_non_symlink_dir(&exact) {
            current = exact;
            continue;
        }

        let disabled_needle = format!("{}{}", crate::DISABLED_PREFIX, segment);
        let segment_key = canonical_name_key(segment);
        let mut fallback_match: Option<PathBuf> = None;
        let mut exact_ci_or_disabled: Option<PathBuf> = None;
        for entry in std::fs::read_dir(&current).ok()?.flatten() {
            let entry_path = entry.path();
            if !is_non_symlink_dir(&entry_path) {
                continue;
            }
            let entry_name = entry.file_name().to_string_lossy().into_owned();
            if entry_name.eq_ignore_ascii_case(segment)
                || entry_name.eq_ignore_ascii_case(&disabled_needle)
            {
                exact_ci_or_disabled = Some(entry_path);
                break;
            }
            if fallback_match.is_none() && canonical_name_key(&entry_name) == segment_key {
                fallback_match = Some(entry_path);
            }
        }
        current = exact_ci_or_disabled.or(fallback_match)?;
    }

    is_contained_in_base(base, &current).then_some(current)
}

#[cfg(test)]
mod tests {
    use super::{
        canonical_collection_path_key, canonical_name_key, canonical_path_key_for_path,
        exact_location_key_for_path, names_equal_by_key, path_starts_with_key,
        strip_path_prefix_preserve_display,
    };
    use std::path::Path;

    #[test]
    fn canonical_collection_path_key_matches_relative_and_absolute_unicode_paths() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mods_root = temp.path().join("Mods");
        let unicode_relative = std::path::Path::new("캐릭터").join("日本語MOD");
        let unicode_absolute = mods_root.join(&unicode_relative);
        std::fs::create_dir_all(&unicode_absolute).expect("create unicode path");

        let mods_root_str = mods_root.to_string_lossy().to_string();
        let relative_key = canonical_collection_path_key(
            &unicode_relative.to_string_lossy(),
            Some(&mods_root_str),
        )
        .expect("relative key");
        let absolute_key = canonical_collection_path_key(
            &unicode_absolute.to_string_lossy(),
            Some(&mods_root_str),
        )
        .expect("absolute key");

        assert_eq!(relative_key, absolute_key);
        assert!(relative_key.contains("캐릭터"));
        assert!(relative_key.contains("日本語"));
        assert!(relative_key.contains("mod"));
    }

    #[test]
    fn exact_locations_preserve_disabled_spellings_and_parent_namespace() {
        let enabled = exact_location_key_for_path(Path::new("C:/Mods/Alice/Skin"));
        let disabled_parent = exact_location_key_for_path(Path::new("C:/Mods/DISABLED Alice/Skin"));
        let disabled_child = exact_location_key_for_path(Path::new("C:/Mods/Alice/DISABLED Skin"));
        assert_ne!(enabled, disabled_parent);
        assert_ne!(enabled, disabled_child);
        assert_ne!(disabled_parent, disabled_child);
        assert_ne!(
            exact_location_key_for_path(Path::new("C:/Mods/DISABLED Alice")),
            exact_location_key_for_path(Path::new("C:/Mods/DISABLED DISABLED Alice")),
        );
    }

    #[test]
    fn exact_locations_normalize_windows_verbatim_separators_and_ascii_case() {
        assert_eq!(
            exact_location_key_for_path(Path::new(r"C:\Mods\DISABLED Alice")),
            exact_location_key_for_path(Path::new(r"\\?\c:\mods\DISABLED alice")),
        );
        assert_eq!(
            exact_location_key_for_path(Path::new(r"\\Server\Share\Mods\DISABLED Alice")),
            exact_location_key_for_path(Path::new(r"\\?\UNC\server\share\mods\DISABLED alice")),
        );
        assert_eq!(
            exact_location_key_for_path(Path::new("C:/Mods/Alice")),
            exact_location_key_for_path(Path::new(r"c:\mods\ALICE")),
        );
    }

    #[test]
    fn canonical_path_key_only_folds_ascii_case() {
        let path = std::path::Path::new("C:\\Mods\\CHARACTER\\한글모드");
        let key = canonical_path_key_for_path(path);

        assert!(key.contains("character"));
        assert!(key.contains("한글모드"));
        assert!(!key.contains("CHARACTER"));
    }

    #[test]
    fn canonical_path_key_treats_windows_verbatim_and_regular_paths_as_equal() {
        let regular = canonical_path_key_for_path(std::path::Path::new(r"C:\Mods\Alice"));
        let verbatim = canonical_path_key_for_path(std::path::Path::new(r"\\?\C:\Mods\Alice"));

        assert_eq!(verbatim, regular);
    }

    #[test]
    fn canonical_name_key_preserves_unicode_characters() {
        let key = canonical_name_key("한글_日本語_中文_MOD");
        assert!(key.contains("한글_日本語_中文"));
        assert!(key.ends_with("_mod"));
    }

    #[test]
    fn names_equal_by_key_only_folds_ascii_case() {
        assert!(names_equal_by_key("Preset_日本語", "preset_日本語"));
        assert!(names_equal_by_key("한글MOD", "한글mod"));
        assert!(!names_equal_by_key("한글모드", "일본어모드"));
    }

    #[test]
    fn path_prefix_compare_only_folds_ascii_case() {
        assert!(path_starts_with_key(
            "한국Character/日本語모드/VariantA",
            "한국character/日本語모드",
            None,
        ));
        assert!(!path_starts_with_key(
            "한국Character/日本語모드/VariantA",
            "다른Character/日本語모드",
            None,
        ));
    }

    #[test]
    fn strip_path_prefix_preserves_unicode_display_segments() {
        let suffix = strip_path_prefix_preserve_display(
            "한국Character/日本語모드/VariantA",
            "한국character/日本語모드",
            None,
        )
        .expect("unicode suffix");

        assert_eq!(suffix, "VariantA");
    }

    #[test]
    fn resolve_relative_dir_rejects_parent_and_absolute_paths() {
        let temp = tempfile::tempdir().expect("tempdir");
        let base = temp.path().join("Mods");
        let outside = temp.path().join("Outside");
        std::fs::create_dir_all(base.join("Alice")).expect("create Alice");
        std::fs::create_dir_all(&outside).expect("create Outside");

        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "../Outside").is_none());
        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "..\\Outside").is_none());
        assert!(
            super::resolve_relative_dir_with_disabled_fallback(&base, "Alice/../../Outside")
                .is_none()
        );
        assert!(super::resolve_relative_dir_with_disabled_fallback(
            &base,
            &outside.to_string_lossy(),
        )
        .is_none());
        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "/etc").is_none());
        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, r"\Windows").is_none());
        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "Alice").is_some());
    }

    #[cfg(unix)]
    #[test]
    fn resolve_relative_dir_rejects_symlinks() {
        let temp = tempfile::tempdir().expect("tempdir");
        let base = temp.path().join("Mods");
        let outside = temp.path().join("Outside");
        std::fs::create_dir_all(&base).expect("create base");
        std::fs::create_dir_all(outside.join("Nested")).expect("create outside nested");
        std::os::unix::fs::symlink(&outside, base.join("Link")).expect("create symlink");

        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "Link").is_none());
        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "Link/Nested").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn resolve_relative_dir_rejects_directory_junctions() {
        let temp = tempfile::tempdir().expect("tempdir");
        let base = temp.path().join("Mods");
        let outside = temp.path().join("Outside");
        let link = base.join("Link");
        std::fs::create_dir_all(&base).expect("create base");
        std::fs::create_dir_all(outside.join("Nested")).expect("create outside nested");

        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .status()
            .expect("run mklink /J");
        assert!(status.success(), "mklink /J failed");

        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "Link").is_none());
        assert!(super::resolve_relative_dir_with_disabled_fallback(&base, "Link/Nested").is_none());
    }
}
