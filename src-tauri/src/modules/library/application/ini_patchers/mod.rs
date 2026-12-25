mod global_cn_data;
mod legacy_hash_fixes;

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use self::global_cn_data::{GlobalCnCharacterProfile, GLOBAL_CN_PROFILES};
use self::legacy_hash_fixes::LEGACY_HASH_FIX_PROFILES;
use crate::modules::library::application::ini::document::decode_ini_source;
use crate::modules::library::application::ini::syntax::strip_3dmigoto_comment;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::AppError;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum QuickIniPatchKind {
    GlobalToCn,
    CnToGlobal,
    OutlineThickness,
    Transparency,
    LegacyHashFix,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct QuickPatchFilePreviewDto {
    pub relative_path: String,
    pub replacement_count: u32,
    pub sample_diff: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct QuickPatchPreviewDto {
    pub kind: QuickIniPatchKind,
    pub files: Vec<QuickPatchFilePreviewDto>,
    pub total_replacements: u32,
    pub supported: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct QuickPatchApplyResultDto {
    pub patched_files: Vec<String>,
    pub backup_files: Vec<String>,
}

fn detect_profile(
    content_lower: &str,
    kind: QuickIniPatchKind,
) -> Option<&'static GlobalCnCharacterProfile> {
    GLOBAL_CN_PROFILES.iter().find(|profile| match kind {
        QuickIniPatchKind::GlobalToCn => content_lower.contains(profile.global_draw_vb),
        QuickIniPatchKind::CnToGlobal => content_lower.contains(profile.cn_draw_vb),
        QuickIniPatchKind::OutlineThickness
        | QuickIniPatchKind::Transparency
        | QuickIniPatchKind::LegacyHashFix => false,
    })
}

fn validate_outline_value(
    kind: QuickIniPatchKind,
    outline_value: Option<&str>,
) -> Result<Option<String>, AppError> {
    match kind {
        QuickIniPatchKind::OutlineThickness => {
            let trimmed = outline_value
                .map(str::trim)
                .filter(|v| {
                    !v.is_empty()
                        && v.parse::<f32>()
                            .is_ok_and(|n| n.is_finite() && (0.0..=10.0).contains(&n))
                })
                .ok_or_else(|| {
                    AppError::Validation(
                        "Outline thickness must be a finite number between 0.0 and 10.0"
                            .to_string(),
                    )
                })?;
            Ok(Some(trimmed.to_string()))
        }
        QuickIniPatchKind::Transparency => {
            let trimmed = outline_value
                .map(str::trim)
                .filter(|v| {
                    !v.is_empty()
                        && v.parse::<f32>()
                            .is_ok_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
                })
                .ok_or_else(|| {
                    AppError::Validation(
                        "Transparency value must be a finite number between 0.0 and 1.0"
                            .to_string(),
                    )
                })?;
            Ok(Some(trimmed.to_string()))
        }
        QuickIniPatchKind::GlobalToCn
        | QuickIniPatchKind::CnToGlobal
        | QuickIniPatchKind::LegacyHashFix => Ok(None),
    }
}

fn replace_rhs_value(line: &str, new_val: &str) -> Option<String> {
    let eq_pos = line.find('=')?;
    let after_eq = &line[eq_pos + 1..];
    let code_end = after_eq.find(';').unwrap_or(after_eq.len());
    let code_slice = &after_eq[..code_end];
    let val_trim = code_slice.trim();
    if val_trim.is_empty() {
        return None;
    }
    let leading_ws_len = code_slice.len() - code_slice.trim_start().len();
    let val_start = eq_pos + 1 + leading_ws_len;
    let val_end = val_start + val_trim.len();
    let mut out = String::with_capacity(line.len() + new_val.len());
    out.push_str(&line[..val_start]);
    out.push_str(new_val);
    out.push_str(&line[val_end..]);
    Some(out)
}

fn transform_ini_content(
    content: &str,
    kind: QuickIniPatchKind,
    outline_value: Option<&str>,
) -> Result<(String, u32, Vec<String>), AppError> {
    let validated_val = validate_outline_value(kind, outline_value)?;
    let line_ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let had_trailing = content.ends_with('\n');
    let mut out_lines = Vec::new();
    let mut count = 0u32;
    let mut diffs = Vec::new();
    let mut in_jiggleforge_block = false;

    for raw in content.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed = line.trim();
        let trimmed_lower = trimmed.to_ascii_lowercase();
        if trimmed.starts_with('[') {
            in_jiggleforge_block = false;
        } else if trimmed_lower.starts_with("; jiggleforge") {
            let tokens: Vec<&str> = trimmed_lower.split_whitespace().collect();
            if tokens.contains(&"begin") {
                in_jiggleforge_block = true;
            } else if tokens.contains(&"end") {
                in_jiggleforge_block = false;
            }
            out_lines.push(line.to_string());
            continue;
        }
        if in_jiggleforge_block {
            out_lines.push(line.to_string());
            continue;
        }

        let code = strip_3dmigoto_comment(line);
        if let Some((lhs, _)) = code.split_once('=') {
            let lhs_lower = lhs.trim().to_ascii_lowercase();
            let target_key = lhs_lower
                .strip_prefix("pre ")
                .or_else(|| lhs_lower.strip_prefix("post "))
                .map(str::trim)
                .unwrap_or(&lhs_lower);
            if target_key == "x112" || target_key == "z112" {
                out_lines.push(line.to_string());
                continue;
            }
        }
        let mut replaced = None;

        match kind {
            QuickIniPatchKind::GlobalToCn | QuickIniPatchKind::CnToGlobal => {
                if let Some((k, v)) = code.split_once('=') {
                    let key_lower = k.trim().to_ascii_lowercase();
                    let val_trim = v.trim();
                    if key_lower == "hash" {
                        let hash = val_trim
                            .trim_start_matches("0x")
                            .trim_start_matches("0X")
                            .to_ascii_lowercase();
                        'outer: for profile in GLOBAL_CN_PROFILES {
                            for (global, cn) in profile.hash_pairs {
                                let (src, dst) = if kind == QuickIniPatchKind::GlobalToCn {
                                    (*global, *cn)
                                } else {
                                    (*cn, *global)
                                };
                                if hash == src {
                                    replaced = replace_rhs_value(line, dst);
                                    break 'outer;
                                }
                            }
                        }
                    } else if key_lower == "match_first_index" {
                        'idx_outer: for profile in GLOBAL_CN_PROFILES {
                            for (global, cn) in profile.index_pairs {
                                let (src, dst) = if kind == QuickIniPatchKind::GlobalToCn {
                                    (*global, *cn)
                                } else {
                                    (*cn, *global)
                                };
                                if val_trim == src {
                                    replaced = replace_rhs_value(line, dst);
                                    break 'idx_outer;
                                }
                            }
                        }
                    }
                }
            }
            QuickIniPatchKind::OutlineThickness => {
                let target_val = validated_val.as_deref().unwrap_or_default();
                if let Some((k, _)) = code.split_once('=') {
                    let key_lower = k.trim().to_ascii_lowercase();
                    if (key_lower.contains("outline") && key_lower.starts_with('$'))
                        || key_lower.contains("outline_thickness")
                    {
                        replaced = replace_rhs_value(line, target_val);
                    }
                }
            }
            QuickIniPatchKind::Transparency => {
                let target_val = validated_val.as_deref().unwrap_or_default();
                if let Some((k, _)) = code.split_once('=') {
                    let key_lower = k.trim().to_ascii_lowercase();
                    let var_token = key_lower.split_whitespace().last().unwrap_or("");
                    if matches!(
                        key_lower.as_str(),
                        "blend_factor[0]" | "blend_factor[1]" | "blend_factor[2]"
                    ) || (var_token.starts_with('$')
                        && (var_token.contains("transparency") || var_token.contains("opacity")))
                    {
                        replaced = replace_rhs_value(line, target_val);
                    }
                }
            }
            QuickIniPatchKind::LegacyHashFix => {
                if !code.is_empty() {
                    let mut updated = line.to_string();
                    let code_len = line.find(';').unwrap_or(line.len());
                    let lower_code = updated[..code_len].to_ascii_lowercase();
                    let mut changed_line = false;
                    for profile in LEGACY_HASH_FIX_PROFILES {
                        for (old_hash, new_hash) in profile.pairs {
                            if let Some(pos) = lower_code.find(old_hash) {
                                let end = pos + old_hash.len();
                                let left_ok = pos == 0
                                    || !updated.as_bytes()[pos - 1].is_ascii_alphanumeric();
                                let right_ok = end >= updated.len()
                                    || !updated.as_bytes()[end].is_ascii_alphanumeric();
                                if left_ok && right_ok {
                                    updated.replace_range(pos..end, new_hash);
                                    changed_line = true;
                                    break;
                                }
                            }
                        }
                        if changed_line {
                            break;
                        }
                    }
                    if changed_line {
                        replaced = Some(updated);
                    }
                }
            }
        }

        if let Some(new_line) = replaced {
            count += 1;
            if diffs.len() < 8 {
                diffs.push(format!("- {line}\n+ {new_line}"));
            }
            out_lines.push(new_line);
        } else {
            out_lines.push(line.to_string());
        }
    }

    let mut joined = out_lines.join(line_ending);
    if had_trailing && !joined.ends_with('\n') {
        joined.push_str(line_ending);
    }
    Ok((joined, count, diffs))
}

