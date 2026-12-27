//! Authoritative zero-I/O policy for mod folder names, `DISABLED` prefixes,
//! disabled ancestors, and system (`.`) mods.
//!
//! Filesystem truth: a folder name starting with `DISABLED` (canonical
//! `DISABLED ` or legacy `DISABLED_`/`DISABLED-`) is disabled, and any
//! path component starting with `.` is a system mod.

use std::path::{Component, Path};
use std::sync::LazyLock;

use regex::Regex;

use crate::shared::path_key::has_hidden_path_component;

/// Leading word every DISABLED spelling shares, used as a cheap regex prefilter.
const DISABLED_WORD: &str = "disabled";

/// 3DMigoto package configs exclude `DISABLED*`, not only `DISABLED `.
static DISABLED_DETECT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^disabled[\s_-]*").expect("valid disabled regex"));

/// Check if a single folder name carries a canonical or legacy `DISABLED` prefix.
pub fn is_disabled_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed
        .get(..DISABLED_WORD.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(DISABLED_WORD))
        && DISABLED_DETECT_RE.is_match(trimmed)
}

/// Strip canonical or legacy `DISABLED` prefix variants repeatedly and trim whitespace.
///
/// Always borrows: most folder names are not prefixed, and this runs per path
/// component in matching, explorer listings, and key comparisons.
pub fn strip_disabled_prefix(name: &str) -> &str {
    let mut value = name.trim();
    loop {
        if !value
            .get(..DISABLED_WORD.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(DISABLED_WORD))
        {
            return value;
        }

        let Some(matched) = DISABLED_DETECT_RE.find(value) else {
            return value;
        };
        value = value[matched.end()..].trim();
    }
}

/// True when no segment of `folder_path` (slash or backslash separated) is disabled.
///
/// Stored paths accept both Windows and normalized separators, including legacy rows.
pub fn is_effectively_enabled_path(folder_path: &str) -> bool {
    !folder_path
        .split(['/', '\\'])
        .filter(|component| !component.is_empty())
        .any(is_disabled_name)
}

/// True when any normal component of a filesystem `Path` carries a `DISABLED` prefix.
pub fn has_disabled_path_component(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component,
            Component::Normal(name) if is_disabled_name(&name.to_string_lossy())
        )
    })
}

/// True when any ancestor segment (excluding the terminal segment) is disabled.
pub fn has_disabled_ancestor_segment(segments: &[String]) -> bool {
    segments
        .iter()
        .take(segments.len().saturating_sub(1))
        .any(|segment| is_disabled_name(segment))
}

/// Scan each segment of `sub_path` under `mods_path` for a `DISABLED` prefix.
///
/// Returns `(display_name_without_prefix, full_ancestor_path)` for the outermost
/// disabled segment, or `None` if all segments are enabled.
pub fn find_disabled_ancestor(mods_path: &str, sub_path: &str) -> Option<(String, String)> {
    let base = Path::new(mods_path);
    let mut current = base.to_path_buf();

    for segment in sub_path.split(['/', '\\']) {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        current = current.join(trimmed);
        if is_disabled_name(trimmed) {
            return Some((
                strip_disabled_prefix(trimmed).to_string(),
                current.to_string_lossy().to_string(),
            ));
        }
    }
    None
}

/// True when a single folder/file name is a hidden/system mod (`.` prefix).
pub fn is_system_mod_name(name: &str) -> bool {
    name.starts_with('.')
}

/// True when any path component is a hidden/system mod (`.` prefix).
pub fn is_system_mod_path(path: &Path) -> bool {
    has_hidden_path_component(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_canonical_and_legacy_disabled_prefixes() {
        assert!(is_disabled_name("DISABLED Amber"));
        assert!(is_disabled_name("disabled amber"));
        assert!(is_disabled_name("DISABLED_Amber"));
        assert!(is_disabled_name("DISABLED-Amber"));
        assert!(is_disabled_name("DISABLED"));
        assert!(!is_disabled_name("Amber"));
        assert!(!is_disabled_name("Active_Mod"));
    }

    #[test]
    fn strips_single_and_repeated_disabled_prefixes() {
        assert_eq!(strip_disabled_prefix("DISABLED Amber"), "Amber");
        assert_eq!(strip_disabled_prefix("DISABLED_Amber"), "Amber");
        assert_eq!(strip_disabled_prefix("DISABLED-Amber"), "Amber");
        assert_eq!(strip_disabled_prefix("DISABLED DISABLED Amber"), "Amber");
        assert_eq!(strip_disabled_prefix("Amber"), "Amber");
    }

    #[test]
    fn detects_disabled_paths_and_ancestors_across_separators() {
        assert!(!is_effectively_enabled_path("Amber/DISABLED_Mod"));
        assert!(!is_effectively_enabled_path(r"DISABLED-Cat\Active"));
        assert!(is_effectively_enabled_path("Amber/Active_Mod"));

        assert!(has_disabled_ancestor_segment(&[
            "DISABLED_Group".to_string(),
            "Active".to_string()
        ]));
        assert!(!has_disabled_ancestor_segment(&[
            "Group".to_string(),
            "DISABLED Active".to_string()
        ]));

        let ancestor = find_disabled_ancestor("C:/Mods", "Char/DISABLED_Pack/Variant");
        assert_eq!(ancestor.map(|(name, _)| name), Some("Pack".to_string()));
    }

    #[test]
    fn detects_system_mod_names_and_paths() {
        assert!(is_system_mod_name(".emmm_data"));
        assert!(!is_system_mod_name("Amber"));
        assert!(is_system_mod_path(Path::new("Mods/.system/Mod")));
        assert!(!is_system_mod_path(Path::new("Mods/Amber/Skin")));
    }
}
