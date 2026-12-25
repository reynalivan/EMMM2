use super::document::{
    list_ini_files, parse_ini_section_name, read_ini_document, IniDocument, IniReadMode,
    NewlineStyle,
};
use super::encoding::LineTerminator;
use super::mod_preferences::collect_mod_ini_groups;
use super::syntax::strip_3dmigoto_comment;
use super::write::{ensure_orig_backup_for_file, save_ini_with_transformed_lines};
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const SWAPLOCK_HELPER_INI: &str = ".emmm_swaplock.ini";
pub(super) const SWAPLOCK_HELPER_DATA_DIR: &str = ".emmm_data";
pub(super) const SWAPLOCK_LOCKED_TXT: &str = "swaplock_locked.txt";
pub(super) const SWAPLOCK_UNLOCKED_TXT: &str = "swaplock_unlocked.txt";
pub(super) const SWAPLOCK_NAMESPACE: &str = r"EMMM\SwapLock";
pub(super) const SWAPLOCK_VAR_NAME: &str = "emmm_swaplocked";
pub(super) const SWAPLOCK_COND_EXPR: &str = r"$\EMMM\SwapLock\emmm_swaplocked == 0";
pub(super) const SWAPLOCK_KEY_SECTION: &str = "KeyEMMM_ToggleSwapLock";
pub(super) const DEFAULT_SWAPLOCK_KEY: &str = "VK_OEM_5";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SwapLockKeyFilter {
    All,
    GameplayColliding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SwapLockApplyInput {
    pub toggle_key: String,
    pub filter: SwapLockKeyFilter,
    pub hud_notice: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SwapLockStatusDto {
    pub helper_exists: bool,
    pub toggle_key: String,
    pub hud_notice: bool,
    pub locked_mods: u32,
    pub locked_sections: u32,
    pub scanned_mods: u32,
    pub can_hud_notice: bool,
    pub sample_mod_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SwapLockReportDto {
    pub scanned_mods: u32,
    pub affected_mods: u32,
    pub updated_files: u32,
    pub processed_sections: u32,
    pub already_locked_sections: u32,
    pub skipped_non_colliding_sections: u32,
    pub unlocked_sections: u32,
    pub helper_written: bool,
    pub helper_removed: bool,
    pub mod_names: Vec<String>,
}

mod key_syntax;
use key_syntax::*;
pub use key_syntax::{is_gameplay_colliding_key, normalize_swaplock_key, swaplock_helper_path};

#[derive(Debug)]
struct KeySectionBlock {
    header_idx: usize,
    section_name: String,
    indent: String,
    has_binding: bool,
    collides_gameplay: bool,
    condition_line_idx: Option<usize>,
    condition_expr: Option<String>,
}

fn scan_key_sections(doc: &IniDocument) -> Vec<KeySectionBlock> {
    let mut blocks = Vec::new();
    let mut current: Option<KeySectionBlock> = None;

    for (idx, line) in doc.raw_lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if let Some(done) = current.take() {
                blocks.push(done);
            }
            if let Some(sec) = parse_ini_section_name(trimmed) {
                if sec
                    .get(..3)
                    .is_some_and(|head| head.eq_ignore_ascii_case("key"))
                    && !sec.eq_ignore_ascii_case(SWAPLOCK_KEY_SECTION)
                {
                    current = Some(KeySectionBlock {
                        header_idx: idx,
                        section_name: sec.to_string(),
                        indent: String::new(),
                        has_binding: false,
                        collides_gameplay: false,
                        condition_line_idx: None,
                        condition_expr: None,
                    });
                }
            }
            continue;
        }
        let Some(block) = current.as_mut() else {
            continue;
        };
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if block.indent.is_empty() {
            let indent_len = line.len() - line.trim_start().len();
            block.indent = line[..indent_len].to_string();
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let prop = lhs.trim();
        let val = strip_3dmigoto_comment(rhs);
        if prop.eq_ignore_ascii_case("key") || prop.eq_ignore_ascii_case("back") {
            block.has_binding = true;
            if is_gameplay_colliding_key(val) {
                block.collides_gameplay = true;
            }
        } else if prop.eq_ignore_ascii_case("condition") && block.condition_line_idx.is_none() {
            block.condition_line_idx = Some(idx);
            block.condition_expr = Some(val.to_string());
        }
    }

    if let Some(done) = current.take() {
        blocks.push(done);
    }
    blocks
}

#[derive(Debug, Default)]
struct IniLockFileOutcome {
    changed: bool,
    processed_sections: u32,
    already_locked_sections: u32,
    skipped_non_colliding_sections: u32,
}

fn lock_ini_document(
    ini_path: &Path,
    filter: SwapLockKeyFilter,
) -> Result<IniLockFileOutcome, AppError> {
    let doc = read_ini_document(ini_path)?;
    if doc.mode == IniReadMode::RawFallback {
        return Ok(IniLockFileOutcome::default());
    }
    let blocks = scan_key_sections(&doc);
    let mut outcome = IniLockFileOutcome::default();
    let mut lines = doc.raw_lines.clone();
    let mut terminators = doc.line_terminators.clone();
    let default_term = match doc.newline_style {
        NewlineStyle::CrLf => LineTerminator::CrLf,
        NewlineStyle::Lf => LineTerminator::Lf,
    };

    let mut insertions: Vec<(usize, String)> = Vec::new();
    for block in blocks {
        if !block.has_binding
            || block
                .section_name
                .eq_ignore_ascii_case(SWAPLOCK_KEY_SECTION)
        {
            continue;
        }
        if block
            .condition_expr
            .as_deref()
            .is_some_and(contains_swaplock_marker)
        {
            outcome.already_locked_sections += 1;
            continue;
        }
        if filter == SwapLockKeyFilter::GameplayColliding && !block.collides_gameplay {
            outcome.skipped_non_colliding_sections += 1;
            continue;
        }
        match block.condition_line_idx {
            Some(line_idx) => {
                if let Some(wrapped) = wrap_condition_expr(block.condition_expr.as_deref()) {
                    let (code, comment) = split_code_and_comment(&lines[line_idx]);
                    let indent_len = code.len() - code.trim_start().len();
                    let indent = &code[..indent_len];
                    lines[line_idx] = format!("{indent}condition = {wrapped}{comment}");
                    outcome.processed_sections += 1;
                }
            }
            None => {
                let Some(wrapped) = wrap_condition_expr(None) else {
                    continue;
                };
                insertions.push((
                    block.header_idx + 1,
                    format!("{}condition = {wrapped}", block.indent),
                ));
                outcome.processed_sections += 1;
            }
        }
    }

    if outcome.processed_sections == 0 {
        return Ok(outcome);
    }

    insertions.sort_by_key(|item| std::cmp::Reverse(item.0));
    for (insert_idx, new_line) in insertions {
        let term = if insert_idx == lines.len() {
            if let Some(last_term) = terminators.last_mut() {
                if *last_term == LineTerminator::None {
                    *last_term = default_term;
                }
            }
            LineTerminator::None
        } else {
            default_term
        };
        lines.insert(insert_idx, new_line);
        terminators.insert(insert_idx, term);
    }

    ensure_orig_backup_for_file(ini_path)?;
    save_ini_with_transformed_lines(&doc, &doc.source_hash, &lines, &terminators)?;
    outcome.changed = true;
    Ok(outcome)
}

fn unlock_ini_document(ini_path: &Path) -> Result<(bool, u32), AppError> {
    let doc = read_ini_document(ini_path)?;
    if doc.mode == IniReadMode::RawFallback {
        return Ok((false, 0));
    }
    let blocks = scan_key_sections(&doc);
    let mut lines = doc.raw_lines.clone();
    let mut terminators = doc.line_terminators.clone();
    let mut removals = Vec::new();
    let mut unlocked = 0u32;

    for block in blocks {
        let (Some(line_idx), Some(expr)) =
            (block.condition_line_idx, block.condition_expr.as_deref())
        else {
            continue;
        };
        let Some(unwrapped) = unwrap_condition_expr(expr) else {
            continue;
        };
        match unwrapped {
            Some(restored_expr) => {
                let (code, comment) = split_code_and_comment(&lines[line_idx]);
                let indent_len = code.len() - code.trim_start().len();
                let indent = &code[..indent_len];
                lines[line_idx] = format!("{indent}condition = {restored_expr}{comment}");
            }
            None => {
                removals.push(line_idx);
            }
        }
        unlocked += 1;
    }

    if unlocked == 0 {
        return Ok((false, 0));
    }

    removals.sort_unstable_by(|a, b| b.cmp(a));
    for idx in removals {
        lines.remove(idx);
        terminators.remove(idx);
    }
    if doc.line_terminators.last() == Some(&LineTerminator::None) {
        if let Some(last) = terminators.last_mut() {
            *last = LineTerminator::None;
        }
    }

    save_ini_with_transformed_lines(&doc, &doc.source_hash, &lines, &terminators)?;
    Ok((true, unlocked))
}

pub fn read_swaplock_helper_metadata(mods_path: &Path) -> (bool, String, bool) {
    let path = swaplock_helper_path(mods_path);
    let Ok(text) = fs::read_to_string(&path) else {
        return (false, DEFAULT_SWAPLOCK_KEY.to_string(), false);
    };
    let mut toggle_key = DEFAULT_SWAPLOCK_KEY.to_string();
    let mut in_toggle = false;
    let mut has_hud = false;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if let Some(sec) = parse_ini_section_name(trimmed) {
            in_toggle = sec.eq_ignore_ascii_case(SWAPLOCK_KEY_SECTION);
            continue;
        }
        if trimmed.contains("PrintText") {
            has_hud = true;
        }
        if in_toggle {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("key") {
                    let val = strip_3dmigoto_comment(v);
                    if !val.is_empty() {
                        toggle_key = val.replace(' ', "+").to_ascii_uppercase();
                    }
                }
            }
        }
    }
    (true, toggle_key, has_hud)
}

