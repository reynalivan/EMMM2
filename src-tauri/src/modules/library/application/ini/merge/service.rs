//! Service layer for previewing and atomically applying Multi-INI merges.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

use super::apply::apply_merge_plan;
use super::model::MergeFileInput;
use super::plan::build_merge_plan;
use super::verify::{verify_merge_plan, MergeInvariantResult};
use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;
use crate::modules::library::application::ini::encoding::decode_ini_source;
use crate::modules::library::application::mod_health::namespace_rename::ensure_backup_once;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::AppError;

const MAX_DIFF_PREVIEW_LINES: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct MergeInvariantDto {
    pub code: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct MergeStatsDto {
    pub file_count: u32,
    pub line_count: u32,
    pub section_collisions: u32,
    pub variable_collisions: u32,
    pub rewritten_paths: u32,
    pub rewritten_refs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct MultiIniMergePreviewDto {
    pub output_name: String,
    pub source_files: Vec<String>,
    pub can_apply: bool,
    pub invariants: Vec<MergeInvariantDto>,
    pub stats: MergeStatsDto,
    pub sample_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct MultiIniMergeApplyResultDto {
    pub output_path: String,
    pub backup_files: Vec<String>,
    pub disabled_source_files: Vec<String>,
    pub stats: MergeStatsDto,
}

fn validate_mod_folder(mods_root: &Path, relative_mod_folder: &str) -> Result<PathBuf, AppError> {
    let rel = Path::new(relative_mod_folder);
    if relative_mod_folder.trim().is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::Security(format!(
            "Invalid relative mod folder: {relative_mod_folder}"
        )));
    }
    let full = ensure_non_symlink_within(mods_root, &mods_root.join(rel))?;
    if !full.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mod folder not found: {relative_mod_folder}"
        )));
    }
    Ok(full)
}

fn sanitize_output_name(raw: Option<&str>) -> Result<String, AppError> {
    let candidate = raw.unwrap_or("merged.ini").trim();
    if candidate.is_empty()
        || candidate.starts_with('.')
        || candidate.contains('/')
        || candidate.contains('\\')
        || candidate.contains("..")
        || candidate.contains(':')
        || is_disabled_folder(candidate)
    {
        return Err(AppError::Validation(format!(
            "Invalid output INI filename: '{candidate}'"
        )));
    }
    let name = if candidate.to_ascii_lowercase().ends_with(".ini") {
        candidate.to_string()
    } else {
        format!("{candidate}.ini")
    };
    let stem = name[..name.len() - 4].to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err(AppError::Validation(format!(
            "Reserved Windows filename is not allowed: '{name}'"
        )));
    }
    Ok(name)
}

