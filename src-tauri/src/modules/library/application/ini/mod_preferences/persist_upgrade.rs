use super::{
    save_ini_with_updates, BulkPersistReportDto, IniDocument, ParsedConstDecl,
    PersistUpgradeReportDto, COMMAND_VAR_CYCLE_RE,
};
use crate::modules::library::application::ini::document::{
    list_ini_files, parse_ini_section_name, parse_ini_var_line, read_ini_document, IniReadMode,
};
use crate::modules::library::application::ini::write::{
    ensure_orig_backup_for_file, restore_orig_backup_for_file,
};
use crate::shared::errors::AppError;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn parse_constants_decl(trimmed: &str, line_idx: usize) -> Option<ParsedConstDecl> {
    let parsed = parse_ini_var_line(trimmed)?;
    let qualifier = if parsed.is_local {
        Some("local".to_string())
    } else if parsed.is_persisted {
        Some("persist".to_string())
    } else if parsed.is_global {
        Some("global".to_string())
    } else {
        None
    };
    Some(ParsedConstDecl {
        var_name: parsed.var_name,
        default_val: parsed.value,
        qualifier,
        is_global: parsed.is_global,
        is_persisted: parsed.is_persisted,
        line_idx,
    })
}

pub(super) fn update_present_if_depth(trimmed: &str, present_if_depth: &mut usize) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("if ") || lower.starts_with("if\t") {
        *present_if_depth += 1;
        return true;
    }
    if lower == "else"
        || lower.starts_with("else if ")
        || lower.starts_with("else if\t")
        || lower.starts_with("else\t")
        || lower.starts_with("elif ")
    {
        return true;
    }
    if lower.starts_with("endif") {
        *present_if_depth = present_if_depth.saturating_sub(1);
        return true;
    }
    false
}

pub(super) fn format_constants_var_line(raw_line: &str, var_name: &str, value: &str) -> String {
    let indent_len = raw_line.len() - raw_line.trim_start().len();
    let indent = &raw_line[..indent_len];
    let comment_suffix = raw_line
        .find([';', '#'])
        .map(|idx| {
            let mut prefix_start = idx;
            let bytes = raw_line.as_bytes();
            while prefix_start > indent_len && matches!(bytes[prefix_start - 1], b' ' | b'\t') {
                prefix_start -= 1;
            }
            &raw_line[prefix_start..]
        })
        .unwrap_or("");
    format!("{indent}global persist {var_name} = {value}{comment_suffix}")
}

pub(super) fn analyze_ini_toggle_scope(
    raw_lines: &[String],
) -> (Vec<ParsedConstDecl>, HashSet<String>, HashSet<String>) {
    let mut in_constants = false;
    let mut in_present = false;
    let mut present_if_depth = 0usize;
    let mut current_section_lower = String::new();
    let mut decls = Vec::new();
    let mut toggled_vars = HashSet::new();
    let mut frame_reset_vars = HashSet::new();

    for (line_idx, line) in raw_lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(sec) = parse_ini_section_name(trimmed) {
            current_section_lower = sec.to_ascii_lowercase();
            in_constants = current_section_lower == "constants";
            in_present = current_section_lower == "present";
            present_if_depth = 0;
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if in_constants {
            if let Some(decl) = parse_constants_decl(trimmed, line_idx) {
                decls.push(decl);
            }
            continue;
        }
        if in_present {
            if update_present_if_depth(trimmed, &mut present_if_depth) {
                continue;
            }
            if present_if_depth == 0 {
                if let Some(caps) = COMMAND_VAR_CYCLE_RE.captures(trimmed) {
                    frame_reset_vars
                        .insert(caps[1].trim().trim_start_matches('$').to_ascii_lowercase());
                }
            }
        }
        if current_section_lower.starts_with("key")
            || current_section_lower.starts_with("commandlist")
        {
            if let Some(caps) = COMMAND_VAR_CYCLE_RE.captures(trimmed) {
                toggled_vars.insert(caps[1].trim().trim_start_matches('$').to_ascii_lowercase());
            }
        }
    }

    (decls, toggled_vars, frame_reset_vars)
}

/// Safely upgrade unpersisted `[Constants]` toggle/cycle variables in `mod_folder` to `global persist`
/// after preserving `<ini>.emmm.orig` and rotating `.bak` backups.
pub fn enable_mod_ini_persist(
    mod_folder: &Path,
) -> Result<(PersistUpgradeReportDto, Vec<PathBuf>), AppError> {
    let ini_files = list_ini_files(mod_folder)?;
    enable_ini_files_persist(&ini_files)
}

