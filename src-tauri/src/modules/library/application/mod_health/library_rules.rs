use super::types::{GameModDiagnosticsReport, ModHealthIssue, ModHealthSeverity};
use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;
use crate::modules::library::application::ini::encoding::decode_ini_bytes;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::shared::errors::AppError;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub(crate) const WINDOWS_SAFE_PATH_WARN_LEN: usize = 200;
const MAX_DIAGNOSTIC_SCAN_ENTRIES: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownLibraryRule {
    pub id: &'static str,
    pub display_name: &'static str,
    pub namespaces: &'static [&'static str],
}

pub static KNOWN_LIBRARIES: &[KnownLibraryRule] = &[
    KnownLibraryRule {
        id: "orfix",
        display_name: "ORFix",
        namespaces: &["orfix", "orfixapplier", "global\\orfix"],
    },
    KnownLibraryRule {
        id: "rabbitfx",
        display_name: "RabbitFX",
        namespaces: &["rabbitfx"],
    },
    KnownLibraryRule {
        id: "texfx",
        display_name: "TexFX",
        namespaces: &["texfx"],
    },
    KnownLibraryRule {
        id: "slotfix",
        display_name: "Slotfix",
        namespaces: &["slotfix"],
    },
    KnownLibraryRule {
        id: "tracking",
        display_name: "Tracking",
        namespaces: &["global\\tracking", "tracking"],
    },
    KnownLibraryRule {
        id: "region",
        display_name: "Region",
        namespaces: &["global\\region", "region"],
    },
    KnownLibraryRule {
        id: "offset",
        display_name: "Offset",
        namespaces: &["global\\offset", "offset"],
    },
    KnownLibraryRule {
        id: "healthbar",
        display_name: "HealthBar",
        namespaces: &["global\\healthbar", "healthbar"],
    },
    KnownLibraryRule {
        id: "math",
        display_name: "MathLib",
        namespaces: &["global\\math", "math"],
    },
    KnownLibraryRule {
        id: "regeneffect",
        display_name: "RegenEffect",
        namespaces: &["global\\regeneffect", "regeneffect"],
    },
    KnownLibraryRule {
        id: "damagemeter",
        display_name: "DamageMeter",
        namespaces: &["global\\damagemeter", "damagemeter"],
    },
    KnownLibraryRule {
        id: "damageeffect",
        display_name: "DamageEffect",
        namespaces: &["global\\damageeffect", "damageeffect"],
    },
    KnownLibraryRule {
        id: "keylog",
        display_name: "KeyLog",
        namespaces: &["global\\keylog", "keylog"],
    },
    KnownLibraryRule {
        id: "texdebugger",
        display_name: "TextureDebugger",
        namespaces: &["texdebugger"],
    },
];

/// Built-in XXMI/3DMigoto importer namespaces that mods must not redeclare.
pub static CORE_IMPORTER_NAMESPACES: &[KnownLibraryRule] = &[
    KnownLibraryRule {
        id: "gimi",
        display_name: "GIMI",
        namespaces: &["gimi", "gimiv8"],
    },
    KnownLibraryRule {
        id: "srmi",
        display_name: "SRMI",
        namespaces: &["srmi", "srmiv1"],
    },
    KnownLibraryRule {
        id: "wwmi",
        display_name: "WWMI",
        namespaces: &["wwmi", "wwmiv1"],
    },
    KnownLibraryRule {
        id: "zzmi",
        display_name: "ZZMI",
        namespaces: &["zzmi", "zzmiv1"],
    },
    KnownLibraryRule {
        id: "efmi",
        display_name: "EFMI",
        namespaces: &["efmi", "efmiv1"],
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IniReadProblem {
    Unreadable,
    TooLarge,
    CorruptEncoding,
}

#[derive(Debug)]
struct ScannedIniSummary {
    relative_path: String,
    canonical_full_path: PathBuf,
    normalized_full_path: String,
    mod_scope: String,
    declared_namespace: Option<String>,
    referenced_libraries: Vec<(&'static KnownLibraryRule, u64)>,
    read_problem: Option<IniReadProblem>,
    file_issues: Vec<ModHealthIssue>,
    resource_files: Vec<super::workspace_file_checks::ResourceFileCheck>,
}

pub fn normalize_namespace_token(value: &str) -> String {
    value
        .trim()
        .replace('/', "\\")
        .trim_matches('\\')
        .to_ascii_lowercase()
}

pub fn match_known_library(namespace: &str) -> Option<&'static KnownLibraryRule> {
    let normalized = normalize_namespace_token(namespace);
    KNOWN_LIBRARIES.iter().find(|rule| {
        rule.namespaces.iter().any(|candidate| {
            normalized == *candidate || normalized.starts_with(&format!("{candidate}\\"))
        })
    })
}

/// Exact-match lookup for built-in core importer namespaces (`GIMI`, `SRMIv1`, etc.).
/// Deliberately avoids prefix matching so mod namespaces like `GIMI\CharacterSkin` are allowed.
pub fn match_core_importer_namespace(namespace: &str) -> Option<&'static KnownLibraryRule> {
    let normalized = normalize_namespace_token(namespace);
    CORE_IMPORTER_NAMESPACES
        .iter()
        .find(|rule| rule.namespaces.contains(&normalized.as_str()))
}

fn is_mod_asset_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let ext = super::framework_detect::lower_ext(&lower);
    ext == "dds" || super::framework_detect::is_model_ext(ext)
}