fn remap_blend_buffer(bytes: &[u8], vg_remap: &[u8]) -> Result<Vec<u8>, AppError> {
    if !bytes.len().is_multiple_of(32) {
        return Err(AppError::Validation(format!(
            "Unsupported Blend.buf stride (size {} is not a multiple of 32 bytes)",
            bytes.len()
        )));
    }
    let mut out = bytes.to_vec();
    for chunk in out.as_chunks_mut::<32>().0 {
        for j in 0..4 {
            let w_off = j * 4;
            let i_off = 16 + j * 4;
            let weight = f32::from_le_bytes(chunk[w_off..w_off + 4].try_into().unwrap());
            if weight != 0.0 {
                let idx = u32::from_le_bytes(chunk[i_off..i_off + 4].try_into().unwrap()) as usize;
                let mapped = *vg_remap.get(idx).ok_or_else(|| {
                    AppError::Validation(format!(
                        "Blend.buf vertex group index {idx} exceeds remap table ({})",
                        vg_remap.len()
                    ))
                })? as u32;
                chunk[i_off..i_off + 4].copy_from_slice(&mapped.to_le_bytes());
            }
        }
    }
    Ok(out)
}

fn find_blend_buffers(mod_root: &Path) -> Vec<PathBuf> {
    WalkDir::new(mod_root)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|entry| {
            entry.file_type().is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with("blend.buf")
        })
        .map(|entry| entry.path().to_path_buf())
        .collect()
}