fn generate_swaplock_helper_ini(binding_line: &str, text_namespace: Option<&str>) -> String {
    let mut lines = vec![
        "; Generated by EMMM2 — Master SwapLock guard. Do not edit manually.".to_string(),
        format!("namespace = {SWAPLOCK_NAMESPACE}"),
        String::new(),
        "[Constants]".to_string(),
        format!("global persist ${SWAPLOCK_VAR_NAME} = 0"),
    ];
    if text_namespace.is_some() {
        lines.push("global $emmm_swaplock_prev = 0".to_string());
        lines.push("global $emmm_swaplock_notice_until = 0".to_string());
    }
    lines.extend([
        String::new(),
        format!("[{SWAPLOCK_KEY_SECTION}]"),
        format!("key = {binding_line}"),
        "type = cycle".to_string(),
        format!("${SWAPLOCK_VAR_NAME} = 0, 1"),
    ]);

    if let Some(ns) = text_namespace {
        lines.extend([
            String::new(),
            "[Present]".to_string(),
            format!("if ${SWAPLOCK_VAR_NAME} != $emmm_swaplock_prev"),
            "    $emmm_swaplock_notice_until = time + 2.0".to_string(),
            format!("    $emmm_swaplock_prev = ${SWAPLOCK_VAR_NAME}"),
            "endif".to_string(),
            "if time < $emmm_swaplock_notice_until".to_string(),
            format!("    if ${SWAPLOCK_VAR_NAME} == 1"),
            format!("        Resource\\{ns}\\Text = ref ResourceEMMM_SwapLockLocked"),
            "    else".to_string(),
            format!("        Resource\\{ns}\\Text = ref ResourceEMMM_SwapLockUnlocked"),
            "    endif".to_string(),
            format!("    Resource\\{ns}\\TextParams = ref ResourceEMMM_SwapLockBox"),
            format!("    run = CommandList\\{ns}\\PrintText"),
            "endif".to_string(),
            String::new(),
            "[ResourceEMMM_SwapLockBox]".to_string(),
            "type = StructuredBuffer".to_string(),
            "array = 1".to_string(),
            "data = R32_FLOAT  0.30 0.92 0.96 0.80  1.00 1.00 1.00 1.00  0.06 0.07 0.09 0.78  0.02 0.02  3 1  2  1.00".to_string(),
            String::new(),
            "[ResourceEMMM_SwapLockLocked]".to_string(),
            "type = buffer".to_string(),
            "format = R8_UINT".to_string(),
            format!("filename = {SWAPLOCK_HELPER_DATA_DIR}/{SWAPLOCK_LOCKED_TXT}"),
            String::new(),
            "[ResourceEMMM_SwapLockUnlocked]".to_string(),
            "type = buffer".to_string(),
            "format = R8_UINT".to_string(),
            format!("filename = {SWAPLOCK_HELPER_DATA_DIR}/{SWAPLOCK_UNLOCKED_TXT}"),
        ]);
    }
    lines.push(String::new());
    lines.join("\r\n")
}

