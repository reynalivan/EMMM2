use super::encoding::{
    decode_ini_source, encode_ini_text, render_lines, split_lines_preserving_terminators,
    LineTerminator,
};
use crate::modules::library::application::ini::write::backup_path_for;
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const MAX_NAMESPACE_INI_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserIniVarEntry {
    pub mod_rel_path: String,
    pub ini_rel_path: String,
    pub var_name: String,
    pub value: String,
    pub raw_key: String,
    pub line_idx: usize,
    pub shared_namespace: bool,
}

mod namespace_index;
use namespace_index::{
    mods_dir_prefix, parse_constants_entry, parse_namespace_entry, prefix_matches,
};
pub use namespace_index::{
    normalize_rel_path_key, normalize_segment_ignoring_disabled, resolve_user_ini_path,
    strip_mod_prefix_from_entry_rel, IndexedIniTarget, NamespaceIndex,
};

type ParsedUserIni = (
    Vec<String>,
    Vec<LineTerminator>,
    super::encoding::IniEncoding,
    bool,
);

fn read_user_ini_lines(user_ini_path: &Path) -> Result<Option<ParsedUserIni>, AppError> {
    if !user_ini_path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(user_ini_path)?;
    let decoded = decode_ini_source(&bytes);
    let (lines, terminators) = split_lines_preserving_terminators(&decoded.text);
    Ok(Some((
        lines,
        terminators,
        decoded.encoding,
        decoded.had_bom,
    )))
}

fn write_user_ini_lines(
    user_ini_path: &Path,
    lines: &[String],
    terminators: &[LineTerminator],
    encoding: super::encoding::IniEncoding,
    had_bom: bool,
) -> Result<(), AppError> {
    let rendered = render_lines(lines, terminators)?;
    let encoded = encode_ini_text(&rendered, encoding, had_bom)?;
    if user_ini_path.exists() {
        let backup = backup_path_for(user_ini_path)?;
        let existing_bytes = fs::read(user_ini_path)?;
        atomic_write(&backup, &existing_bytes)?;
    }
    atomic_write(user_ini_path, &encoded)?;
    Ok(())
}

fn is_constants_section(section_name: &str) -> bool {
    section_name.trim().eq_ignore_ascii_case("constants")
}

/// Read all `[Constants]` `d3dx_user.ini` entries belonging to `mod_folder` under `mods_path`.
pub fn read_mod_user_ini_vars(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
) -> Result<Vec<UserIniVarEntry>, AppError> {
    let ns_index = NamespaceIndex::build(mods_path);
    read_mod_user_ini_vars_with_index(instance_path, mods_path, mod_folder, &ns_index)
}

/// Read all `[Constants]` entries (legacy path and modern `namespace`) using a prebuilt index.
pub fn read_mod_user_ini_vars_with_index(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
    ns_index: &NamespaceIndex,
) -> Result<Vec<UserIniVarEntry>, AppError> {
    let user_ini_path = resolve_user_ini_path(instance_path)?;
    let Some((lines, _, _, _)) = read_user_ini_lines(&user_ini_path)? else {
        return Ok(Vec::new());
    };
    let rel = mod_folder.strip_prefix(mods_path).map_err(|_| {
        AppError::Validation("Mod folder is not inside configured Mods path".to_string())
    })?;
    let target_segs = normalize_rel_path_key(rel);
    if target_segs.is_empty() {
        return Ok(Vec::new());
    }
    let mods_dir = mods_dir_prefix(mods_path);
    let mod_rel_str = rel.to_string_lossy().replace('/', "\\");

    let mut current_section = String::new();
    let mut entries = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(section) = super::document::parse_ini_section_name(trimmed) {
            current_section = section.to_string();
            continue;
        }
        if !is_constants_section(&current_section) {
            continue;
        }
        if let Some((middle_norm, ini_rel, var_name, value, raw_key)) =
            parse_constants_entry(line, &mods_dir)
        {
            if prefix_matches(&middle_norm, &target_segs) {
                entries.push(UserIniVarEntry {
                    mod_rel_path: mod_rel_str.clone(),
                    ini_rel_path: ini_rel,
                    var_name,
                    value,
                    raw_key,
                    line_idx: idx,
                    shared_namespace: false,
                });
            }
            continue;
        }
        if let Some((ns_candidate, var_name, value, raw_key)) = parse_namespace_entry(line) {
            let Some(targets) = ns_index.lookup(&ns_candidate) else {
                continue;
            };
            if let Some(matched) = targets
                .iter()
                .find(|t| prefix_matches(&t.mod_rel_norm, &target_segs))
            {
                let shared_namespace =
                    ns_index.is_shared_by_distinct_mods(&ns_candidate, &target_segs);
                entries.push(UserIniVarEntry {
                    mod_rel_path: mod_rel_str.clone(),
                    ini_rel_path: matched.ini_rel_path.clone(),
                    var_name,
                    value,
                    raw_key,
                    line_idx: idx,
                    shared_namespace,
                });
            }
        }
    }
    Ok(entries)
}