fn dir_directly_has_mod_assets(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .file_type()
            .is_ok_and(|ft| ft.is_file() && !ft.is_symlink())
            && entry
                .file_name()
                .to_str()
                .is_some_and(is_mod_asset_file_name)
    })
}

fn is_library_bundled_in_mod_dir(
    ini_path: &Path,
    mods_root: &Path,
    non_library_ini_dirs: &HashSet<PathBuf>,
) -> bool {
    let canonical_mods = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let Some(mut dir) = ini_path.parent() else {
        return false;
    };
    let mut is_immediate_parent = true;
    while dir.starts_with(&canonical_mods) && dir != canonical_mods {
        let should_check = is_immediate_parent || non_library_ini_dirs.contains(dir);
        if should_check && dir_directly_has_mod_assets(dir) {
            return true;
        }
        is_immediate_parent = false;
        let Some(parent) = dir.parent() else {
            break;
        };
        dir = parent;
    }
    false
}

fn make_core_importer_shadow_issue(
    declared_ns: &str,
    rule: &KnownLibraryRule,
    file_path: Option<String>,
) -> ModHealthIssue {
    make_library_issue(
        ModHealthSeverity::Warning,
        "core_importer_namespace_shadow",
        format!(
            "Declares core importer namespace '{declared_ns}' ({}) inside Mods/; this can shadow or collide with built-in loader scripts.",
            rule.display_name
        ),
        file_path,
        None,
        None,
        Some(rule.id.to_string()),
    )
}

fn make_bundled_library_issue(
    rule: &KnownLibraryRule,
    file_path: Option<String>,
) -> ModHealthIssue {
    make_library_issue(
        ModHealthSeverity::Warning,
        "library_bundled_in_mod",
        format!(
            "{} library is bundled inside a regular mod folder; move it to BufferValues/ or a standalone library folder (or disable if Core/ already provides it).",
            rule.display_name
        ),
        file_path,
        None,
        None,
        Some(rule.id.to_string()),
    )
}

pub fn effective_path_char_len(path: &Path) -> usize {
    normalize_display_path(path).chars().count()
}

fn push_path_too_long_issue(
    issues: &mut Vec<ModHealthIssue>,
    len: usize,
    rel_path: &str,
    label: &str,
) {
    if len >= WINDOWS_SAFE_PATH_WARN_LEN {
        issues.push(make_issue(
            ModHealthSeverity::Warning,
            "path_too_long",
            format!(
                "Active {label} path is {len} characters (>= {WINDOWS_SAFE_PATH_WARN_LEN}); shorten folder names to avoid load failures."
            ),
            Some(rel_path.to_string()),
            None,
            None,
        ));
    }
}

fn maybe_push_missing_library_issue(
    issues: &mut Vec<ModHealthIssue>,
    rule: &KnownLibraryRule,
    loader_ns: &BTreeSet<String>,
    total_copies: usize,
    rel_path: &str,
    line_no: u64,
) -> bool {
    let covered_by_loader = rule.namespaces.iter().any(|ns| loader_ns.contains(*ns));
    if total_copies > 0 || covered_by_loader {
        return false;
    }
    issues.push(make_library_issue(
        ModHealthSeverity::Warning,
        "missing_library_dependency",
        format!(
            "References {} helper library, which is missing or disabled in Core/ and the Mods folder.",
            rule.display_name
        ),
        Some(rel_path.to_string()),
        None,
        Some(line_no),
        Some(rule.id.to_string()),
    ));
    true
}

fn read_problem_issue(problem: IniReadProblem, rel_path: String) -> ModHealthIssue {
    let (severity, code, message) = match problem {
        IniReadProblem::Unreadable => (
            ModHealthSeverity::Error,
            "ini_unreadable",
            "INI file could not be read (permission error, locked, or corrupted on disk).",
        ),
        IniReadProblem::CorruptEncoding => (
            ModHealthSeverity::Error,
            "ini_encoding_error",
            "INI contains invalid encoding or binary/NUL bytes (not valid UTF-8, Shift-JIS, GBK, UTF-16, or Windows-1252).",
        ),
        IniReadProblem::TooLarge => (
            ModHealthSeverity::Warning,
            "ini_too_large",
            "INI exceeds the safe analysis size limit and was not parsed.",
        ),
    };
    make_issue(
        severity,
        code,
        message.to_string(),
        Some(rel_path),
        None,
        None,
    )
}

