//! Safe reversible auto-repair for unbalanced 3DMigoto `if`/`elif`/`else`/`endif` blocks.
//!
//! Uses `;-;` comment prefixes for stray/misordered control-flow directives and appends
//! `endif ; emmm-auto-repair` for unclosed `if` blocks, always saving a one-time
//! `.emmm-backup` copy before atomic write.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::namespace_rename::{ensure_backup_once, validate_relative_ini_path};
use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;
use crate::modules::library::application::ini::encoding::{
    decode_ini_bytes, decode_ini_source, encode_ini_text,
};
use crate::modules::library::application::ini::syntax::{
    extract_section_header, strip_3dmigoto_comment,
};
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;

const REPAIR_COMMENT_PREFIX: &str = ";-;";
const AUTO_ENDIF_LINE: &str = "endif ; emmm-auto-repair";
const MAX_DIFF_LINES: usize = 24;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct IniRepairPreviewDto {
    pub relative_path: String,
    pub fix_count: u32,
    pub sample_diff: Vec<String>,
    pub has_backup: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct IniRepairApplyResultDto {
    pub relative_path: String,
    pub fix_count: u32,
    pub backup_path: String,
}

fn classify_flow_keyword(code_line: &str) -> Option<&'static str> {
    let trimmed = code_line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("else if ") || lower.starts_with("elif ") {
        return Some("elif");
    }
    if lower == "else" {
        return Some("else");
    }
    if lower == "endif" {
        return Some("endif");
    }
    if lower.starts_with("if ") {
        return Some("if");
    }
    None
}

fn flush_unclosed_ifs(
    section_lines: &mut Vec<String>,
    stack_len: usize,
    diffs: &mut Vec<String>,
    fix_count: &mut u32,
) {
    if stack_len == 0 {
        return;
    }
    let insert_at = section_lines
        .iter()
        .rposition(|l| {
            let trimmed = l.trim();
            !trimmed.is_empty() && !trimmed.starts_with(';')
        })
        .map_or(section_lines.len(), |idx| idx + 1);
    for i in 0..stack_len {
        section_lines.insert(insert_at + i, AUTO_ENDIF_LINE.to_string());
        *fix_count += 1;
        if diffs.len() < MAX_DIFF_LINES {
            diffs.push(format!("+ {AUTO_ENDIF_LINE}"));
        }
    }
}

pub(crate) fn repair_flow_control_content(content: &str) -> (String, u32, Vec<String>) {
    let line_ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let had_trailing = content.ends_with('\n');
    let mut output_sections: Vec<String> = Vec::new();
    let mut current_section: Vec<String> = Vec::new();
    let mut condition_stack: Vec<bool> = Vec::new();
    let mut fix_count = 0u32;
    let mut diffs = Vec::new();

    for (idx, raw) in content.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if extract_section_header(line).is_some() {
            flush_unclosed_ifs(
                &mut current_section,
                condition_stack.len(),
                &mut diffs,
                &mut fix_count,
            );
            condition_stack.clear();
            output_sections.append(&mut current_section);
            current_section.push(line.to_string());
            continue;
        }

        let code = strip_3dmigoto_comment(line);
        let Some(keyword) = classify_flow_keyword(code) else {
            current_section.push(line.to_string());
            continue;
        };

        let line_no = idx + 1;
        let comment_out = |orig: &str, diffs: &mut Vec<String>, fixes: &mut u32| -> String {
            let trimmed = orig.trim_start();
            let indent = &orig[..orig.len() - trimmed.len()];
            let patched = format!("{indent}{REPAIR_COMMENT_PREFIX}{trimmed}");
            *fixes += 1;
            if diffs.len() < MAX_DIFF_LINES {
                diffs.push(format!("- L{line_no}: {}", orig.trim()));
                diffs.push(format!("+ L{line_no}: {}", patched.trim()));
            }
            patched
        };

        match keyword {
            "if" => {
                condition_stack.push(false);
                current_section.push(line.to_string());
            }
            "elif" => {
                let invalid = condition_stack.is_empty()
                    || condition_stack.last().is_some_and(|seen_else| *seen_else);
                if invalid {
                    current_section.push(comment_out(line, &mut diffs, &mut fix_count));
                } else {
                    current_section.push(line.to_string());
                }
            }
            "else" => {
                if let Some(seen_else) = condition_stack.last_mut() {
                    if *seen_else {
                        current_section.push(comment_out(line, &mut diffs, &mut fix_count));
                    } else {
                        *seen_else = true;
                        current_section.push(line.to_string());
                    }
                } else {
                    current_section.push(comment_out(line, &mut diffs, &mut fix_count));
                }
            }
            "endif" => {
                if condition_stack.pop().is_none() {
                    current_section.push(comment_out(line, &mut diffs, &mut fix_count));
                } else {
                    current_section.push(line.to_string());
                }
            }
            _ => current_section.push(line.to_string()),
        }
    }

    flush_unclosed_ifs(
        &mut current_section,
        condition_stack.len(),
        &mut diffs,
        &mut fix_count,
    );
    output_sections.append(&mut current_section);

    let mut joined = output_sections.join(line_ending);
    if had_trailing && !joined.ends_with('\n') {
        joined.push_str(line_ending);
    }
    (joined, fix_count, diffs)
}