fn backup_path_for(path: &Path) -> PathBuf {
    crate::modules::library::application::ini::write::emmm_backup_path_for(path)
}

pub fn preview_quick_ini_patch(
    mod_root: &Path,
    kind: QuickIniPatchKind,
    outline_value: Option<&str>,
) -> Result<QuickPatchPreviewDto, AppError> {
    validate_outline_value(kind, outline_value)?;
    if !mod_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mod folder not found: {}",
            mod_root.display()
        )));
    }
    let canonical_root = mod_root
        .canonicalize()
        .unwrap_or_else(|_| mod_root.to_path_buf());
    let mut files = Vec::new();
    let mut total_replacements = 0u32;
    let mut matched_profile: Option<&'static GlobalCnCharacterProfile> = None;

    for entry in WalkDir::new(&canonical_root)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        if !entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        let content = match fs::read(entry.path()) {
            Ok(bytes) => decode_ini_source(&bytes).text,
            Err(_) => continue,
        };
        if matched_profile.is_none()
            && matches!(
                kind,
                QuickIniPatchKind::GlobalToCn | QuickIniPatchKind::CnToGlobal
            )
        {
            matched_profile = detect_profile(&content.to_ascii_lowercase(), kind);
        }
        let (_, count, sample_diff) = transform_ini_content(&content, kind, outline_value)?;
        if count > 0 {
            total_replacements += count;
            let rel = entry
                .path()
                .strip_prefix(&canonical_root)
                .unwrap_or(entry.path())
                .to_string_lossy()
                .replace('\\', "/");
            files.push(QuickPatchFilePreviewDto {
                relative_path: rel,
                replacement_count: count,
                sample_diff,
            });
        }
    }

    let needs_blend = matched_profile.is_some_and(|p| match kind {
        QuickIniPatchKind::GlobalToCn => p.global_to_cn_vg.is_some(),
        QuickIniPatchKind::CnToGlobal => p.cn_to_global_vg.is_some(),
        QuickIniPatchKind::OutlineThickness
        | QuickIniPatchKind::Transparency
        | QuickIniPatchKind::LegacyHashFix => false,
    });
    let blend_buffers = if needs_blend {
        find_blend_buffers(&canonical_root)
    } else {
        Vec::new()
    };

    if needs_blend && blend_buffers.is_empty() {
        let profile = matched_profile.unwrap();
        let label = if kind == QuickIniPatchKind::GlobalToCn {
            profile.global_name
        } else {
            profile.cn_name
        };
        return Ok(QuickPatchPreviewDto {
            kind,
            files,
            total_replacements,
            supported: false,
            message: format!(
                "{label} swap requires a *Blend.buf file for 32-byte vertex-group remapping, but none was found."
            ),
        });
    }

    for blend in &blend_buffers {
        let rel = blend
            .strip_prefix(&canonical_root)
            .unwrap_or(blend)
            .to_string_lossy()
            .replace('\\', "/");
        files.push(QuickPatchFilePreviewDto {
            relative_path: rel,
            replacement_count: 1,
            sample_diff: vec!["Binary Blend.buf vertex-group remap (32-byte stride)".to_string()],
        });
    }

    let (supported, message) = if total_replacements == 0 && blend_buffers.is_empty() {
        match kind {
            QuickIniPatchKind::OutlineThickness => (
                false,
                "No INI-exposed outline thickness parameter ($*outline* or outline_thickness) was found; binary .buf patching is skipped for safety."
                    .to_string(),
            ),
            QuickIniPatchKind::Transparency => (
                false,
                "No INI-exposed transparency parameter (blend_factor[0..2], $*transparency*, or $*opacity*) was found."
                    .to_string(),
            ),
            QuickIniPatchKind::LegacyHashFix => (
                false,
                "No legacy Kafka 1.5 or Lisa 3.6/3.7 hashes matched in this mod.".to_string(),
            ),
            QuickIniPatchKind::GlobalToCn | QuickIniPatchKind::CnToGlobal => (
                false,
                "No supported Rosaria/Amber/Jean/Mona Global<->CN hashes matched in this mod."
                    .to_string(),
            ),
        }
    } else {
        (
            true,
            format!(
                "Ready to patch {total_replacements} INI line(s){} across {} file(s).",
                if blend_buffers.is_empty() {
                    ""
                } else {
                    " + Blend.buf VG remap"
                },
                files.len()
            ),
        )
    };

    Ok(QuickPatchPreviewDto {
        kind,
        files,
        total_replacements,
        supported,
        message,
    })
}

