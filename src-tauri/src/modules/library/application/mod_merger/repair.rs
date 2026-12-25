//! Repair helper for external `merged.ini` mods whose `[Resource*.<idx>]`
//! `filename =` entries reference assets located in sibling source folders.
//! Modeled on `copy_assets_from_merged_ini` from `Satan-23333/3dmigoto-merger`
//! (GPL-3.0) with strict `mods_root` containment and symlink rejection.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::modules::library::application::ini::document::decode_ini_source;
use crate::modules::library::application::ini::syntax::{
    extract_section_header, strip_3dmigoto_comment,
};
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::AppError;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct MergedAssetRepairItemDto {
    pub relative_dest: String,
    pub source_found: bool,
    pub already_present: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct MergedAssetRepairReportDto {
    pub copyable_count: u32,
    pub copied_count: u32,
    pub missing_count: u32,
    pub items: Vec<MergedAssetRepairItemDto>,
}

fn validate_merged_folder(mods_root: &Path, relative_folder: &str) -> Result<PathBuf, AppError> {
    let trimmed = relative_folder.trim();
    let rel = Path::new(trimmed);
    if trimmed.is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::Security(format!(
            "Invalid mod-relative path: {relative_folder}"
        )));
    }
    let canon_mods = mods_root
        .canonicalize()
        .map_err(|err| AppError::NotFound(format!("Mods root unavailable: {err}")))?;
    let target = ensure_non_symlink_within(&canon_mods, &canon_mods.join(rel))?;
    if !target.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mod folder not found: {relative_folder}"
        )));
    }
    Ok(target)
}