fn backup_path_for(target: &Path) -> std::path::PathBuf {
    crate::modules::library::application::ini::write::emmm_backup_path_for(target)
}

pub fn preview_safe_ini_repair(
    mods_root: &Path,
    relative_ini_path: &str,
) -> Result<IniRepairPreviewDto, AppError> {
    let target = validate_relative_ini_path(mods_root, relative_ini_path)?;
    if fs::metadata(&target)?.len() > MAX_PARSEABLE_INI_BYTES {
        return Err(AppError::Validation(
            "INI exceeds safe analysis size limit".to_string(),
        ));
    }
    let bytes = fs::read(&target)?;
    let (decoded, _, _) = decode_ini_bytes(&bytes);
    let (_, fix_count, sample_diff) = repair_flow_control_content(&decoded);
    Ok(IniRepairPreviewDto {
        relative_path: relative_ini_path.replace('\\', "/"),
        fix_count,
        sample_diff,
        has_backup: backup_path_for(&target).is_file(),
    })
}

pub fn apply_safe_ini_repair(
    mods_root: &Path,
    relative_ini_path: &str,
) -> Result<IniRepairApplyResultDto, AppError> {
    let target = validate_relative_ini_path(mods_root, relative_ini_path)?;
    if fs::metadata(&target)?.len() > MAX_PARSEABLE_INI_BYTES {
        return Err(AppError::Validation(
            "INI exceeds safe analysis size limit".to_string(),
        ));
    }
    let bytes = fs::read(&target)?;
    let decoded = decode_ini_source(&bytes);
    if !decoded.clean {
        return Err(AppError::Validation(
            "INI could not be decoded cleanly; refusing to overwrite with lossy UTF-8".to_string(),
        ));
    }
    let (repaired, fix_count, _) = repair_flow_control_content(&decoded.text);
    if fix_count == 0 {
        return Err(AppError::Validation(
            "No repairable if/elif/else/endif flow-control errors found".to_string(),
        ));
    }
    let encoded = encode_ini_text(&repaired, decoded.encoding, decoded.had_bom)?;
    let backup = ensure_backup_once(&target)?;
    atomic_write(&target, &encoded)?;
    let canonical_mods = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let backup_rel = backup
        .strip_prefix(&canonical_mods)
        .or_else(|_| backup.strip_prefix(mods_root))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    Ok(IniRepairApplyResultDto {
        relative_path: relative_ini_path.replace('\\', "/"),
        fix_count,
        backup_path: backup_rel,
    })
}