pub fn apply_quick_ini_patch(
    mod_root: &Path,
    kind: QuickIniPatchKind,
    outline_value: Option<&str>,
) -> Result<QuickPatchApplyResultDto, AppError> {
    validate_outline_value(kind, outline_value)?;
    let preview = preview_quick_ini_patch(mod_root, kind, outline_value)?;
    if !preview.supported {
        return Err(AppError::Validation(preview.message));
    }
    let canonical_root = mod_root.canonicalize()?;
    let mut staged_writes: Vec<(PathBuf, PathBuf, String, Vec<u8>)> = Vec::new();
    let mut detected_vg: Option<&'static [u8]> = None;

    for file_preview in &preview.files {
        if !file_preview
            .relative_path
            .to_ascii_lowercase()
            .ends_with(".ini")
        {
            continue;
        }
        let abs = ensure_non_symlink_within(
            &canonical_root,
            &canonical_root.join(&file_preview.relative_path),
        )?;
        let content = decode_ini_source(&fs::read(&abs)?).text;
        if detected_vg.is_none() {
            if let Some(profile) = detect_profile(&content.to_ascii_lowercase(), kind) {
                detected_vg = match kind {
                    QuickIniPatchKind::GlobalToCn => profile.global_to_cn_vg,
                    QuickIniPatchKind::CnToGlobal => profile.cn_to_global_vg,
                    QuickIniPatchKind::OutlineThickness
                    | QuickIniPatchKind::Transparency
                    | QuickIniPatchKind::LegacyHashFix => None,
                };
            }
        }
        let (updated, count, _) = transform_ini_content(&content, kind, outline_value)?;
        if count == 0 {
            continue;
        }
        let backup = backup_path_for(&abs);
        if fs::symlink_metadata(&backup).is_ok() {
            ensure_non_symlink_within(&canonical_root, &backup)?;
        }
        staged_writes.push((
            abs,
            backup,
            file_preview.relative_path.clone(),
            updated.into_bytes(),
        ));
    }

    if let Some(vg_remap) = detected_vg {
        for file_preview in &preview.files {
            if !file_preview
                .relative_path
                .to_ascii_lowercase()
                .ends_with("blend.buf")
            {
                continue;
            }
            let abs = ensure_non_symlink_within(
                &canonical_root,
                &canonical_root.join(&file_preview.relative_path),
            )?;
            let bytes = fs::read(&abs)?;
            let remapped = remap_blend_buffer(&bytes, vg_remap)?;
            let backup = backup_path_for(&abs);
            if fs::symlink_metadata(&backup).is_ok() {
                ensure_non_symlink_within(&canonical_root, &backup)?;
            }
            staged_writes.push((abs, backup, file_preview.relative_path.clone(), remapped));
        }
    }

    let mut patched_files = Vec::with_capacity(staged_writes.len());
    let mut backup_files = Vec::with_capacity(staged_writes.len());
    let mut written: Vec<(PathBuf, PathBuf, bool)> = Vec::with_capacity(staged_writes.len());

    let rel_refs: Vec<&str> = staged_writes
        .iter()
        .map(|(_, _, rel, _)| rel.as_str())
        .collect();
    if !rel_refs.is_empty() {
        let _ = crate::shared::patch_backup::ensure_patch_backup(
            &canonical_root,
            crate::shared::patch_backup::DEFAULT_BACKUP_ARCHIVE_NAME,
            &rel_refs,
        )?;
    }

    let rollback_written = |written: Vec<(PathBuf, PathBuf, bool)>| {
        for (w_abs, w_bak, w_existed) in written.into_iter().rev() {
            if let Ok(orig) = fs::read(&w_bak) {
                let _ = atomic_write(&w_abs, &orig);
            }
            if !w_existed {
                let _ = fs::remove_file(&w_bak);
            }
        }
    };

    for (abs, backup, rel_path, new_bytes) in staged_writes {
        let backup_existed = fs::symlink_metadata(&backup).is_ok();
        if !backup_existed {
            if let Err(err) = fs::copy(&abs, &backup) {
                rollback_written(written);
                return Err(err.into());
            }
        }
        if let Err(err) = atomic_write(&abs, &new_bytes) {
            rollback_written(written);
            if !backup_existed {
                let _ = fs::remove_file(&backup);
            }
            return Err(err);
        }
        written.push((abs, backup, backup_existed));
        patched_files.push(rel_path.clone());
        backup_files.push(format!("{rel_path}.emmm-backup"));
    }

    Ok(QuickPatchApplyResultDto {
        patched_files,
        backup_files,
    })
}