pub fn enable_ini_files_persist(
    ini_files: &[PathBuf],
) -> Result<(PersistUpgradeReportDto, Vec<PathBuf>), AppError> {
    let mut updated_files = 0u32;
    let mut updated_vars = 0u32;
    let mut skipped_files = Vec::new();
    let mut frame_reset_skipped = Vec::new();
    let mut touched_paths = Vec::new();

    let mut parsed_docs: Vec<(PathBuf, IniDocument, Vec<ParsedConstDecl>)> = Vec::new();
    let mut mod_toggled_vars = HashSet::new();
    let mut mod_frame_reset_vars = HashSet::new();

    for ini_path in ini_files {
        let Ok(doc) = read_ini_document(ini_path) else {
            continue;
        };
        if doc.mode == IniReadMode::RawFallback {
            let label = ini_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.ini")
                .to_string();
            skipped_files.push(label);
            continue;
        }
        let (decls, toggled_vars, frame_reset_vars) = analyze_ini_toggle_scope(&doc.raw_lines);
        mod_toggled_vars.extend(toggled_vars);
        mod_frame_reset_vars.extend(frame_reset_vars);
        parsed_docs.push((ini_path.clone(), doc, decls));
    }

    for (ini_path, doc, decls) in parsed_docs {
        let mut updates = Vec::new();
        for decl in decls {
            if decl.is_persisted || decl.qualifier.as_deref() == Some("local") {
                continue;
            }
            let key_lower = decl
                .var_name
                .trim()
                .trim_start_matches('$')
                .to_ascii_lowercase();
            if !mod_toggled_vars.contains(&key_lower) {
                continue;
            }
            if mod_frame_reset_vars.contains(&key_lower) {
                frame_reset_skipped.push(decl.var_name);
                continue;
            }
            let new_line = format_constants_var_line(
                &doc.raw_lines[decl.line_idx],
                &decl.var_name,
                &decl.default_val,
            );
            if doc.raw_lines[decl.line_idx] != new_line {
                updates.push((decl.line_idx, new_line));
            }
        }
        if updates.is_empty() {
            continue;
        }
        ensure_orig_backup_for_file(&ini_path)?;
        save_ini_with_updates(&doc, &doc.source_hash, &updates)?;
        updated_files += 1;
        updated_vars += updates.len() as u32;
        touched_paths.push(ini_path);
    }

    Ok((
        PersistUpgradeReportDto {
            updated_files,
            updated_vars,
            skipped_files,
            frame_reset_skipped,
        },
        touched_paths,
    ))
}

/// Restore any modified `.ini` in `mod_folder` from its `.emmm.orig` first-touch snapshot.
pub fn restore_mod_ini_orig_backups(mod_folder: &Path) -> Result<(u32, Vec<PathBuf>), AppError> {
    let ini_files = list_ini_files(mod_folder)?;
    let mut restored = 0u32;
    let mut touched_paths = Vec::new();
    for ini_path in ini_files {
        if restore_orig_backup_for_file(&ini_path)? {
            restored += 1;
            touched_paths.push(ini_path);
        }
    }
    Ok((restored, touched_paths))
}

pub(crate) fn collect_mod_ini_groups(
    mods_path: &Path,
) -> Result<BTreeMap<PathBuf, Vec<PathBuf>>, AppError> {
    fn walk(
        mods_path: &Path,
        dir: &Path,
        depth: usize,
        groups: &mut BTreeMap<PathBuf, Vec<PathBuf>>,
    ) -> Result<(), AppError> {
        if depth > 4 {
            return Ok(());
        }
        let Ok(read_dir) = fs::read_dir(dir) else {
            return Ok(());
        };
        for entry in read_dir.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with('.') {
                continue;
            }
            if ft.is_dir() {
                if name_str.eq_ignore_ascii_case("backup")
                    || name_str.eq_ignore_ascii_case("backups")
                {
                    continue;
                }
                walk(mods_path, &path, depth + 1, groups)?;
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let is_ini = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ini"));
            if !is_ini
                || name_str.eq_ignore_ascii_case("desktop.ini")
                || crate::modules::workspace::api::domain::normalizer::is_disabled_folder(&name_str)
            {
                continue;
            }
            let rel = path.strip_prefix(mods_path).unwrap_or(&path);
            let components: Vec<_> = rel
                .components()
                .filter_map(|c| match c {
                    std::path::Component::Normal(os) => Some(PathBuf::from(os)),
                    _ => None,
                })
                .collect();
            let mod_key = if components.len() >= 3 {
                mods_path.join(&components[0]).join(&components[1])
            } else if components.len() >= 2 {
                mods_path.join(&components[0])
            } else {
                dir.to_path_buf()
            };
            groups.entry(mod_key).or_default().push(path);
        }
        Ok(())
    }

    let mut groups = BTreeMap::new();
    if mods_path.is_dir() {
        walk(mods_path, mods_path, 0, &mut groups)?;
    }
    Ok(groups)
}