/// Update or insert variable values scoped strictly to `mod_folder` in `d3dx_user.ini`.
/// Keys in `updates` can be full raw `$\...` paths OR short `<var_name>` (case-insensitive `$` optional).
pub fn write_mod_user_ini_vars(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
    updates: &HashMap<String, String>,
) -> Result<usize, AppError> {
    let ns_index = NamespaceIndex::build(mods_path);
    write_mod_user_ini_vars_with_index(instance_path, mods_path, mod_folder, updates, &ns_index)
}

pub fn write_mod_user_ini_vars_with_index(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
    updates: &HashMap<String, String>,
    ns_index: &NamespaceIndex,
) -> Result<usize, AppError> {
    if updates.is_empty() {
        return Ok(0);
    }
    let user_ini_path = resolve_user_ini_path(instance_path)?;
    let rel = mod_folder.strip_prefix(mods_path).map_err(|_| {
        AppError::Validation("Mod folder is not inside configured Mods path".to_string())
    })?;
    let target_segs = normalize_rel_path_key(rel);
    if target_segs.is_empty() {
        return Ok(0);
    }
    let mods_dir = mods_dir_prefix(mods_path);
    let mods_dir_orig = mods_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Mods");

    let (mut lines, mut terminators, encoding, had_bom) = match read_user_ini_lines(&user_ini_path)?
    {
        Some(parsed) => parsed,
        None => (
            vec!["[Constants]".to_string()],
            vec![LineTerminator::CrLf],
            super::encoding::IniEncoding::Utf8,
            false,
        ),
    };
    let default_eol = terminators
        .iter()
        .copied()
        .find(|t| *t != LineTerminator::None)
        .unwrap_or(LineTerminator::CrLf);

    let normalized_updates: BTreeMap<String, (String, String)> = updates
        .iter()
        .map(|(k, v)| {
            let trimmed_k = k.trim();
            (
                trimmed_k
                    .replace('/', "\\")
                    .trim_start_matches('$')
                    .to_ascii_lowercase(),
                (trimmed_k.to_string(), v.trim().to_string()),
            )
        })
        .collect();

    let mut current_section = String::new();
    let mut constants_end_idx: Option<usize> = None;
    let mut applied_keys = HashMap::new();
    let mut changed = 0usize;

    for (idx, line) in lines.iter_mut().enumerate() {
        let line_snapshot = line.clone();
        if let Some(section) = super::document::parse_ini_section_name(&line_snapshot) {
            if is_constants_section(&current_section) && constants_end_idx.is_none() {
                constants_end_idx = Some(idx);
            }
            current_section = section.to_string();
            continue;
        }
        if !is_constants_section(&current_section) {
            continue;
        }
        let matched_entry = if let Some((middle_norm, _ini_rel, var_name, old_val, raw_key)) =
            parse_constants_entry(&line_snapshot, &mods_dir)
        {
            prefix_matches(&middle_norm, &target_segs).then_some((var_name, old_val, raw_key))
        } else if let Some((ns_candidate, var_name, old_val, raw_key)) =
            parse_namespace_entry(&line_snapshot)
        {
            ns_index
                .lookup(&ns_candidate)
                .filter(|targets| {
                    targets
                        .iter()
                        .any(|t| prefix_matches(&t.mod_rel_norm, &target_segs))
                })
                .map(|_| (var_name, old_val, raw_key))
        } else {
            None
        };
        let Some((var_name, old_val, raw_key)) = matched_entry else {
            continue;
        };

        let raw_key_norm = raw_key
            .replace('/', "\\")
            .trim_start_matches('$')
            .to_ascii_lowercase();
        let var_norm = var_name.trim_start_matches('$').to_ascii_lowercase();
        if let Some((_orig_k, new_val)) = normalized_updates
            .get(&raw_key_norm)
            .or_else(|| normalized_updates.get(&var_norm))
        {
            applied_keys.insert(raw_key_norm, true);
            applied_keys.insert(var_norm, true);
            if old_val != *new_val {
                *line = format!("{raw_key} = {new_val}");
                changed += 1;
            }
        }
    }

    if is_constants_section(&current_section) && constants_end_idx.is_none() {
        constants_end_idx = Some(lines.len());
    }

    // Append missing keys cleanly into [Constants]
    let missing: Vec<(String, String)> = updates
        .iter()
        .filter_map(|(k, v)| {
            let clean_k = k.trim();
            let norm_full = clean_k
                .replace('/', "\\")
                .trim_start_matches('$')
                .to_ascii_lowercase();
            let norm_var = norm_full
                .rsplit('\\')
                .next()
                .unwrap_or(&norm_full)
                .trim_start_matches('$')
                .to_string();
            if applied_keys.contains_key(&norm_full) || applied_keys.contains_key(&norm_var) {
                return None;
            }
            let full_key = if clean_k.starts_with("$\\") || clean_k.starts_with("$/") {
                clean_k.replace('/', "\\")
            } else {
                let rel_clean = rel
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(os) => {
                            let s = crate::modules::workspace::api::domain::normalizer::normalize_display_name(
                                &os.to_string_lossy(),
                            )
                            .into_owned();
                            (!s.is_empty()).then_some(s)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\\");
                if let Some((ini_rel, var)) = clean_k.split_once("::") {
                    let ini_bs = ini_rel.trim().replace('/', "\\");
                    let bare_var = var.trim().trim_start_matches('$');
                    format!("$\\{mods_dir_orig}\\{rel_clean}\\{ini_bs}\\{bare_var}")
                } else {
                    let bare_var = clean_k.trim_start_matches('$');
                    format!("$\\{mods_dir_orig}\\{rel_clean}\\mod.ini\\{bare_var}")
                }
            };
            Some((full_key, v.trim().to_string()))
        })
        .collect();

    if !missing.is_empty() {
        let base_insert = constants_end_idx.unwrap_or_else(|| {
            if !lines.is_empty() {
                if let Some(last) = terminators.last_mut() {
                    if *last == LineTerminator::None {
                        *last = default_eol;
                    }
                }
            }
            lines.push("[Constants]".to_string());
            terminators.push(default_eol);
            lines.len()
        });
        for (offset, (full_key, val)) in missing.into_iter().enumerate() {
            let insert_at = base_insert + offset;
            if insert_at > 0 && terminators.get(insert_at - 1) == Some(&LineTerminator::None) {
                terminators[insert_at - 1] = default_eol;
            }
            lines.insert(insert_at, format!("{full_key} = {val}"));
            terminators.insert(insert_at, default_eol);
            changed += 1;
        }
    }

    if changed > 0 {
        write_user_ini_lines(&user_ini_path, &lines, &terminators, encoding, had_bom)?;
    }
    Ok(changed)
}

/// Remove all `[Constants]` entries belonging strictly to `mod_folder` cleanly.
/// Shared explicit namespace entries claimed by another mod folder are preserved to avoid clobbering siblings.
pub fn reset_mod_user_ini_vars(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
) -> Result<usize, AppError> {
    let ns_index = NamespaceIndex::build(mods_path);
    reset_mod_user_ini_vars_with_index(instance_path, mods_path, mod_folder, &ns_index)
}

pub fn reset_mod_user_ini_vars_with_index(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
    ns_index: &NamespaceIndex,
) -> Result<usize, AppError> {
    let user_ini_path = resolve_user_ini_path(instance_path)?;
    let Some((lines, terminators, encoding, had_bom)) = read_user_ini_lines(&user_ini_path)? else {
        return Ok(0);
    };
    let rel = mod_folder.strip_prefix(mods_path).map_err(|_| {
        AppError::Validation("Mod folder is not inside configured Mods path".to_string())
    })?;
    let target_segs = normalize_rel_path_key(rel);
    if target_segs.is_empty() {
        return Ok(0);
    }
    let mods_dir = mods_dir_prefix(mods_path);

    let mut current_section = String::new();
    let mut kept_lines = Vec::with_capacity(lines.len());
    let mut kept_terms = Vec::with_capacity(terminators.len());
    let mut removed = 0usize;

    for (line, term) in lines.into_iter().zip(terminators) {
        if let Some(section) = super::document::parse_ini_section_name(&line) {
            current_section = section.to_string();
        } else if is_constants_section(&current_section) {
            if let Some((middle_norm, _, _, _, _)) = parse_constants_entry(&line, &mods_dir) {
                if prefix_matches(&middle_norm, &target_segs) {
                    removed += 1;
                    continue;
                }
            } else if let Some((ns_candidate, _, _, _)) = parse_namespace_entry(&line) {
                if let Some(targets) = ns_index.lookup(&ns_candidate) {
                    let matches_mod = targets
                        .iter()
                        .any(|t| prefix_matches(&t.mod_rel_norm, &target_segs));
                    let is_shared =
                        ns_index.is_shared_by_distinct_mods(&ns_candidate, &target_segs);
                    if matches_mod && !is_shared {
                        removed += 1;
                        continue;
                    }
                }
            }
        }
        kept_lines.push(line);
        kept_terms.push(term);
    }

    if removed > 0 {
        write_user_ini_lines(&user_ini_path, &kept_lines, &kept_terms, encoding, had_bom)?;
    }
    Ok(removed)
}

/// Remove `[Constants]` entries pointing to mod folders that no longer exist on disk.
pub fn purge_orphaned_user_ini_vars(
    instance_path: &Path,
    mods_path: &Path,
) -> Result<usize, AppError> {
    let user_ini_path = resolve_user_ini_path(instance_path)?;
    let Some((lines, terminators, encoding, had_bom)) = read_user_ini_lines(&user_ini_path)? else {
        return Ok(0);
    };
    let mods_dir = mods_dir_prefix(mods_path);

    let mut current_section = String::new();
    let mut kept_lines = Vec::with_capacity(lines.len());
    let mut kept_terms = Vec::with_capacity(terminators.len());
    let mut removed = 0usize;
    let mut existence_cache: HashMap<String, bool> = HashMap::new();

    for (line, term) in lines.into_iter().zip(terminators) {
        if let Some(section) = super::document::parse_ini_section_name(&line) {
            current_section = section.to_string();
        } else if is_constants_section(&current_section) {
            if let Some((_middle_norm, ini_rel, _, _, _)) = parse_constants_entry(&line, &mods_dir)
            {
                let exists = *existence_cache
                    .entry(ini_rel.clone())
                    .or_insert_with(|| resolve_existing_ini_mod_path(mods_path, &ini_rel));
                if !exists {
                    removed += 1;
                    continue;
                }
            }
        }
        kept_lines.push(line);
        kept_terms.push(term);
    }

    if removed > 0 {
        write_user_ini_lines(&user_ini_path, &kept_lines, &kept_terms, encoding, had_bom)?;
    }
    Ok(removed)
}

fn resolve_existing_ini_mod_path(mods_path: &Path, ini_rel: &str) -> bool {
    let parts: Vec<&str> = ini_rel.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return false;
    }
    let mut cursor = mods_path.to_path_buf();
    let dir_limit = if parts
        .last()
        .is_some_and(|p| p.to_ascii_lowercase().ends_with(".ini"))
    {
        parts.len().saturating_sub(1)
    } else {
        parts.len()
    };
    if dir_limit == 0 {
        return true;
    }
    for segment in &parts[..dir_limit] {
        let exact = cursor.join(segment);
        if exact.is_dir() {
            cursor = exact;
            continue;
        }
        let target_norm = normalize_segment_ignoring_disabled(segment);
        let Ok(read_dir) = fs::read_dir(&cursor) else {
            return false;
        };
        let found = read_dir.flatten().map(|e| e.path()).find(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| normalize_segment_ignoring_disabled(n) == target_norm)
        });
        match found {
            Some(next) => cursor = next,
            None => return false,
        }
    }
    true
}