pub fn restore_safe_ini_repair(
    mods_root: &Path,
    relative_ini_path: &str,
) -> Result<String, AppError> {
    let target = validate_relative_ini_path(mods_root, relative_ini_path)?;
    let backup = backup_path_for(&target);
    if !backup.is_file() {
        return Err(AppError::NotFound(format!(
            "No .emmm-backup found for {relative_ini_path}"
        )));
    }
    let original = fs::read(&backup)?;
    atomic_write(&target, &original)?;
    Ok(relative_ini_path.replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn repairs_stray_else_endif_and_unclosed_if_then_restores_backup() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path();
        let mod_dir = mods.join("Broken");
        fs::create_dir_all(&mod_dir).unwrap();
        let original = "[CommandList]\nif $mode == 1\n  $a = 1\nelse\n  $a = 2\nelse\n  $a = 3\nendif\nendif\n\n[Unclosed]\nif $x == 1\n  $b = 1\n\n";
        fs::write(mod_dir.join("broken.ini"), original).unwrap();

        let preview = preview_safe_ini_repair(mods, "Broken/broken.ini").unwrap();
        assert_eq!(preview.fix_count, 3, "{preview:?}");
        assert!(!preview.has_backup);

        let applied = apply_safe_ini_repair(mods, "Broken/broken.ini").unwrap();
        assert_eq!(applied.fix_count, 3);
        let repaired = fs::read_to_string(mod_dir.join("broken.ini")).unwrap();
        assert!(repaired.contains(";-;else"));
        assert!(repaired.contains(";-;endif"));
        assert!(repaired.contains("endif ; emmm-auto-repair"));

        let again = preview_safe_ini_repair(mods, "Broken/broken.ini").unwrap();
        assert_eq!(
            again.fix_count, 0,
            "repaired file should be clean: {again:?}"
        );
        assert!(again.has_backup);

        restore_safe_ini_repair(mods, "Broken/broken.ini").unwrap();
        assert_eq!(
            fs::read_to_string(mod_dir.join("broken.ini")).unwrap(),
            original
        );
    }

    #[test]
    fn leaves_valid_else_if_chains_untouched() {
        let valid =
            "[Test]\nif $a == 0\n  $x = 1\nelse if $a == 1\n  $x = 2\nelse\n  $x = 3\nendif\n";
        let (out, fixes, _) = repair_flow_control_content(valid);
        assert_eq!(fixes, 0);
        assert_eq!(out, valid);
    }

    #[test]
    fn preserves_utf8_bom_when_repairing() {
        let tmp = TempDir::new().unwrap();
        let mods = tmp.path();
        let mod_dir = mods.join("BomMod");
        fs::create_dir_all(&mod_dir).unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"[Test]\nif $a == 1\n  $x = 1\n");
        fs::write(mod_dir.join("bom.ini"), &bytes).unwrap();

        let applied = apply_safe_ini_repair(mods, "BomMod/bom.ini").unwrap();
        assert_eq!(applied.fix_count, 1);
        let written = fs::read(mod_dir.join("bom.ini")).unwrap();
        assert!(written.starts_with(&[0xEF, 0xBB, 0xBF]));
    }

    #[test]
    fn rejects_lossy_utf8_ini_without_overwriting() {
        let tmp = TempDir::new().unwrap();
        let mods = tmp.path();
        let mod_dir = mods.join("LossyMod");
        fs::create_dir_all(&mod_dir).unwrap();
        let raw = b"\xEF\xBB\xBF[Test]\nif $a == 1\n  ; \xFF\xFE\n";
        fs::write(mod_dir.join("lossy.ini"), raw).unwrap();

        let err = apply_safe_ini_repair(mods, "LossyMod/lossy.ini").unwrap_err();
        assert!(err.to_string().contains("lossy"));
        assert_eq!(fs::read(mod_dir.join("lossy.ini")).unwrap(), raw);
    }
}