fn count_upgradeable_vars_in_inis(ini_files: &[PathBuf]) -> u32 {
    let mut all_decls: Vec<ParsedConstDecl> = Vec::new();
    let mut mod_toggled_vars = HashSet::new();
    let mut mod_frame_reset_vars = HashSet::new();

    for ini_path in ini_files {
        let Ok(doc) = read_ini_document(ini_path) else {
            continue;
        };
        if doc.mode == IniReadMode::RawFallback {
            continue;
        }
        let (decls, toggled_vars, frame_reset_vars) = analyze_ini_toggle_scope(&doc.raw_lines);
        all_decls.extend(decls);
        mod_toggled_vars.extend(toggled_vars);
        mod_frame_reset_vars.extend(frame_reset_vars);
    }

    let mut count = 0u32;
    for decl in all_decls {
        if decl.is_persisted || decl.qualifier.as_deref() == Some("local") {
            continue;
        }
        let key_lower = decl
            .var_name
            .trim()
            .trim_start_matches('$')
            .to_ascii_lowercase();
        if mod_toggled_vars.contains(&key_lower) && !mod_frame_reset_vars.contains(&key_lower) {
            count += 1;
        }
    }
    count
}

/// Scan every mod folder under `mods_path` (both active and disabled) for unpersisted toggle variables.
pub fn scan_unpersisted_game_mods(mods_path: &Path) -> Result<BulkPersistReportDto, AppError> {
    let groups = collect_mod_ini_groups(mods_path)?;
    let scanned_mods = groups.len() as u32;
    let mut affected_mods = 0u32;
    let mut unpersisted_vars = 0u32;
    let mut mod_names = Vec::new();

    for (mod_folder, ini_files) in groups {
        let pending = count_upgradeable_vars_in_inis(&ini_files);
        if pending > 0 {
            affected_mods += 1;
            unpersisted_vars += pending;
            if mod_names.len() < 50 {
                let name = mod_folder
                    .strip_prefix(mods_path)
                    .unwrap_or(&mod_folder)
                    .to_string_lossy()
                    .replace('\\', "/");
                mod_names.push(name);
            }
        }
    }

    Ok(BulkPersistReportDto {
        scanned_mods,
        affected_mods,
        unpersisted_vars,
        updated_files: 0,
        updated_vars: 0,
        skipped_files: Vec::new(),
        mod_names,
    })
}

/// Safely upgrade all upgradeable toggle/cycle variables across `mods_path` to `global persist`
/// with automatic `.emmm.orig` and rotating `.bak` backups.
pub fn enable_all_mods_persist(
    mods_path: &Path,
) -> Result<(BulkPersistReportDto, Vec<PathBuf>), AppError> {
    let groups = collect_mod_ini_groups(mods_path)?;
    let scanned_mods = groups.len() as u32;
    let mut affected_mods = 0u32;
    let mut unpersisted_vars = 0u32;
    let mut updated_files = 0u32;
    let mut updated_vars = 0u32;
    let mut skipped_files = Vec::new();
    let mut mod_names = Vec::new();
    let mut touched_paths = Vec::new();

    for (mod_folder, ini_files) in groups {
        let pending = count_upgradeable_vars_in_inis(&ini_files);
        if pending == 0 {
            continue;
        }
        affected_mods += 1;
        unpersisted_vars += pending;
        if mod_names.len() < 50 {
            let name = mod_folder
                .strip_prefix(mods_path)
                .unwrap_or(&mod_folder)
                .to_string_lossy()
                .replace('\\', "/");
            mod_names.push(name);
        }
        let (report, touched) = enable_ini_files_persist(&ini_files)?;
        updated_files += report.updated_files;
        updated_vars += report.updated_vars;
        skipped_files.extend(report.skipped_files);
        touched_paths.extend(touched);
    }

    Ok((
        BulkPersistReportDto {
            scanned_mods,
            affected_mods,
            unpersisted_vars,
            updated_files,
            updated_vars,
            skipped_files,
            mod_names,
        },
        touched_paths,
    ))
}