pub(crate) fn extract_declared_namespace(raw_lines: &[String]) -> Option<String> {
    let mut found = None;
    for raw in raw_lines {
        let stripped = without_comment(raw).trim();
        if stripped.starts_with('[') {
            break;
        }
        if let Some((key, value)) = stripped.split_once('=') {
            if key.trim().eq_ignore_ascii_case("namespace") {
                let normalized = normalize_namespace_token(value);
                if !normalized.is_empty() {
                    found = Some(normalized);
                }
            }
        }
    }
    found
}

/// Returns `true` when a lowercased, slash-normalized, comment-stripped INI line
/// actively invokes an ORFix/NNFix helper via `run =` or `post run =`.
pub(crate) fn is_orfix_reference(normalized_line: &str) -> bool {
    let Some((lhs, rhs)) = normalized_line.split_once('=') else {
        return false;
    };
    let lhs_trimmed = lhs.trim();
    if lhs_trimmed != "run" && lhs_trimmed != "post run" && lhs_trimmed != "pre run" {
        return false;
    }
    let rhs_trimmed = rhs.trim();
    rhs_trimmed.contains("commandlist\\orfix\\")
        || rhs_trimmed.contains("commandlist\\global\\orfix\\")
        || rhs_trimmed.contains("commandlist\\orfixapplier\\")
        || rhs_trimmed.contains("commandlist\\nnfix\\")
}

pub(crate) fn extract_referenced_libraries(
    raw_lines: &[String],
) -> Vec<(&'static KnownLibraryRule, u64)> {
    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut references = Vec::new();
    for (idx, raw) in raw_lines.iter().enumerate() {
        let line_no = (idx + 1) as u64;
        let line = without_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.replace('/', "\\").to_ascii_lowercase();
        if lower
            .strip_prefix("filename")
            .is_some_and(|rest| rest.trim_start().starts_with('='))
        {
            continue;
        }
        for rule in KNOWN_LIBRARIES {
            if seen.contains(rule.id) {
                continue;
            }
            let matched = rule.namespaces.iter().any(|ns| {
                lower.contains(&format!("commandlist\\{ns}\\"))
                    || lower.contains(&format!("$\\{ns}\\"))
                    || lower.contains(&format!("resource\\{ns}\\"))
            });
            if matched {
                seen.insert(rule.id);
                references.push((rule, line_no));
            }
        }
    }
    references
}

fn has_disabled_path_segment(rel_path: &str) -> bool {
    rel_path
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .any(is_disabled_folder)
}