fn parse_merged_mod_header_dirs(content: &str) -> Vec<String> {
    for line in content.lines().take(10) {
        let trimmed = line.trim();
        let Some(after_semi) = trimmed.strip_prefix(';') else {
            continue;
        };
        let lower = after_semi.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("merged mod:") {
            let orig_rest = after_semi
                .trim()
                .get(after_semi.trim().len() - rest.len()..)
                .unwrap_or("");
            return orig_rest
                .split(',')
                .map(|part| part.trim().trim_matches(['"', '\'']).to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    Vec::new()
}

fn parse_indexed_resource_refs(content: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut current_index: Option<usize> = None;
    for line in content.lines() {
        if let Some(header) = extract_section_header(line) {
            if header.to_ascii_lowercase().starts_with("resource") {
                current_index = header
                    .rsplit_once('.')
                    .and_then(|(_, idx)| idx.trim().parse::<usize>().ok());
            } else {
                current_index = None;
            }
            continue;
        }
        let Some(idx) = current_index else {
            continue;
        };
        let code = strip_3dmigoto_comment(line);
        if let Some((lhs, rhs)) = code.split_once('=') {
            if lhs.trim().eq_ignore_ascii_case("filename") {
                let val = rhs.trim().trim_matches(['"', '\'']).trim();
                if !val.is_empty() {
                    out.push((idx, val.to_string()));
                }
            }
        }
    }
    out
}

type AssetRepairPlanItem = (PathBuf, PathBuf, String);

fn collect_repair_plan(
    mods_root: &Path,
    merged_folder: &str,
) -> Result<(Vec<AssetRepairPlanItem>, MergedAssetRepairReportDto), AppError> {
    let canon_mods = mods_root.canonicalize()?;
    let merged_dir = validate_merged_folder(mods_root, merged_folder)?;
    let ini_path = ensure_non_symlink_within(&merged_dir, &merged_dir.join("merged.ini"))?;
    if !ini_path.is_file() {
        return Err(AppError::NotFound(format!(
            "merged.ini not found in {merged_folder}"
        )));
    }
    let decoded = decode_ini_source(&fs::read(&ini_path)?);
    let source_hints = parse_merged_mod_header_dirs(&decoded.text);
    let refs = parse_indexed_resource_refs(&decoded.text);

    let mut seen_dest = BTreeSet::new();
    let mut copy_ops = Vec::new();
    let mut items = Vec::new();
    let mut copyable_count = 0u32;
    let mut missing_count = 0u32;

    for (idx, raw_rel) in refs {
        let normalized_rel = raw_rel.replace('\\', "/");
        let clean_rel = normalized_rel.strip_prefix("./").unwrap_or(&normalized_rel);
        let rel_path = Path::new(clean_rel);
        if rel_path.is_absolute()
            || rel_path.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            missing_count += 1;
            items.push(MergedAssetRepairItemDto {
                relative_dest: clean_rel.to_string(),
                source_found: false,
                already_present: false,
            });
            continue;
        }
        let dest_key = clean_rel.to_ascii_lowercase();
        if !seen_dest.insert(dest_key) {
            continue;
        }
        let dst = merged_dir.join(rel_path);
        if dst.is_file() {
            items.push(MergedAssetRepairItemDto {
                relative_dest: clean_rel.to_string(),
                source_found: true,
                already_present: true,
            });
            continue;
        }
        // Locate tail path inside declared `; Merged Mod:` sibling folder when present inside mods_root.
        let tail: PathBuf = {
            let mut comps = rel_path.components();
            let _first = comps.next();
            let rest: PathBuf = comps.collect();
            if rest.as_os_str().is_empty() {
                rel_path.to_path_buf()
            } else {
                rest
            }
        };
        let mut found_src: Option<PathBuf> = None;
        if let Some(hint) = source_hints.get(idx) {
            let hint_norm = hint.replace('\\', "/");
            let hint_path = Path::new(&hint_norm);
            let candidate_base = if hint_path.is_absolute() {
                hint_path.to_path_buf()
            } else {
                merged_dir.join(hint_path)
            };
            let source_dir = candidate_base.parent().unwrap_or(&candidate_base);
            for rel_candidate in [rel_path, tail.as_path()] {
                let candidate_src = source_dir.join(rel_candidate);
                if let Ok(canon_src) = candidate_src.canonicalize() {
                    if canon_src.starts_with(&canon_mods) && canon_src.is_file() {
                        found_src = Some(canon_src);
                        break;
                    }
                }
            }
        }
        if let Some(src) = found_src {
            copyable_count += 1;
            copy_ops.push((src, dst, clean_rel.to_string()));
            items.push(MergedAssetRepairItemDto {
                relative_dest: clean_rel.to_string(),
                source_found: true,
                already_present: false,
            });
        } else {
            missing_count += 1;
            items.push(MergedAssetRepairItemDto {
                relative_dest: clean_rel.to_string(),
                source_found: false,
                already_present: false,
            });
        }
    }

    Ok((
        copy_ops,
        MergedAssetRepairReportDto {
            copyable_count,
            copied_count: 0,
            missing_count,
            items,
        },
    ))
}

pub fn preview_merged_asset_repair(
    mods_root: &Path,
    merged_folder: &str,
) -> Result<MergedAssetRepairReportDto, AppError> {
    let (_, report) = collect_repair_plan(mods_root, merged_folder)?;
    Ok(report)
}

pub fn execute_merged_asset_repair(
    mods_root: &Path,
    merged_folder: &str,
) -> Result<MergedAssetRepairReportDto, AppError> {
    let merged_dir = validate_merged_folder(mods_root, merged_folder)?;
    let (copy_ops, mut report) = collect_repair_plan(mods_root, merged_folder)?;
    let mut copied = 0u32;
    for (src, dst, _) in copy_ops {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
            ensure_non_symlink_within(&merged_dir, parent)?;
        }
        if fs::symlink_metadata(&dst).is_ok() {
            ensure_non_symlink_within(&merged_dir, &dst)?;
        }
        fs::copy(&src, &dst)?;
        copied += 1;
    }
    report.copied_count = copied;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn repairs_missing_assets_from_sibling_source_and_blocks_escape() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path();
        let src_a = mods.join("SkinA");
        let merged = mods.join("MergedPack");
        fs::create_dir_all(&src_a).unwrap();
        fs::create_dir_all(&merged).unwrap();
        fs::write(src_a.join("body.dds"), b"DDSDATA").unwrap();
        fs::write(
            merged.join("merged.ini"),
            "; Merged Mod: ..\\SkinA\\mod.ini\n[ResourceBody.0]\nfilename = .\\SkinA\\body.dds\n[ResourceEsc.0]\nfilename = ..\\secret.dds\n",
        )
        .unwrap();

        let preview = preview_merged_asset_repair(mods, "MergedPack").unwrap();
        assert_eq!(preview.copyable_count, 1);
        assert_eq!(preview.missing_count, 1);

        let result = execute_merged_asset_repair(mods, "MergedPack").unwrap();
        assert_eq!(result.copied_count, 1);
        assert_eq!(fs::read(merged.join("SkinA/body.dds")).unwrap(), b"DDSDATA");
    }
}