fn write_swaplock_helper_files(
    mods_path: &Path,
    normalized_key: &str,
    text_namespace: Option<&str>,
) -> Result<(bool, Vec<PathBuf>), AppError> {
    let mut touched = Vec::new();
    if text_namespace.is_some() {
        let data_dir = swaplock_notice_dir(mods_path);
        fs::create_dir_all(&data_dir)?;
        let locked_path = data_dir.join(SWAPLOCK_LOCKED_TXT);
        let unlocked_path = data_dir.join(SWAPLOCK_UNLOCKED_TXT);
        atomic_write(&locked_path, b"Swapkeys Locked")?;
        atomic_write(&unlocked_path, b"Swapkeys Unlocked")?;
        touched.push(locked_path);
        touched.push(unlocked_path);
    }

    let helper_path = swaplock_helper_path(mods_path);
    let content =
        generate_swaplock_helper_ini(&format_ini_key_binding(normalized_key), text_namespace);
    let changed = fs::read(&helper_path).ok().as_deref() != Some(content.as_bytes());
    if changed {
        atomic_write(&helper_path, content.as_bytes())?;
        touched.push(helper_path);
    }
    Ok((changed, touched))
}

fn remove_swaplock_helper_files(mods_path: &Path) -> Result<(bool, Vec<PathBuf>), AppError> {
    let mut removed = false;
    let mut touched = Vec::new();
    for path in [
        swaplock_helper_path(mods_path),
        swaplock_notice_dir(mods_path).join(SWAPLOCK_LOCKED_TXT),
        swaplock_notice_dir(mods_path).join(SWAPLOCK_UNLOCKED_TXT),
    ] {
        match fs::remove_file(&path) {
            Ok(()) => {
                removed = true;
                touched.push(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(AppError::Io(err.to_string())),
        }
    }
    Ok((removed, touched))
}

fn count_locked_sections_in_inis(ini_files: &[PathBuf]) -> u32 {
    let mut locked = 0u32;
    for ini_path in ini_files {
        let Ok(doc) = read_ini_document(ini_path) else {
            continue;
        };
        if doc.mode == IniReadMode::RawFallback {
            continue;
        }
        for block in scan_key_sections(&doc) {
            if block
                .condition_expr
                .as_deref()
                .is_some_and(contains_swaplock_marker)
            {
                locked += 1;
            }
        }
    }
    locked
}

type SwapLockGroupEntry = (PathBuf, Vec<PathBuf>);

fn resolve_swaplock_groups(
    mods_path: &Path,
    mod_folder: Option<&Path>,
    target_roots: Option<&[PathBuf]>,
) -> Result<(Vec<SwapLockGroupEntry>, bool), AppError> {
    if let Some(target) = mod_folder {
        let inis = list_ini_files(target)?;
        return Ok((vec![(target.to_path_buf(), inis)], false));
    }
    if let Some(roots) = target_roots {
        let mut unique = std::collections::BTreeSet::new();
        for root in roots {
            if root.is_dir() && root.starts_with(mods_path) {
                unique.insert(root.clone());
            }
        }
        let mut groups = Vec::with_capacity(unique.len());
        for root in unique {
            let inis = list_ini_files(&root)?;
            groups.push((root, inis));
        }
        return Ok((groups, false));
    }
    Ok((
        collect_mod_ini_groups(mods_path)?.into_iter().collect(),
        true,
    ))
}

pub fn inspect_swaplock_status(
    mods_path: &Path,
    mod_folder: Option<&Path>,
    text_namespace: Option<&str>,
) -> Result<SwapLockStatusDto, AppError> {
    inspect_swaplock_status_for_scope(mods_path, mod_folder, None, text_namespace)
}

pub fn inspect_swaplock_status_for_scope(
    mods_path: &Path,
    mod_folder: Option<&Path>,
    target_roots: Option<&[PathBuf]>,
    text_namespace: Option<&str>,
) -> Result<SwapLockStatusDto, AppError> {
    let (helper_exists, toggle_key, hud_notice) = read_swaplock_helper_metadata(mods_path);
    let can_hud_notice = text_namespace.is_some();

    let (groups, _) = resolve_swaplock_groups(mods_path, mod_folder, target_roots)?;
    let scanned_mods = groups.len() as u32;
    let mut locked_mods = 0u32;
    let mut locked_sections = 0u32;
    let mut sample_mod_names = Vec::new();
    for (folder, inis) in groups {
        let count = count_locked_sections_in_inis(&inis);
        if count > 0 {
            locked_mods += 1;
            locked_sections += count;
            if sample_mod_names.len() < 40 {
                let name = folder
                    .strip_prefix(mods_path)
                    .unwrap_or(&folder)
                    .to_string_lossy()
                    .replace('\\', "/");
                sample_mod_names.push(name);
            }
        }
    }

    Ok(SwapLockStatusDto {
        helper_exists,
        toggle_key,
        hud_notice,
        locked_mods,
        locked_sections,
        scanned_mods,
        can_hud_notice,
        sample_mod_names,
    })
}

pub fn apply_swaplock(
    mods_path: &Path,
    mod_folder: Option<&Path>,
    input: &SwapLockApplyInput,
    text_namespace: Option<&str>,
) -> Result<(SwapLockReportDto, Vec<PathBuf>), AppError> {
    apply_swaplock_for_scope(mods_path, mod_folder, None, input, text_namespace)
}

pub fn apply_swaplock_for_scope(
    mods_path: &Path,
    mod_folder: Option<&Path>,
    target_roots: Option<&[PathBuf]>,
    input: &SwapLockApplyInput,
    text_namespace: Option<&str>,
) -> Result<(SwapLockReportDto, Vec<PathBuf>), AppError> {
    let normalized_key = normalize_swaplock_key(&input.toggle_key)?;
    let hud_ns = input.hud_notice.then_some(text_namespace).flatten();
    let mut touched_paths = Vec::new();

    let (groups, _) = resolve_swaplock_groups(mods_path, mod_folder, target_roots)?;

    let scanned_mods = groups.len() as u32;
    let mut affected_mods = 0u32;
    let mut updated_files = 0u32;
    let mut processed_sections = 0u32;
    let mut already_locked_sections = 0u32;
    let mut skipped_non_colliding_sections = 0u32;
    let mut mod_names = Vec::new();

    for (folder, inis) in groups {
        let mut mod_processed = 0u32;
        for ini_path in inis {
            let outcome = lock_ini_document(&ini_path, input.filter)?;
            processed_sections += outcome.processed_sections;
            already_locked_sections += outcome.already_locked_sections;
            skipped_non_colliding_sections += outcome.skipped_non_colliding_sections;
            if outcome.changed {
                updated_files += 1;
                mod_processed += outcome.processed_sections;
                touched_paths.push(ini_path);
            }
        }
        if mod_processed > 0 {
            affected_mods += 1;
            if mod_names.len() < 40 {
                let name = folder
                    .strip_prefix(mods_path)
                    .unwrap_or(&folder)
                    .to_string_lossy()
                    .replace('\\', "/");
                mod_names.push(name);
            }
        }
    }

    let helper_written = if processed_sections > 0 || already_locked_sections > 0 {
        let (written, helper_touched) =
            write_swaplock_helper_files(mods_path, &normalized_key, hud_ns)?;
        touched_paths.extend(helper_touched);
        written
    } else {
        false
    };

    Ok((
        SwapLockReportDto {
            scanned_mods,
            affected_mods,
            updated_files,
            processed_sections,
            already_locked_sections,
            skipped_non_colliding_sections,
            unlocked_sections: 0,
            helper_written,
            helper_removed: false,
            mod_names,
        },
        touched_paths,
    ))
}

pub fn unlock_swaplock(
    mods_path: &Path,
    mod_folder: Option<&Path>,
) -> Result<(SwapLockReportDto, Vec<PathBuf>), AppError> {
    unlock_swaplock_for_scope(mods_path, mod_folder, None)
}

pub fn unlock_swaplock_for_scope(
    mods_path: &Path,
    mod_folder: Option<&Path>,
    target_roots: Option<&[PathBuf]>,
) -> Result<(SwapLockReportDto, Vec<PathBuf>), AppError> {
    let mut touched_paths = Vec::new();
    let (groups, is_full_game) = resolve_swaplock_groups(mods_path, mod_folder, target_roots)?;

    let scanned_mods = groups.len() as u32;
    let mut affected_mods = 0u32;
    let mut updated_files = 0u32;
    let mut unlocked_sections = 0u32;
    let mut mod_names = Vec::new();

    for (folder, inis) in groups {
        let mut mod_unlocked = 0u32;
        for ini_path in inis {
            let (changed, count) = unlock_ini_document(&ini_path)?;
            if changed {
                updated_files += 1;
                unlocked_sections += count;
                mod_unlocked += count;
                touched_paths.push(ini_path);
            }
        }
        if mod_unlocked > 0 {
            affected_mods += 1;
            if mod_names.len() < 40 {
                let name = folder
                    .strip_prefix(mods_path)
                    .unwrap_or(&folder)
                    .to_string_lossy()
                    .replace('\\', "/");
                mod_names.push(name);
            }
        }
    }

    let remaining_locked = if is_full_game {
        0
    } else {
        inspect_swaplock_status(mods_path, None, None)?.locked_sections
    };
    let helper_removed = if remaining_locked == 0 {
        let (removed, helper_touched) = remove_swaplock_helper_files(mods_path)?;
        touched_paths.extend(helper_touched);
        removed
    } else {
        false
    };

    Ok((
        SwapLockReportDto {
            scanned_mods,
            affected_mods,
            updated_files,
            processed_sections: 0,
            already_locked_sections: 0,
            skipped_non_colliding_sections: 0,
            unlocked_sections,
            helper_written: false,
            helper_removed,
            mod_names,
        },
        touched_paths,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn key_collision_filter_distinguishes_gameplay_keys_and_combos() {
        assert!(is_gameplay_colliding_key("e"));
        assert!(is_gameplay_colliding_key("1"));
        assert!(is_gameplay_colliding_key("SPACE"));
        assert!(is_gameplay_colliding_key("VK_LBUTTON"));
        assert!(is_gameplay_colliding_key("no_modifiers e"));

        assert!(!is_gameplay_colliding_key("CTRL+K"));
        assert!(!is_gameplay_colliding_key("CTRL ALT C"));
        assert!(!is_gameplay_colliding_key("F1"));
        assert!(!is_gameplay_colliding_key("VK_NUMPAD1"));
        assert!(!is_gameplay_colliding_key("["));
    }

    #[test]
    fn normalizes_backslash_and_blocks_ini_injection() {
        assert_eq!(normalize_swaplock_key(r"\").unwrap(), "VK_OEM_5");
        assert_eq!(normalize_swaplock_key("ctrl+l").unwrap(), "CTRL+L");
        assert!(normalize_swaplock_key("f1;bad").is_err());
    }

    #[test]
    fn swaplock_wraps_is_idempotent_respects_filter_and_unlocks_losslessly() {
        let temp = TempDir::new().unwrap();
        let mods = temp.path().join("Mods");
        let mod_dir = mods.join("Charlotte").join("CuteCharlotte");
        fs::create_dir_all(&mod_dir).unwrap();
        let ini_path = mod_dir.join("merged.ini");
        let original = concat!(
            "[Constants]\r\n",
            "global persist $hair = 0\r\n",
            "global persist $hat = 0\r\n\r\n",
            "[KeyHair]\r\n",
            "key = e\r\n",
            "type = cycle\r\n",
            "$hair = 0, 1\r\n\r\n",
            "[KeyHat]\r\n",
            "key = F2\r\n",
            "condition = ($hair == 1 || $hair == 2) ; active only on alt hair\r\n",
            "$hat = 0, 1\r\n",
        );
        fs::write(&ini_path, original).unwrap();

        // First apply: gameplay-only locks [KeyHair] (`e`), skips [KeyHat] (`F2`).
        let input_gameplay = SwapLockApplyInput {
            toggle_key: r"\".to_string(),
            filter: SwapLockKeyFilter::GameplayColliding,
            hud_notice: true,
        };
        let (report, _) = apply_swaplock(&mods, None, &input_gameplay, Some("GIMIv8")).unwrap();
        assert_eq!(report.processed_sections, 1);
        assert_eq!(report.skipped_non_colliding_sections, 1);
        assert!(report.helper_written);
        assert!(swaplock_helper_path(&mods).is_file());
        let helper_text = fs::read_to_string(swaplock_helper_path(&mods)).unwrap();
        assert!(helper_text.contains("key = VK_OEM_5"));
        assert!(helper_text.contains("CommandList\\GIMIv8\\PrintText"));

        let after_first = fs::read_to_string(&ini_path).unwrap();
        assert!(after_first.contains(r"condition = $\EMMM\SwapLock\emmm_swaplocked == 0"));
        assert!(!after_first.contains("($hair == 1 || $hair == 2) &&"));

        // Second apply with All locks [KeyHat] too, skipping already-locked [KeyHair] cleanly.
        let input_all = SwapLockApplyInput {
            toggle_key: "F9".to_string(),
            filter: SwapLockKeyFilter::All,
            hud_notice: false,
        };
        let (report2, _) = apply_swaplock(&mods, None, &input_all, None).unwrap();
        assert_eq!(report2.already_locked_sections, 1);
        assert_eq!(report2.processed_sections, 1);
        let after_second = fs::read_to_string(&ini_path).unwrap();
        assert!(after_second.contains(
            r"condition = $\EMMM\SwapLock\emmm_swaplocked == 0 && (($hair == 1 || $hair == 2)) ; active only on alt hair"
        ));

        // Third apply is strict no-op on already-locked sections.
        let (report3, _) = apply_swaplock(&mods, None, &input_all, None).unwrap();
        assert_eq!(report3.processed_sections, 0);
        assert_eq!(report3.already_locked_sections, 2);

        // Unlock cleanly removes injected condition lines and restores wrapped original condition.
        let (unlock_report, _) = unlock_swaplock(&mods, None).unwrap();
        assert_eq!(unlock_report.unlocked_sections, 2);
        assert!(unlock_report.helper_removed);
        assert!(!swaplock_helper_path(&mods).is_file());

        let restored = fs::read_to_string(&ini_path).unwrap();
        assert!(!restored.contains("emmm_swaplocked"));
        assert!(
            restored.contains("condition = ($hair == 1 || $hair == 2) ; active only on alt hair")
        );
    }
}