pub(crate) fn inspect_mod_long_path_and_library_issues_with_importer(
    mod_root: &Path,
    mods_root: Option<&Path>,
    importer_root: Option<&Path>,
    active_ini_lines: &[(PathBuf, String, &[String])],
    active_asset_paths: &[(&Path, &str)],
    issues: &mut Vec<ModHealthIssue>,
) -> Result<(), AppError> {
    let mut seen_long_paths: HashSet<String> = HashSet::new();
    for (abs_path, rel_path, _) in active_ini_lines {
        let len = effective_path_char_len(abs_path);
        if !has_disabled_path_segment(rel_path)
            && len >= WINDOWS_SAFE_PATH_WARN_LEN
            && seen_long_paths.insert(rel_path.clone())
        {
            push_path_too_long_issue(issues, len, rel_path, "INI");
        }
    }

    for (abs_path, rel_path) in active_asset_paths {
        let len = effective_path_char_len(abs_path);
        if !has_disabled_path_segment(rel_path)
            && len >= WINDOWS_SAFE_PATH_WARN_LEN
            && seen_long_paths.insert((*rel_path).to_string())
        {
            push_path_too_long_issue(issues, len, rel_path, "asset");
        }
    }

    let Some(mods_root) = mods_root else {
        return Ok(());
    };
    if !mods_root.is_dir() {
        return Ok(());
    }

    let summaries = scan_active_mods_root_inis(mods_root)?;
    let core_summaries = scan_active_core_library_inis(mods_root, importer_root)?;
    let (ns_map, lib_map) = build_namespace_maps(&summaries);
    let (_, core_lib_map) = build_namespace_maps(&core_summaries);
    let loader_ns = super::framework_version::loader_namespace_keys(mods_root);
    let canonical_mod_root = mod_root
        .canonicalize()
        .unwrap_or_else(|_| mod_root.to_path_buf());

    let mod_has_assets = active_asset_paths
        .iter()
        .filter(|(_, rel_path)| !has_disabled_path_segment(rel_path))
        .any(|(abs_path, _)| {
            abs_path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_mod_asset_file_name)
        });
    let mut reported_missing: HashSet<(&str, &str)> = HashSet::new();
    let mut reported_dup_libs: HashSet<(&str, &str)> = HashSet::new();
    let mut reported_bundled_libs: HashSet<(&str, &str)> = HashSet::new();
    let mut reported_core_shadows: HashSet<String> = HashSet::new();
    let mut reported_dup_ns: HashSet<(String, String)> = HashSet::new();

    for (_, rel_path, lines) in active_ini_lines {
        for (rule, line_no) in extract_referenced_libraries(lines) {
            let active_copies = lib_map.get(rule.id).map(Vec::as_slice).unwrap_or(&[]);
            let core_copies = core_lib_map.get(rule.id).map(Vec::as_slice).unwrap_or(&[]);
            let total_copies = active_copies.len() + core_copies.len();
            if total_copies == 0 {
                if !reported_missing.contains(&(rel_path.as_str(), rule.id))
                    && maybe_push_missing_library_issue(
                        issues,
                        rule,
                        &loader_ns,
                        total_copies,
                        rel_path,
                        line_no,
                    )
                {
                    reported_missing.insert((rel_path.as_str(), rule.id));
                }
            } else if has_duplicate_library_copies(active_copies, core_copies)
                && reported_dup_libs.insert((rel_path.as_str(), rule.id))
            {
                issues.push(make_duplicate_library_issue(
                    rule.id,
                    rule.display_name,
                    active_copies,
                    core_copies,
                    Some(rel_path.clone()),
                    Some(line_no),
                ));
            }
        }

        if let Some(declared_ns) = extract_declared_namespace(lines) {
            if let Some(rule) = match_known_library(&declared_ns) {
                let active_copies = lib_map.get(rule.id).map(Vec::as_slice).unwrap_or(&[]);
                let core_copies = core_lib_map.get(rule.id).map(Vec::as_slice).unwrap_or(&[]);
                if has_duplicate_library_copies(active_copies, core_copies)
                    && reported_dup_libs.insert((rel_path.as_str(), rule.id))
                {
                    issues.push(make_duplicate_library_issue(
                        rule.id,
                        rule.display_name,
                        active_copies,
                        core_copies,
                        Some(rel_path.clone()),
                        None,
                    ));
                }
                if mod_has_assets && reported_bundled_libs.insert((rel_path.as_str(), rule.id)) {
                    issues.push(make_bundled_library_issue(rule, Some(rel_path.clone())));
                }
            } else if let Some(core_rule) = match_core_importer_namespace(&declared_ns) {
                if reported_core_shadows.insert(format!("{rel_path}:{declared_ns}")) {
                    issues.push(make_core_importer_shadow_issue(
                        &declared_ns,
                        core_rule,
                        Some(rel_path.clone()),
                    ));
                }
            } else if let Some(peers) = ns_map.get(&declared_ns) {
                let external_peers: Vec<&str> = peers
                    .iter()
                    .filter(|entry| !entry.canonical_full_path.starts_with(&canonical_mod_root))
                    .map(|entry| entry.relative_path.as_str())
                    .collect();
                if !external_peers.is_empty()
                    && reported_dup_ns.insert((rel_path.clone(), declared_ns.clone()))
                {
                    issues.push(make_issue(
                        ModHealthSeverity::Warning,
                        "duplicate_mod_namespace",
                        format!(
                            "Namespace '{}' collides with another enabled mod: {}",
                            declared_ns,
                            external_peers
                                .into_iter()
                                .take(3)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        Some(rel_path.clone()),
                        None,
                        None,
                    ));
                }
            }
        }
    }

    Ok(())
}