/// Convenience wrapper accepting workspace path rewrites (`old_path` -> `new_path`).
pub fn migrate_workspace_rewrites(
    instance_path: &Path,
    mods_path: &Path,
    rewrites: &[crate::modules::workspace::api::domain::workspace::WorkspacePathRewrite],
) -> Result<usize, AppError> {
    if rewrites.is_empty() {
        return Ok(0);
    }
    let refs: Vec<(PathBuf, PathBuf)> = rewrites
        .iter()
        .map(|rw| (PathBuf::from(&rw.old_path), PathBuf::from(&rw.new_path)))
        .collect();
    let pairs: Vec<(&Path, &Path)> = refs
        .iter()
        .map(|(old, new)| (old.as_path(), new.as_path()))
        .collect();
    migrate_mod_paths_in_user_ini(instance_path, mods_path, &pairs)
}

/// Atomically migrate matching `$\<mods_dir>\<old_rel>\<rest>` prefixes in `d3dx_user.ini`
/// to `<new_rel>` when mod folders are renamed, moved across Object folders, or toggled.
pub fn migrate_mod_paths_in_user_ini(
    instance_path: &Path,
    mods_path: &Path,
    transitions: &[(&Path, &Path)],
) -> Result<usize, AppError> {
    if transitions.is_empty() {
        return Ok(0);
    }
    let user_ini_path = resolve_user_ini_path(instance_path)?;
    if !user_ini_path.exists() {
        return Ok(0);
    }
    let Some((mut lines, terminators, encoding, had_bom)) = read_user_ini_lines(&user_ini_path)?
    else {
        return Ok(0);
    };
    let mods_dir = mods_dir_prefix(mods_path);
    let mods_dir_orig = mods_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Mods");

    let mut pairs: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    for (old_abs, new_abs) in transitions {
        let Ok(old_rel) = old_abs.strip_prefix(mods_path) else {
            continue;
        };
        let Ok(new_rel) = new_abs.strip_prefix(mods_path) else {
            continue;
        };
        let old_norm = normalize_rel_path_key(old_rel);
        let new_raw: Vec<String> = new_rel
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(os) => {
                    let s = os.to_string_lossy().to_string();
                    (!s.is_empty()).then_some(s)
                }
                _ => None,
            })
            .collect();
        if !old_norm.is_empty() && !new_raw.is_empty() {
            pairs.push((old_norm, new_raw));
        }
    }
    if pairs.is_empty() {
        return Ok(0);
    }

    let mut current_section = String::new();
    let mut updated = 0usize;

    for line in &mut lines {
        if let Some(section) = super::document::parse_ini_section_name(line) {
            current_section = section.to_string();
            continue;
        }
        if !is_constants_section(&current_section) {
            continue;
        }
        let Some((middle_norm, ini_rel, var_name, val, _raw_key)) =
            parse_constants_entry(line, &mods_dir)
        else {
            continue;
        };
        let orig_ini_parts: Vec<&str> = ini_rel.split('\\').collect();
        for (old_norm, new_raw) in &pairs {
            if middle_norm.len() >= old_norm.len() && middle_norm[..old_norm.len()] == old_norm[..]
            {
                let mut rebuilt = new_raw.clone();
                if orig_ini_parts.len() > old_norm.len() {
                    for tail in &orig_ini_parts[old_norm.len()..] {
                        rebuilt.push((*tail).to_string());
                    }
                }
                let next_key = format!("$\\{mods_dir_orig}\\{}\\{var_name}", rebuilt.join("\\"));
                let next_line = format!("{next_key} = {val}");
                if *line != next_line {
                    *line = next_line;
                    updated += 1;
                }
                break;
            }
        }
    }

    if updated > 0 {
        write_user_ini_lines(&user_ini_path, &lines, &terminators, encoding, had_bom)?;
    }
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::{
        migrate_mod_paths_in_user_ini, purge_orphaned_user_ini_vars, read_mod_user_ini_vars,
        reset_mod_user_ini_vars, write_mod_user_ini_vars,
    };
    use std::collections::HashMap;
    use std::fs;

    #[test]
    fn lossless_read_write_reset_and_purge_preserves_globals_and_other_mods() {
        let dir = tempfile::tempdir().unwrap();
        let instance = dir.path();
        let mods = instance.join("Mods");
        let ayaka = mods.join("Ayaka/Dress");
        let raiden = mods.join("Raiden/Shogun");
        fs::create_dir_all(&ayaka).unwrap();
        fs::create_dir_all(&raiden).unwrap();

        let sample = "; Global comment\n[Logging]\ncalls = 0\n\n[Constants]\nglobal $sys = 1\n$\\mods\\Ayaka\\Dress\\mod.ini\\$swapvar = 2\n$\\mods\\Raiden\\Shogun\\mod.ini\\$cape = 0\n$\\mods\\DeletedChar\\GoneMod\\mod.ini\\$old = 1\n";
        fs::write(instance.join("d3dx_user.ini"), sample).unwrap();

        let vars = read_mod_user_ini_vars(instance, &mods, &ayaka).unwrap();
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].var_name, "$swapvar");
        assert_eq!(vars[0].value, "2");

        let mut updates = HashMap::new();
        updates.insert("$swapvar".to_string(), "3".to_string());
        updates.insert("$hat".to_string(), "1".to_string());
        assert_eq!(
            write_mod_user_ini_vars(instance, &mods, &ayaka, &updates).unwrap(),
            2
        );
        assert!(instance.join("d3dx_user.ini.bak").exists());

        let updated = read_mod_user_ini_vars(instance, &mods, &ayaka).unwrap();
        assert_eq!(updated.len(), 2);

        let purged = purge_orphaned_user_ini_vars(instance, &mods).unwrap();
        assert_eq!(purged, 1);

        let removed = reset_mod_user_ini_vars(instance, &mods, &ayaka).unwrap();
        assert_eq!(removed, 2);

        let content = fs::read_to_string(instance.join("d3dx_user.ini")).unwrap();
        assert!(content.contains("; Global comment"));
        assert!(content.contains("global $sys = 1"));
        assert!(content.contains("$cape = 0"));
        assert!(!content.contains("DeletedChar"));
        assert!(!content.contains("$swapvar"));
    }

    #[test]
    fn migrates_user_ini_paths_across_rename_move_and_disabled_toggle() {
        let dir = tempfile::tempdir().unwrap();
        let instance = dir.path();
        let mods = instance.join("Mods");
        let old_path = mods.join("UnnamedMod");
        let new_path = mods.join("Furina/FurinaDress");
        fs::create_dir_all(&new_path).unwrap();

        fs::write(
            instance.join("d3dx_user.ini"),
            "[Constants]\n$\\mods\\disabled unnamedmod\\mod.ini\\$dress = 2\n",
        )
        .unwrap();

        let migrated =
            migrate_mod_paths_in_user_ini(instance, &mods, &[(&old_path, &new_path)]).unwrap();
        assert_eq!(migrated, 1);

        let text = fs::read_to_string(instance.join("d3dx_user.ini")).unwrap();
        assert!(text.contains("$\\Mods\\Furina\\FurinaDress\\mod.ini\\$dress = 2"));
    }

    #[test]
    fn normalizes_disabled_underscore_and_double_disabled_segments() {
        let dir = tempfile::tempdir().unwrap();
        let instance = dir.path();
        let mods = instance.join("Mods");
        let disabled_mod = mods.join("DISABLED DISABLED Ayaka");
        fs::create_dir_all(&disabled_mod).unwrap();

        fs::write(
            instance.join("d3dx_user.ini"),
            "[Constants]\n$\\mods\\DISABLED_Ayaka\\sub\\mod.ini\\$swap = 1\n",
        )
        .unwrap();

        let vars = read_mod_user_ini_vars(instance, &mods, &disabled_mod).unwrap();
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].var_name, "$swap");
        assert_eq!(
            super::strip_mod_prefix_from_entry_rel(&mods, &disabled_mod, &vars[0].ini_rel_path),
            "sub/mod.ini"
        );
    }

    #[test]
    fn matches_namespace_format_case_insensitively_and_preserves_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let instance = dir.path();
        let mods = instance.join("Mods");
        let furina = mods.join("Furina").join("DISABLED Dress");
        fs::create_dir_all(&furina).unwrap();
        fs::write(
            furina.join("mod.ini"),
            "namespace = Team\\Furina_Dress\n[Constants]\nglobal persist $swapvar = 0\n",
        )
        .unwrap();

        fs::write(
            instance.join("d3dx_user.ini"),
            "[Constants]\n$\\team\\furina_dress\\$swapvar = 2\n$\\other_tool\\$flag = 1\n",
        )
        .unwrap();

        let vars = read_mod_user_ini_vars(instance, &mods, &furina).unwrap();
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].var_name, "$swapvar");
        assert_eq!(vars[0].value, "2");
        assert!(!vars[0].shared_namespace);

        let mut updates = std::collections::HashMap::new();
        updates.insert("$swapvar".to_string(), "3".to_string());
        let written = write_mod_user_ini_vars(instance, &mods, &furina, &updates).unwrap();
        assert_eq!(written, 1);

        let content = fs::read_to_string(instance.join("d3dx_user.ini")).unwrap();
        assert!(content.contains("$\\team\\furina_dress\\$swapvar = 3"));
        assert!(content.contains("$\\other_tool\\$flag = 1"));

        let purged = purge_orphaned_user_ini_vars(instance, &mods).unwrap();
        assert_eq!(purged, 0);

        let removed = reset_mod_user_ini_vars(instance, &mods, &furina).unwrap();
        assert_eq!(removed, 1);
        let after_reset = fs::read_to_string(instance.join("d3dx_user.ini")).unwrap();
        assert!(after_reset.contains("$\\other_tool\\$flag = 1"));
    }

    #[test]
    fn shared_namespace_flags_collision_and_prevents_silent_sibling_reset() {
        let dir = tempfile::tempdir().unwrap();
        let instance = dir.path();
        let mods = instance.join("Mods");
        let mod_a = mods.join("Char").join("ModA");
        let mod_b = mods.join("Char").join("ModB");
        fs::create_dir_all(&mod_a).unwrap();
        fs::create_dir_all(&mod_b).unwrap();
        fs::write(mod_a.join("a.ini"), "namespace = SharedNS\n").unwrap();
        fs::write(mod_b.join("b.ini"), "namespace = sharedns\n").unwrap();
        fs::write(
            instance.join("d3dx_user.ini"),
            "[Constants]\n$\\SharedNS\\$toggle = 1\n",
        )
        .unwrap();

        let vars_a = read_mod_user_ini_vars(instance, &mods, &mod_a).unwrap();
        assert_eq!(vars_a.len(), 1);
        assert!(vars_a[0].shared_namespace);

        let removed = reset_mod_user_ini_vars(instance, &mods, &mod_a).unwrap();
        assert_eq!(removed, 0);
        assert!(fs::read_to_string(instance.join("d3dx_user.ini"))
            .unwrap()
            .contains("$\\SharedNS\\$toggle = 1"));
    }
}
