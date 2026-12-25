//! Framework version parsing (`global $ver` / comment / README lines),
//! `InsideCheck` version comparison, and sibling XXMI loader built-in namespace discovery.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::library_rules::normalize_namespace_token;
use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;
use crate::modules::library::application::ini::encoding::decode_ini_bytes;

const VERSION_LINE_SCAN_LIMIT: usize = 40;
const VERSION_SETTING_TOKENS: [&str; 6] = ["version", "ver", "api", "build", "revision", "rev"];
const OTHER_VERSION_TOKENS: [&str; 14] = [
    "required", "require", "requires", "min", "minimum", "needed", "expected", "target", "seen",
    "last", "previous", "prev", "old", "max",
];
const VERSION_LINE_STOPS: [char; 9] = [',', ';', ':', '(', ')', '|', '[', ']', '"'];
const MAX_LOADER_SCAN_FILES: usize = 4_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StatedVersion {
    Setting(f64),
    Line {
        words: Vec<String>,
        numbers: Vec<Vec<u64>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum InsideCheck {
    DifferentFramework,
    Newer,
    SameOrOlder,
    CannotTell,
}

fn is_version_setting_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let has_ver = tokens.iter().any(|t| VERSION_SETTING_TOKENS.contains(t));
    let is_other = tokens.iter().any(|t| OTHER_VERSION_TOKENS.contains(t));
    has_ver && !is_other
}

/// Extract a numeric dotted version line from a comment or README header line.
pub fn parse_version_line(raw: &str) -> Option<StatedVersion> {
    let trimmed = raw
        .trim()
        .trim_start_matches([';', '#', '*', '-', ' '])
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    let lowered = trimmed.to_ascii_lowercase();
    if OTHER_VERSION_TOKENS.iter().any(|tok| {
        lowered
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w == *tok)
    }) {
        return None;
    }
    let clipped = trimmed
        .split(|c| VERSION_LINE_STOPS.contains(&c))
        .next()
        .unwrap_or(trimmed);
    let mut words = Vec::new();
    let mut numbers = Vec::new();
    for token in clipped.split_whitespace() {
        let bare = token.trim_start_matches(['v', 'V']);
        let is_dotted_num = !bare.is_empty()
            && bare.bytes().any(|b| b.is_ascii_digit())
            && bare.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && !bare.starts_with('.')
            && !bare.ends_with('.');
        if is_dotted_num {
            let parts: Vec<u64> = bare
                .split('.')
                .filter_map(|p| p.parse::<u64>().ok())
                .collect();
            if !parts.is_empty() {
                numbers.push(parts);
                continue;
            }
        }
        let clean: String = token
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        if !clean.is_empty() {
            words.push(clean);
        }
    }
    (!numbers.is_empty()).then_some(StatedVersion::Line { words, numbers })
}

/// Scan an INI's `global $ver = <num>` declarations (skipping `persist` and
/// requirement/previous tokens) plus the first 40 comment lines for stated versions.
pub fn parse_stated_versions_from_ini(text: &str) -> BTreeMap<String, StatedVersion> {
    let mut out = BTreeMap::new();
    let mut comment_lines_checked = 0usize;
    let mut namespace = String::from("_root");
    let mut before_section = true;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with(';') || line.starts_with('#') {
            if comment_lines_checked < VERSION_LINE_SCAN_LIMIT && !out.contains_key(&namespace) {
                if let Some(parsed) = parse_version_line(line) {
                    out.insert(namespace.clone(), parsed);
                }
            }
            comment_lines_checked += 1;
            continue;
        }
        if line.starts_with('[') {
            before_section = false;
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let lhs_trim = lhs.trim();
        if before_section && lhs_trim.eq_ignore_ascii_case("namespace") {
            let ns = normalize_namespace_token(rhs);
            if !ns.is_empty() {
                namespace = ns;
            }
            continue;
        }
        let lhs_lower = lhs_trim.to_ascii_lowercase();
        if !lhs_lower.contains("global") || lhs_lower.contains("persist") {
            continue;
        }
        let Some((_, var_part)) = lhs_trim.split_once('$') else {
            continue;
        };
        let var_name = var_part.trim();
        if !is_version_setting_name(var_name) {
            continue;
        }
        let val_token =
            crate::modules::library::application::ini::syntax::strip_3dmigoto_comment(rhs);
        if let Ok(num) = val_token.parse::<f64>() {
            if num.is_finite() {
                out.insert(
                    format!("{namespace}::{var_name}"),
                    StatedVersion::Setting(num),
                );
            }
        }
    }
    out
}

fn compare_dotted(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let max_len = a.len().max(b.len());
    for i in 0..max_len {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        if av != bv {
            return av.cmp(&bv);
        }
    }
    std::cmp::Ordering::Equal
}