/// Audits all currently enabled `.ini` files across a game's `Mods/` folder,
/// with optional `importer_root` so `Core/` libraries satisfy references and detect shadows.
pub fn audit_game_mod_diagnostics_with_importer(
    mods_root: &Path,
    importer_root: Option<&Path>,
) -> Result<GameModDiagnosticsReport, AppError> {
    if !mods_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mods folder not found: {}",
            mods_root.display()
        )));
    }
    let summaries = scan_active_mods_root_inis(mods_root)?;
    let core_summaries = scan_active_core_library_inis(mods_root, importer_root)?;
    let (ns_map, lib_map) = build_namespace_maps(&summaries);
    let (_, core_lib_map) = build_namespace_maps(&core_summaries);
    let mut issues = Vec::new();
    let mut reported_dup_libs: HashSet<&'static str> = HashSet::new();
    let mut reported_dup_ns: HashSet<String> = HashSet::new();

    for (rule_id, entries) in &lib_map {
        let core_entries = core_lib_map.get(rule_id).map(Vec::as_slice).unwrap_or(&[]);
        if has_duplicate_library_copies(entries, core_entries) && reported_dup_libs.insert(rule_id)
        {
            let display_name = entries[0]
                .declared_namespace
                .as_deref()
                .and_then(match_known_library)
                .map(|r| r.display_name)
                .unwrap_or(rule_id);
            issues.push(make_duplicate_library_issue(
                rule_id,
                display_name,
                entries,
                core_entries,
                Some(entries[0].relative_path.clone()),
                None,
            ));
        }
    }

    let non_library_ini_dirs: HashSet<PathBuf> = summaries
        .iter()
        .filter(|s| {
            !s.declared_namespace
                .as_deref()
                .is_some_and(|ns| match_known_library(ns).is_some())
        })
        .filter_map(|s| s.canonical_full_path.parent().map(Path::to_path_buf))
        .collect();

    for (namespace, entries) in &ns_map {
        if match_known_library(namespace).is_some() {
            continue;
        }
        if let Some(core_rule) = match_core_importer_namespace(namespace) {
            for entry in entries {
                issues.push(make_core_importer_shadow_issue(
                    namespace,
                    core_rule,
                    Some(entry.relative_path.clone()),
                ));
            }
            continue;
        }
        let distinct_scopes: BTreeSet<&str> =
            entries.iter().map(|e| e.mod_scope.as_str()).collect();
        if distinct_scopes.len() > 1 && reported_dup_ns.insert(namespace.clone()) {
            issues.push(make_issue(
                ModHealthSeverity::Warning,
                "duplicate_mod_namespace",
                format!(
                    "Namespace '{}' is declared by {} enabled mods: {}",
                    namespace,
                    distinct_scopes.len(),
                    entries
                        .iter()
                        .take(4)
                        .map(|e| e.relative_path.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(entries[0].relative_path.clone()),
                None,
                None,
            ));
        }
    }

    let loader_ns = super::framework_version::loader_namespace_keys(mods_root);
    let canonical_mods_root = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    for summary in summaries.iter().chain(core_summaries.iter()) {
        if let Some(problem) = summary.read_problem {
            issues.push(read_problem_issue(problem, summary.relative_path.clone()));
        }
    }
    let mut active_ini_dirs: HashSet<PathBuf> = HashSet::new();
    for summary in &summaries {
        if let Some(parent) = summary.canonical_full_path.parent() {
            active_ini_dirs.insert(parent.to_path_buf());
        }
        if summary.read_problem.is_none() {
            issues.extend(summary.file_issues.iter().cloned());
            super::workspace_file_checks::check_resource_files(
                &summary.canonical_full_path,
                &summary.relative_path,
                &canonical_mods_root,
                &summary.resource_files,
                &mut issues,
            );
        }
        if let Some(rule) = summary
            .declared_namespace
            .as_deref()
            .and_then(match_known_library)
        {
            if is_library_bundled_in_mod_dir(
                &summary.canonical_full_path,
                mods_root,
                &non_library_ini_dirs,
            ) {
                issues.push(make_bundled_library_issue(
                    rule,
                    Some(summary.relative_path.clone()),
                ));
            }
        }
        push_path_too_long_issue(
            &mut issues,
            summary.normalized_full_path.chars().count(),
            &summary.relative_path,
            "INI",
        );
        for (rule, line_no) in &summary.referenced_libraries {
            let total_copies = usize::from(lib_map.contains_key(rule.id))
                + usize::from(core_lib_map.contains_key(rule.id));
            maybe_push_missing_library_issue(
                &mut issues,
                rule,
                &loader_ns,
                total_copies,
                &summary.relative_path,
                *line_no,
            );
        }
    }

    issues.extend(
        super::workspace_file_checks::scan_corrupt_assets_and_missing_inis(
            mods_root,
            &active_ini_dirs,
        ),
    );

    Ok(GameModDiagnosticsReport {
        scanned_ini_count: summaries.len() as u64,
        issues,
    })
}

/// Collapses complementary companion INIs in the same folder (`ORFix.ini` + `ORFixAPI.ini`)
/// so a single managed install in `BufferValues/` or `Core/` is never flagged as a duplicate.
pub fn filter_redundant_companion_paths<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let all: Vec<&'a str> = paths.into_iter().collect();
    let orfix_dirs: HashSet<String> = all
        .iter()
        .filter_map(|p| {
            let norm = p.replace('\\', "/");
            let (p_dir, file) = norm.rsplit_once('/').unwrap_or(("", norm.as_str()));
            file.eq_ignore_ascii_case("ORFix.ini")
                .then(|| p_dir.to_ascii_lowercase())
        })
        .collect();
    all.into_iter()
        .filter(|p| {
            let norm = p.replace('\\', "/");
            let (p_dir, file) = norm.rsplit_once('/').unwrap_or(("", norm.as_str()));
            !(file.eq_ignore_ascii_case("ORFixAPI.ini")
                && orfix_dirs.contains(&p_dir.to_ascii_lowercase()))
        })
        .collect()
}