pub fn restore_quick_ini_patch(mod_root: &Path) -> Result<Vec<String>, AppError> {
    if !mod_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mod folder not found: {}",
            mod_root.display()
        )));
    }
    let canonical_root = mod_root.canonicalize()?;
    let mut restored = Vec::new();
    for entry in WalkDir::new(&canonical_root)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if !name.ends_with(".ini.emmm-backup") && !name.ends_with(".buf.emmm-backup") {
            continue;
        }
        let backup = ensure_non_symlink_within(&canonical_root, entry.path())?;
        let target = backup.with_file_name(name.trim_end_matches(".emmm-backup"));
        if fs::symlink_metadata(&target).is_ok() {
            ensure_non_symlink_within(&canonical_root, &target)?;
        }
        let bytes = fs::read(&backup)?;
        atomic_write(&target, &bytes)?;
        fs::remove_file(&backup)?;
        let rel = target
            .strip_prefix(&canonical_root)
            .unwrap_or(&target)
            .to_string_lossy()
            .replace('\\', "/");
        restored.push(rel);
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn patches_and_restores_outline_ini_param_and_rejects_unsupported_mod() {
        let dir = TempDir::new().unwrap();
        let ini = dir.path().join("mod.ini");
        fs::write(&ini, "[Constants]\n$outline_scale = 1.0\n").unwrap();

        let preview =
            preview_quick_ini_patch(dir.path(), QuickIniPatchKind::OutlineThickness, Some("0.5"))
                .unwrap();
        assert!(preview.supported);
        assert_eq!(preview.total_replacements, 1);

        apply_quick_ini_patch(dir.path(), QuickIniPatchKind::OutlineThickness, Some("0.5"))
            .unwrap();
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("$outline_scale = 0.5"));

        let restored = restore_quick_ini_patch(dir.path()).unwrap();
        assert_eq!(restored, vec!["mod.ini".to_string()]);
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("$outline_scale = 1.0"));

        fs::write(&ini, "[TextureOverrideBody]\nhash = deadbeef\n").unwrap();
        let unsupported =
            preview_quick_ini_patch(dir.path(), QuickIniPatchKind::OutlineThickness, Some("0.5"))
                .unwrap();
        assert!(!unsupported.supported);
        assert!(apply_quick_ini_patch(
            dir.path(),
            QuickIniPatchKind::OutlineThickness,
            Some("0.5")
        )
        .is_err());
    }

    #[test]
    fn swaps_rosaria_and_amber_with_blend_buf_roundtrip() {
        let dir = TempDir::new().unwrap();
        let ini = dir.path().join("mod.ini");
        fs::write(
            &ini,
            "[TextureOverrideRosariaBody]\nhash = 9e1868d9\nmatch_first_index = 11139\n",
        )
        .unwrap();

        let to_cn = apply_quick_ini_patch(dir.path(), QuickIniPatchKind::GlobalToCn, None).unwrap();
        assert_eq!(to_cn.patched_files, vec!["mod.ini".to_string()]);
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("hash = f3d4a01a"));
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("match_first_index = 11025"));
        restore_quick_ini_patch(dir.path()).unwrap();

        // Amber requires 32-byte Blend.buf VG remapping.
        fs::write(&ini, "[TextureOverrideAmberBody]\nhash = 870a7499\n").unwrap();
        let missing =
            preview_quick_ini_patch(dir.path(), QuickIniPatchKind::GlobalToCn, None).unwrap();
        assert!(!missing.supported);

        let mut vertex = [0u8; 32];
        vertex[0..4].copy_from_slice(&1.0f32.to_le_bytes()); // weight 1.0 at slot 0
        vertex[16..20].copy_from_slice(&0u32.to_le_bytes()); // VG index 0 -> AmberCN index 7
        let blend = dir.path().join("AmberBlend.buf");
        fs::write(&blend, vertex).unwrap();

        apply_quick_ini_patch(dir.path(), QuickIniPatchKind::GlobalToCn, None).unwrap();
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("hash = da0adf2f"));
        let remapped = fs::read(&blend).unwrap();
        assert_eq!(u32::from_le_bytes(remapped[16..20].try_into().unwrap()), 7);

        let restored = restore_quick_ini_patch(dir.path()).unwrap();
        assert_eq!(restored.len(), 2);
        let orig = fs::read(&blend).unwrap();
        assert_eq!(u32::from_le_bytes(orig[16..20].try_into().unwrap()), 0);
    }

    #[test]
    fn previews_applies_and_restores_transparency_patch() {
        let dir = TempDir::new().unwrap();
        let ini = dir.path().join("mod.ini");
        fs::write(
            &ini,
            "[CustomShaderTransparency]\nblend_factor[0] = 0.5\nblend_factor[1] = 0.5\nblend_factor[2] = 0.5\n[Constants]\nglobal $body_opacity = 0.8\n",
        )
        .unwrap();

        let preview =
            preview_quick_ini_patch(dir.path(), QuickIniPatchKind::Transparency, Some("0.35"))
                .unwrap();
        assert!(preview.supported);
        assert_eq!(preview.total_replacements, 4);

        apply_quick_ini_patch(dir.path(), QuickIniPatchKind::Transparency, Some("0.35")).unwrap();
        let updated = fs::read_to_string(&ini).unwrap();
        assert!(updated.contains("blend_factor[0] = 0.35"));
        assert!(updated.contains("$body_opacity = 0.35"));

        assert!(
            apply_quick_ini_patch(dir.path(), QuickIniPatchKind::Transparency, Some("1.5"))
                .is_err()
        );

        let restored = restore_quick_ini_patch(dir.path()).unwrap();
        assert_eq!(restored, vec!["mod.ini".to_string()]);
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("blend_factor[0] = 0.5"));
    }

    #[test]
    fn previews_applies_and_restores_legacy_hash_fix() {
        let dir = TempDir::new().unwrap();
        let ini = dir.path().join("kafka.ini");
        fs::write(
            &ini,
            "[TextureOverrideKafkaBody]\nhash = deb266a8 ; old Kafka hash\n",
        )
        .unwrap();

        let preview =
            preview_quick_ini_patch(dir.path(), QuickIniPatchKind::LegacyHashFix, None).unwrap();
        assert!(preview.supported);
        assert_eq!(preview.total_replacements, 1);

        apply_quick_ini_patch(dir.path(), QuickIniPatchKind::LegacyHashFix, None).unwrap();
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("hash = 51abd7c9"));

        let restored = restore_quick_ini_patch(dir.path()).unwrap();
        assert_eq!(restored, vec!["kafka.ini".to_string()]);
        assert!(fs::read_to_string(&ini)
            .unwrap()
            .contains("hash = deb266a8"));
    }

    #[test]
    fn rhs_only_replacement_preserves_lhs_key_names_indentation_and_comments() {
        let (transparency_out, t_count, _) = transform_ini_content(
            "  blend_factor[0] = 0 ; keep comment\n",
            QuickIniPatchKind::Transparency,
            Some("0.35"),
        )
        .unwrap();
        assert_eq!(t_count, 1);
        assert_eq!(
            transparency_out,
            "  blend_factor[0] = 0.35 ; keep comment\n"
        );

        let (outline_out, o_count, _) = transform_ini_content(
            "\toutline_thickness_1 = 1 ; keep\n",
            QuickIniPatchKind::OutlineThickness,
            Some("0.5"),
        )
        .unwrap();
        assert_eq!(o_count, 1);
        assert_eq!(outline_out, "\toutline_thickness_1 = 0.5 ; keep\n");
    }

    #[test]
    fn preserves_jiggleforge_marker_blocks_and_reserved_params() {
        let input = "\
[TextureOverrideKafkaBody]\r\n\
hash = deb266a8\r\n\
; JiggleForge BEGIN draw_0001\r\n\
z112 = 1\r\n\
run = CommandList\\jf_proj\\BeginDraw0001\r\n\
drawindexed = 1234, 0, 0 ; hash deb266a8 must stay untouched inside block\r\n\
run = CommandList\\jiggle_forge\\EndAdaptedDraw\r\n\
z112 = 0\r\n\
; JiggleForge END\r\n\
x112 = 0\r\n\
outline_thickness = 1.0\r\n";

        let (patched_hash, hash_count, _) =
            transform_ini_content(input, QuickIniPatchKind::LegacyHashFix, None).unwrap();
        assert_eq!(hash_count, 1);
        assert!(patched_hash.contains("hash = 51abd7c9\r\n"));
        assert!(patched_hash.contains(
            "drawindexed = 1234, 0, 0 ; hash deb266a8 must stay untouched inside block\r\n"
        ));
        assert!(patched_hash.contains("z112 = 1\r\n"));
        assert!(patched_hash.contains("x112 = 0\r\n"));

        let (patched_outline, outline_count, _) = transform_ini_content(
            &patched_hash,
            QuickIniPatchKind::OutlineThickness,
            Some("0.25"),
        )
        .unwrap();
        assert_eq!(outline_count, 1);
        assert!(patched_outline.contains("outline_thickness = 0.25\r\n"));
        assert!(patched_outline.contains("z112 = 1\r\n"));
        assert!(patched_outline.contains("z112 = 0\r\n"));
        assert!(patched_outline.contains("x112 = 0\r\n"));
    }
}