/// Compare two framework folders' namespaces and stated versions.
/// Requires matching prose words for `StatedVersion::Line` so unrelated tracks
/// (e.g. `2.8` vs `4.6 Experimental 4`) return `InsideCheck::CannotTell`.
pub fn compare_framework_versions(
    candidate_ns: &BTreeSet<String>,
    candidate_versions: &BTreeMap<String, StatedVersion>,
    installed_ns: &BTreeSet<String>,
    installed_versions: &BTreeMap<String, StatedVersion>,
) -> InsideCheck {
    if candidate_ns.is_empty() || installed_ns.is_empty() || candidate_ns.is_disjoint(installed_ns)
    {
        return InsideCheck::DifferentFramework;
    }

    let mut saw_newer = false;
    let mut saw_comparable = false;

    for (key, cand) in candidate_versions {
        let Some(inst) = installed_versions.get(key) else {
            continue;
        };
        match (cand, inst) {
            (StatedVersion::Setting(c), StatedVersion::Setting(i)) => {
                saw_comparable = true;
                if *c > *i + f64::EPSILON {
                    saw_newer = true;
                }
            }
            (
                StatedVersion::Line {
                    words: cw,
                    numbers: cn,
                },
                StatedVersion::Line {
                    words: iw,
                    numbers: inum,
                },
            ) if cw == iw && cn.len() == inum.len() => {
                saw_comparable = true;
                if let (Some(first_c), Some(first_i)) = (cn.first(), inum.first()) {
                    if compare_dotted(first_c, first_i) == std::cmp::Ordering::Greater {
                        saw_newer = true;
                    }
                }
            }
            _ => return InsideCheck::CannotTell,
        }
    }

    if !saw_comparable {
        return InsideCheck::CannotTell;
    }
    if saw_newer {
        InsideCheck::Newer
    } else {
        InsideCheck::SameOrOlder
    }
}

/// Scan sibling XXMI loader directories (e.g. `ShaderFixes`, `Core`, skipping `mods*` and
/// `shadercache`) so built-in namespaces are excluded from missing-dependency warnings.
pub fn loader_namespace_keys(mods_root: &Path) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let Some(importer_root) = mods_root.parent() else {
        return keys;
    };
    let Ok(entries) = fs::read_dir(importer_root) else {
        return keys;
    };
    let mut scanned = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("mods")
            || name.contains("shadercache")
            || name.starts_with('.')
            || name == "buffervalues"
        {
            continue;
        }
        for file_entry in WalkDir::new(&path)
            .follow_links(false)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
        {
            if scanned >= MAX_LOADER_SCAN_FILES {
                return keys;
            }
            let fp = file_entry.path();
            if !fp
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
            {
                continue;
            }
            let Ok(meta) = fs::metadata(fp) else {
                continue;
            };
            if meta.len() > MAX_PARSEABLE_INI_BYTES {
                continue;
            }
            scanned += 1;
            let Ok(bytes) = fs::read(fp) else {
                continue;
            };
            let (text, _, _) = decode_ini_bytes(&bytes);
            for raw in text.lines() {
                let line = raw.trim();
                if line.starts_with('[') {
                    break;
                }
                if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim().eq_ignore_ascii_case("namespace") {
                        let ns = normalize_namespace_token(v);
                        if !ns.is_empty() {
                            keys.insert(ns);
                        }
                    }
                }
            }
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parses_setting_and_line_versions_skipping_persist_and_required() {
        let ini = "; ORFix v2.8\nnamespace = ORFix\nglobal $version = 2.8\nglobal persist $saved_ver = 99\nglobal $min_version = 1.0\n[Constants]\n";
        let versions = parse_stated_versions_from_ini(ini);
        assert_eq!(
            versions.get("_root"),
            Some(&StatedVersion::Line {
                words: vec!["orfix".into()],
                numbers: vec![vec![2, 8]],
            })
        );
        assert_eq!(
            versions.get("orfix::version"),
            Some(&StatedVersion::Setting(2.8))
        );
        assert!(!versions.contains_key("orfix::saved_ver"));
        assert!(!versions.contains_key("orfix::min_version"));
    }

    #[test]
    fn inside_check_compares_matching_tracks_and_refuses_mismatched_words() {
        let ns: BTreeSet<String> = ["rabbitfx".into()].into_iter().collect();
        let other: BTreeSet<String> = ["orfix".into()].into_iter().collect();

        let v_old = BTreeMap::from([(
            "_root".into(),
            StatedVersion::Line {
                words: vec!["rabbitfx".into()],
                numbers: vec![vec![2, 8]],
            },
        )]);
        let v_new = BTreeMap::from([(
            "_root".into(),
            StatedVersion::Line {
                words: vec!["rabbitfx".into()],
                numbers: vec![vec![3, 0]],
            },
        )]);
        let v_exp = BTreeMap::from([(
            "_root".into(),
            StatedVersion::Line {
                words: vec!["rabbitfx".into(), "experimental".into()],
                numbers: vec![vec![4, 6], vec![4]],
            },
        )]);

        assert_eq!(
            compare_framework_versions(&other, &v_new, &ns, &v_old),
            InsideCheck::DifferentFramework
        );
        assert_eq!(
            compare_framework_versions(&ns, &v_new, &ns, &v_old),
            InsideCheck::Newer
        );
        assert_eq!(
            compare_framework_versions(&ns, &v_old, &ns, &v_new),
            InsideCheck::SameOrOlder
        );
        assert_eq!(
            compare_framework_versions(&ns, &v_exp, &ns, &v_old),
            InsideCheck::CannotTell
        );
    }

    #[test]
    fn loader_namespace_keys_scans_sibling_dirs_and_skips_mods() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path().join("Mods");
        let core = dir.path().join("Core");
        fs::create_dir_all(&mods).unwrap();
        fs::create_dir_all(&core).unwrap();
        fs::write(mods.join("ignored.ini"), "namespace = ModOnly\n").unwrap();
        fs::write(core.join("builtin.ini"), "namespace = Global\\ORFix\n").unwrap();

        let keys = loader_namespace_keys(&mods);
        assert!(keys.contains("global\\orfix"));
        assert!(!keys.contains("modonly"));
    }
}