fn logical_library_summaries<'a>(
    copies: &'a [&'a ScannedIniSummary],
) -> Vec<&'a ScannedIniSummary> {
    let kept: HashSet<&str> =
        filter_redundant_companion_paths(copies.iter().map(|c| c.relative_path.as_str()))
            .into_iter()
            .collect();
    copies
        .iter()
        .copied()
        .filter(|c| kept.contains(c.relative_path.as_str()))
        .collect()
}

fn has_duplicate_library_copies(
    mods_copies: &[&ScannedIniSummary],
    core_copies: &[&ScannedIniSummary],
) -> bool {
    let logical_mods = logical_library_summaries(mods_copies);
    logical_mods.len() > 1 || (!core_copies.is_empty() && !logical_mods.is_empty())
}

fn make_duplicate_library_issue(
    library_id: &str,
    display_name: &str,
    mods_copies: &[&ScannedIniSummary],
    core_copies: &[&ScannedIniSummary],
    file_path: Option<String>,
    line: Option<u64>,
) -> ModHealthIssue {
    let logical_core = logical_library_summaries(core_copies);
    let logical_mods = logical_library_summaries(mods_copies);
    let joined = logical_core
        .iter()
        .chain(logical_mods.iter())
        .take(4)
        .map(|entry| entry.relative_path.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let version_note = compare_duplicate_copy_versions(&logical_core, &logical_mods);
    let message = if !logical_core.is_empty() && !logical_mods.is_empty() {
        format!(
            "{display_name} library is already active in Core/ and is duplicated in Mods/: {joined}{version_note}"
        )
    } else {
        format!(
            "Multiple active copies of {display_name} library detected ({}): {joined}{version_note}",
            logical_mods.len()
        )
    };
    make_library_issue(
        ModHealthSeverity::Warning,
        "duplicate_library_namespace",
        message,
        file_path,
        None,
        line,
        Some(library_id.to_string()),
    )
}

fn compare_duplicate_copy_versions(
    core_copies: &[&ScannedIniSummary],
    mods_copies: &[&ScannedIniSummary],
) -> String {
    let mut iter = core_copies.iter().chain(mods_copies.iter());
    let (Some(first), Some(second)) = (iter.next(), iter.next()) else {
        return String::new();
    };
    let (Some(ns1), Some(ns2)) = (
        first.declared_namespace.as_deref(),
        second.declared_namespace.as_deref(),
    ) else {
        return String::new();
    };
    let read_versions = |path: &Path| {
        fs::read(path)
            .ok()
            .map(|b| decode_ini_bytes(&b).0)
            .map(|text| super::framework_version::parse_stated_versions_from_ini(&text))
            .unwrap_or_default()
    };
    let v1 = read_versions(&first.canonical_full_path);
    let v2 = read_versions(&second.canonical_full_path);
    let s1: BTreeSet<String> = [ns1.to_string()].into_iter().collect();
    let s2: BTreeSet<String> = [ns2.to_string()].into_iter().collect();
    match super::framework_version::compare_framework_versions(&s2, &v2, &s1, &v1) {
        super::framework_version::InsideCheck::Newer => {
            format!(" ({} appears newer)", second.relative_path)
        }
        super::framework_version::InsideCheck::SameOrOlder => {
            format!(" ({} appears same or older)", second.relative_path)
        }
        super::framework_version::InsideCheck::DifferentFramework
        | super::framework_version::InsideCheck::CannotTell => String::new(),
    }
}

fn resolve_effective_importer_root(
    mods_root: &Path,
    explicit_importer: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(root) = explicit_importer.filter(|path| path.is_dir()) {
        return Some(root.to_path_buf());
    }
    let parent = mods_root.parent()?;
    if parent.join("Core").is_dir() && parent.join("d3dx.ini").is_file() {
        return Some(parent.to_path_buf());
    }
    None
}

fn scan_active_core_library_inis(
    mods_root: &Path,
    importer_root: Option<&Path>,
) -> Result<Vec<ScannedIniSummary>, AppError> {
    let Some(importer) = resolve_effective_importer_root(mods_root, importer_root) else {
        return Ok(Vec::new());
    };
    let core_dir = importer.join("Core");
    if !core_dir.is_dir() {
        return Ok(Vec::new());
    }
    scan_active_ini_tree(&core_dir, Some("Core"), true)
}

fn scan_active_mods_root_inis(mods_root: &Path) -> Result<Vec<ScannedIniSummary>, AppError> {
    scan_active_ini_tree(mods_root, None, false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownLibraryInventoryEntry {
    pub id: String,
    pub display_name: String,
    pub core_paths: Vec<String>,
    pub mods_paths: Vec<String>,
}

/// Lists every known 3DMigoto helper library with active paths in `Core/` and `Mods/`.
pub fn list_active_known_libraries(
    mods_root: &Path,
    importer_root: Option<&Path>,
) -> Result<Vec<KnownLibraryInventoryEntry>, AppError> {
    let mods_summaries = if mods_root.is_dir() {
        scan_active_mods_root_inis(mods_root)?
    } else {
        Vec::new()
    };
    let core_summaries = scan_active_core_library_inis(mods_root, importer_root)?;
    let (_, mods_lib_map) = build_namespace_maps(&mods_summaries);
    let (_, core_lib_map) = build_namespace_maps(&core_summaries);

    Ok(KNOWN_LIBRARIES
        .iter()
        .map(|rule| KnownLibraryInventoryEntry {
            id: rule.id.to_string(),
            display_name: rule.display_name.to_string(),
            core_paths: core_lib_map
                .get(rule.id)
                .map(|list| list.iter().map(|s| s.relative_path.clone()).collect())
                .unwrap_or_default(),
            mods_paths: mods_lib_map
                .get(rule.id)
                .map(|list| list.iter().map(|s| s.relative_path.clone()).collect())
                .unwrap_or_default(),
        })
        .collect())
}

/// Resolves physical canonical paths and removes duplicate or nested roots so
/// junction/symlink aliases are never scanned twice.
#[cfg(test)]
pub fn dedup_physical_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut resolved: Vec<PathBuf> = roots
        .iter()
        .map(|root| root.canonicalize().unwrap_or_else(|_| root.clone()))
        .collect();
    resolved.sort_by_key(|p| p.to_string_lossy().to_ascii_lowercase());
    resolved.dedup_by(|a, b| {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    });

    let mut pruned: Vec<PathBuf> = Vec::with_capacity(resolved.len());
    for candidate in resolved {
        let is_nested = pruned.iter().any(|parent| candidate.starts_with(parent));
        if !is_nested {
            pruned.push(candidate);
        }
    }
    pruned
}

fn scan_active_ini_tree(
    scan_root: &Path,
    relative_prefix: Option<&str>,
    skip_core_disabled_prefix: bool,
) -> Result<Vec<ScannedIniSummary>, AppError> {
    let canonical_root = scan_root
        .canonicalize()
        .unwrap_or_else(|_| scan_root.to_path_buf());
    let mut ini_paths: Vec<(PathBuf, String)> = Vec::new();
    super::active_walk::walk_active_tree(
        &canonical_root,
        MAX_DIAGNOSTIC_SCAN_ENTRIES,
        skip_core_disabled_prefix,
        |_| true,
        |item| {
            if item
                .path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
                && !item.file_name.eq_ignore_ascii_case("desktop.ini")
            {
                let inner_rel = item
                    .path
                    .strip_prefix(&canonical_root)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| item.path.to_string_lossy().replace('\\', "/"));
                let rel = match relative_prefix {
                    Some(prefix) => format!("{prefix}/{inner_rel}"),
                    None => inner_rel,
                };
                ini_paths.push((item.path, rel));
            }
        },
    );

    ini_paths.sort_by(|a, b| a.1.cmp(&b.1));
    let summaries: Vec<ScannedIniSummary> = ini_paths
        .into_par_iter()
        .filter_map(|(abs_path, rel_path)| summarize_ini_file(&abs_path, rel_path))
        .collect();
    Ok(summaries)
}

#[derive(Clone)]
struct CachedIniSummaryEntry {
    len: u64,
    modified: Option<std::time::SystemTime>,
    declared_namespace: Option<String>,
    referenced_libraries: Vec<(&'static KnownLibraryRule, u64)>,
    read_problem: Option<IniReadProblem>,
    file_issues: Vec<ModHealthIssue>,
    resource_files: Vec<super::workspace_file_checks::ResourceFileCheck>,
}

static INI_SUMMARY_CACHE: std::sync::LazyLock<
    std::sync::Mutex<HashMap<PathBuf, CachedIniSummaryEntry>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

const MAX_INI_SUMMARY_CACHE_ENTRIES: usize = 8_192;

fn normalize_display_path(abs_path: &Path) -> String {
    let raw_full = abs_path.to_string_lossy();
    raw_full
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw_full.strip_prefix(r"\\?\").map(str::to_string))
        .unwrap_or_else(|| raw_full.into_owned())
}

fn problem_summary(
    abs_path: &Path,
    relative_path: String,
    problem: IniReadProblem,
) -> ScannedIniSummary {
    let mod_scope = top_scope_key(Path::new(&relative_path));
    ScannedIniSummary {
        relative_path,
        canonical_full_path: abs_path.to_path_buf(),
        normalized_full_path: normalize_display_path(abs_path),
        mod_scope,
        declared_namespace: None,
        referenced_libraries: Vec::new(),
        read_problem: Some(problem),
        file_issues: Vec::new(),
        resource_files: Vec::new(),
    }
}

fn summarize_ini_file(abs_path: &Path, relative_path: String) -> Option<ScannedIniSummary> {
    let Ok(metadata) = fs::metadata(abs_path) else {
        return Some(problem_summary(
            abs_path,
            relative_path,
            IniReadProblem::Unreadable,
        ));
    };
    let len = metadata.len();
    if len > MAX_PARSEABLE_INI_BYTES {
        return Some(problem_summary(
            abs_path,
            relative_path,
            IniReadProblem::TooLarge,
        ));
    }
    let modified = metadata.modified().ok();
    let cache_key = abs_path.to_path_buf();

    let (declared_namespace, referenced_libraries, read_problem, file_issues, resource_files) = {
        let cached = INI_SUMMARY_CACHE
            .lock()
            .ok()
            .and_then(|guard| guard.get(&cache_key).cloned());
        if let Some(hit) = cached.filter(|entry| entry.len == len && entry.modified == modified) {
            (
                hit.declared_namespace,
                hit.referenced_libraries,
                hit.read_problem,
                hit.file_issues,
                hit.resource_files,
            )
        } else {
            let Ok(mut file) = fs::File::open(abs_path) else {
                return Some(problem_summary(
                    abs_path,
                    relative_path,
                    IniReadProblem::Unreadable,
                ));
            };
            let mut bytes = Vec::new();
            if file.read_to_end(&mut bytes).is_err() {
                return Some(problem_summary(
                    abs_path,
                    relative_path,
                    IniReadProblem::Unreadable,
                ));
            }
            let (decoded, _, clean) = decode_ini_bytes(&bytes);
            let problem =
                (!clean || decoded.contains('\0')).then_some(IniReadProblem::CorruptEncoding);
            let lines: Vec<String> = decoded.lines().map(str::to_string).collect();
            let ns = extract_declared_namespace(&lines);
            let refs = extract_referenced_libraries(&lines);
            let analysis = if problem.is_none() {
                super::workspace_file_checks::analyze_workspace_ini_content(
                    &lines,
                    &decoded,
                    &relative_path,
                )
            } else {
                super::workspace_file_checks::WorkspaceIniAnalysis::default()
            };
            if let Ok(mut guard) = INI_SUMMARY_CACHE.lock() {
                if guard.len() >= MAX_INI_SUMMARY_CACHE_ENTRIES {
                    guard.clear();
                }
                guard.insert(
                    cache_key,
                    CachedIniSummaryEntry {
                        len,
                        modified,
                        declared_namespace: ns.clone(),
                        referenced_libraries: refs.clone(),
                        read_problem: problem,
                        file_issues: analysis.issues.clone(),
                        resource_files: analysis.resource_files.clone(),
                    },
                );
            }
            (ns, refs, problem, analysis.issues, analysis.resource_files)
        }
    };
    let normalized_full_path = normalize_display_path(abs_path);
    let mod_scope = top_scope_key(Path::new(&relative_path));

    Some(ScannedIniSummary {
        relative_path,
        canonical_full_path: abs_path.to_path_buf(),
        normalized_full_path,
        mod_scope,
        declared_namespace,
        referenced_libraries,
        read_problem,
        file_issues,
        resource_files,
    })
}

type NamespaceMaps<'a> = (
    BTreeMap<String, Vec<&'a ScannedIniSummary>>,
    BTreeMap<&'static str, Vec<&'a ScannedIniSummary>>,
);

fn build_namespace_maps(summaries: &[ScannedIniSummary]) -> NamespaceMaps<'_> {
    let mut ns_map: BTreeMap<String, Vec<&ScannedIniSummary>> = BTreeMap::new();
    let mut lib_map: BTreeMap<&'static str, Vec<&ScannedIniSummary>> = BTreeMap::new();

    for summary in summaries {
        if let Some(ns) = &summary.declared_namespace {
            if let Some(rule) = match_known_library(ns) {
                lib_map.entry(rule.id).or_default().push(summary);
            } else {
                ns_map.entry(ns.clone()).or_default().push(summary);
            }
        }
    }
    (ns_map, lib_map)
}

fn top_scope_key(relative_path: &Path) -> String {
    let parts: Vec<String> = relative_path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        2 => format!("{}/{}", parts[0], parts[1]),
        _ => parts[..parts.len() - 1].join("/"),
    }
}

fn without_comment(line: &str) -> &str {
    crate::modules::library::application::ini::syntax::strip_3dmigoto_comment(line)
}

fn make_issue(
    severity: ModHealthSeverity,
    code: &str,
    message: String,
    file_path: Option<String>,
    section: Option<String>,
    line: Option<u64>,
) -> ModHealthIssue {
    make_library_issue(severity, code, message, file_path, section, line, None)
}

fn make_library_issue(
    severity: ModHealthSeverity,
    code: &str,
    message: String,
    file_path: Option<String>,
    section: Option<String>,
    line: Option<u64>,
    library_id: Option<String>,
) -> ModHealthIssue {
    ModHealthIssue {
        severity,
        code: code.to_string(),
        message,
        file_path,
        section,
        line,
        library_id,
    }
}