fn collect_active_ini_inputs(mod_root: &Path) -> Result<Vec<(PathBuf, MergeFileInput)>, AppError> {
    let mut out = Vec::new();
    for entry in WalkDir::new(mod_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            !is_disabled_folder(&name) && !name.starts_with('.')
        })
    {
        let entry = entry.map_err(|e| AppError::Io(e.to_string()))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let is_ini = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"));
        if !is_ini {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy();
        if is_disabled_folder(&file_name) {
            continue;
        }
        let meta = fs::metadata(path)?;
        if meta.len() > MAX_PARSEABLE_INI_BYTES {
            return Err(AppError::Validation(format!(
                "INI file exceeds max parseable size: {}",
                path.display()
            )));
        }
        let bytes = fs::read(path)?;
        let decoded = decode_ini_source(&bytes);
        if !decoded.clean {
            return Err(AppError::Validation(format!(
                "INI could not be decoded cleanly; refusing to merge with lossy UTF-8: {}",
                path.display()
            )));
        }
        let text = decoded.text;
        let rel = path
            .strip_prefix(mod_root)
            .map_err(|e| AppError::Io(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        out.push((
            path.to_path_buf(),
            MergeFileInput {
                rel_path: rel,
                text,
            },
        ));
    }
    Ok(out)
}

fn to_invariant_dto(r: &MergeInvariantResult) -> MergeInvariantDto {
    MergeInvariantDto {
        code: r.code.to_string(),
        label: r.label.to_string(),
        ok: r.ok,
        detail: r.detail.clone(),
    }
}

pub fn preview_multi_ini_merge(
    mods_root: &Path,
    relative_mod_folder: &str,
    output_ini_name: Option<&str>,
) -> Result<MultiIniMergePreviewDto, AppError> {
    let mod_root = validate_mod_folder(mods_root, relative_mod_folder)?;
    let output_name = sanitize_output_name(output_ini_name)?;
    let collected = collect_active_ini_inputs(&mod_root)?;
    let inputs: Vec<MergeFileInput> = collected.iter().map(|(_, i)| i.clone()).collect();
    let plan = build_merge_plan(&inputs, &output_name).map_err(AppError::Validation)?;
    let applied = apply_merge_plan(&plan);

    let invariants = verify_merge_plan(&plan, &applied, |rel_bs| {
        let candidate = mod_root.join(rel_bs.replace('\\', std::path::MAIN_SEPARATOR_STR));
        candidate.exists()
    });
    let can_apply = invariants.iter().all(|i| i.ok);

    let source_files = plan.entries.iter().map(|e| e.rel_path.clone()).collect();
    let sample_notes = applied
        .notes
        .iter()
        .take(MAX_DIFF_PREVIEW_LINES)
        .map(|n| {
            format!(
                "[{}] {}:{} {} -> {}",
                n.kind, n.file, n.line_no, n.old_value, n.new_value
            )
        })
        .collect();

    Ok(MultiIniMergePreviewDto {
        output_name,
        source_files,
        can_apply,
        invariants: invariants.iter().map(to_invariant_dto).collect(),
        stats: MergeStatsDto {
            file_count: plan.entries.len() as u32,
            line_count: applied.text.lines().count() as u32,
            section_collisions: plan.section_collisions,
            variable_collisions: plan.variable_collisions,
            rewritten_paths: applied.rewritten_paths,
            rewritten_refs: applied.rewritten_refs,
        },
        sample_notes,
    })
}

pub fn apply_multi_ini_merge(
    mods_root: &Path,
    relative_mod_folder: &str,
    output_ini_name: Option<&str>,
    disable_sources: bool,
) -> Result<MultiIniMergeApplyResultDto, AppError> {
    let mod_root = validate_mod_folder(mods_root, relative_mod_folder)?;
    let output_name = sanitize_output_name(output_ini_name)?;
    let collected = collect_active_ini_inputs(&mod_root)?;
    let inputs: Vec<MergeFileInput> = collected.iter().map(|(_, i)| i.clone()).collect();
    let plan = build_merge_plan(&inputs, &output_name).map_err(AppError::Validation)?;
    let applied = apply_merge_plan(&plan);

    let invariants = verify_merge_plan(&plan, &applied, |rel_bs| {
        let candidate = mod_root.join(rel_bs.replace('\\', std::path::MAIN_SEPARATOR_STR));
        candidate.exists()
    });
    if let Some(failed) = invariants.iter().find(|i| !i.ok) {
        return Err(AppError::Validation(format!(
            "Merge aborted by invariant {} ({}): {}",
            failed.code, failed.label, failed.detail
        )));
    }

    let output_path = ensure_non_symlink_within(&mod_root, &mod_root.join(&output_name))?;
    let mut backup_files = Vec::new();
    let mut disabled_source_files = Vec::new();
    let mut rename_plan: Vec<(PathBuf, PathBuf, String)> = Vec::new();

    if disable_sources {
        for (src_path, input) in &collected {
            if src_path == &output_path {
                continue;
            }
            let parent = src_path.parent().unwrap_or(&mod_root);
            let file_name = src_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("source.ini");
            let disabled_target = parent.join(format!("{file_name}.txt"));
            if disabled_target.exists() {
                return Err(AppError::Validation(format!(
                    "Cannot disable source '{}': '{}' already exists",
                    input.rel_path,
                    disabled_target.display()
                )));
            }
            rename_plan.push((src_path.clone(), disabled_target, input.rel_path.clone()));
        }
    }

    let original_output_bytes = if output_path.exists() {
        let bkp = ensure_backup_once(&output_path)?;
        backup_files.push(bkp.to_string_lossy().into_owned());
        Some(fs::read(&output_path)?)
    } else {
        None
    };

    for (src_path, _) in &collected {
        if src_path == &output_path {
            continue;
        }
        let bkp = ensure_backup_once(src_path)?;
        backup_files.push(bkp.to_string_lossy().into_owned());
    }

    // Write merged output atomically BEFORE disabling source INIs so failures never strand a mod.
    atomic_write(&output_path, applied.text.as_bytes())?;

    let mut renamed: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (src_path, disabled_target, rel_path) in rename_plan {
        if let Err(err) = fs::rename(&src_path, &disabled_target) {
            for (prev_src, prev_dst) in renamed.into_iter().rev() {
                let _ = fs::rename(&prev_dst, &prev_src);
            }
            match original_output_bytes.as_deref() {
                Some(bytes) => {
                    let _ = atomic_write(&output_path, bytes);
                }
                None => {
                    let _ = fs::remove_file(&output_path);
                }
            }
            return Err(AppError::Io(format!(
                "Failed to disable merged source '{rel_path}': {err}"
            )));
        }
        renamed.push((src_path, disabled_target));
        disabled_source_files.push(rel_path);
    }

    Ok(MultiIniMergeApplyResultDto {
        output_path: output_path.to_string_lossy().into_owned(),
        backup_files,
        disabled_source_files,
        stats: MergeStatsDto {
            file_count: plan.entries.len() as u32,
            line_count: applied.text.lines().count() as u32,
            section_collisions: plan.section_collisions,
            variable_collisions: plan.variable_collisions,
            rewritten_paths: applied.rewritten_paths,
            rewritten_refs: applied.rewritten_refs,
        },
    })
}
