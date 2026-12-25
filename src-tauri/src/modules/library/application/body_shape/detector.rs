//! Safe discovery and pairing of `Position*.buf` (stride 40), `Blend*.buf` (stride 32),
//! and index buffers (`.ib`) inside a mod folder without path traversal or symlink escape.

use super::bone_analyzer::analyze_mesh_regions;
use super::{
    BodyShapeActiveState, BodyShapePreviewPlan, BodyShapeTargetEntry, BLEND_STRIDE,
    BODY_SHAPE_BACKUP_SUFFIX, BODY_SHAPE_META_FILENAME, POSITION_STRIDE,
};
use crate::modules::games::api::domain::models::GameType;
pub(crate) use crate::modules::library::application::glossy_skin::detector::try_rel_unix_inside;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::shared::errors::AppError;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;
const MIN_BODY_VERTICES: usize = 120;

fn re_section() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^\s*\[([^\]]+)\]\s*$").expect("valid section regex"))
}

fn re_prop() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*(filename|stride)\s*=\s*(.+?)\s*$").expect("valid prop regex")
    })
}

pub fn backup_path_for(path: &Path) -> PathBuf {
    crate::modules::library::application::ini::write::backup_path_with_suffix(
        path,
        BODY_SHAPE_BACKUP_SUFFIX,
    )
}

pub fn read_body_shape_active_state(mod_root: &Path) -> Option<BodyShapeActiveState> {
    let meta = mod_root.join(BODY_SHAPE_META_FILENAME);
    let bytes = fs::read(meta).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn is_supported_game(game_type: GameType) -> bool {
    matches!(
        game_type,
        GameType::Gimi | GameType::Srmi | GameType::Zzmi | GameType::Himi
    )
}

pub(crate) fn is_z_up_game(game_type: GameType) -> bool {
    matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi)
}

fn is_disabled_dir_name(name: &str) -> bool {
    is_disabled_folder(name) || name.to_ascii_lowercase().starts_with(".emmm_")
}

#[derive(Debug, Clone)]
pub(crate) struct RawBufferCandidate {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub paired_blend_rel: Option<String>,
    pub paired_ib_rel: Option<String>,
    pub paired_ib_rels: Vec<String>,
    pub vertex_count: usize,
    pub stride: usize,
}

fn stem_prefix(rel_path: &str) -> String {
    let fname = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let lower = fname.to_ascii_lowercase();
    for tok in ["position", "blend", "texcoord", ".buf", ".vb", ".ib"] {
        if let Some(idx) = lower.find(tok) {
            return lower[..idx].trim_end_matches(['_', '-', ' ']).to_string();
        }
    }
    lower
}

fn dir_of(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

fn collect_ini_strides(mod_root: &Path, ini_path: &Path, map: &mut BTreeMap<String, usize>) {
    let Ok(content) = fs::read_to_string(ini_path) else {
        return;
    };
    let parent = ini_path.parent().unwrap_or(mod_root);
    let mut cur_stride: Option<usize> = None;
    let mut cur_file: Option<PathBuf> = None;
    let flush = |stride: &mut Option<usize>,
                 file: &mut Option<PathBuf>,
                 out: &mut BTreeMap<String, usize>| {
        if let (Some(st), Some(fp)) = (stride.take(), file.take()) {
            if let Some(rel) = try_rel_unix_inside(mod_root, &fp) {
                out.insert(rel.to_ascii_lowercase(), st);
            }
        }
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        if re_section().is_match(trimmed) {
            flush(&mut cur_stride, &mut cur_file, map);
            continue;
        }
        if let Some(cap) = re_prop().captures(trimmed) {
            let key = cap[1].to_ascii_lowercase();
            let val = cap[2].trim().trim_matches('"');
            if key == "stride" {
                cur_stride = val.parse::<usize>().ok();
            } else if key == "filename" {
                cur_file = Some(parent.join(val.replace('\\', "/")));
            }
        }
    }
    flush(&mut cur_stride, &mut cur_file, map);
}

pub(crate) fn scan_position_targets(mod_root: &Path) -> Vec<RawBufferCandidate> {
    let mut ini_strides = BTreeMap::new();
    let mut pos_files: Vec<(String, PathBuf, usize)> = Vec::new();
    let mut blend_files: Vec<(String, PathBuf, usize)> = Vec::new();
    let mut ib_files: Vec<(String, PathBuf)> = Vec::new();
    let mut seen = BTreeSet::new();

    for entry in WalkDir::new(mod_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || !entry.file_type().is_dir()
                || !entry.file_name().to_str().is_some_and(is_disabled_dir_name)
        })
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
    {
        if !entry.file_type().is_file() || entry.file_type().is_symlink() {
            continue;
        }
        let path = entry.path();
        let fname = entry.file_name().to_str().unwrap_or("");
        let fl = fname.to_ascii_lowercase();
        if fl.ends_with(".ini") {
            if !is_disabled_folder(fname) && !fl.starts_with(".emmm_") {
                collect_ini_strides(mod_root, path, &mut ini_strides);
            }
            continue;
        }
        if fl.ends_with(BODY_SHAPE_BACKUP_SUFFIX) || fl.starts_with(".bodyshape") {
            continue;
        }
        let Some(rel) = try_rel_unix_inside(mod_root, path) else {
            continue;
        };
        if !seen.insert(rel.to_ascii_lowercase()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let sz = meta.len() as usize;
        if fl.ends_with(".ib") {
            ib_files.push((rel, path.to_path_buf()));
            continue;
        }
        if !(fl.ends_with(".buf") || fl.ends_with(".vb")) {
            continue;
        }
        if fl.contains("position") {
            if sz >= MIN_BODY_VERTICES * POSITION_STRIDE && sz.is_multiple_of(POSITION_STRIDE) {
                pos_files.push((rel, path.to_path_buf(), sz / POSITION_STRIDE));
            }
        } else if fl.contains("blend")
            && sz >= MIN_BODY_VERTICES * BLEND_STRIDE
            && sz.is_multiple_of(BLEND_STRIDE)
        {
            blend_files.push((rel, path.to_path_buf(), sz / BLEND_STRIDE));
        }
    }

    pos_files.retain(|(rel, _, _)| {
        !ini_strides
            .get(&rel.to_ascii_lowercase())
            .is_some_and(|st| *st != POSITION_STRIDE)
    });
    pos_files.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

    pos_files
        .into_iter()
        .map(|(rel, abs, vcount)| {
            let dir = dir_of(&rel);
            let stem = stem_prefix(&rel);
            let paired_blend_rel = blend_files
                .iter()
                .filter(|(_, _, bc)| *bc == vcount)
                .min_by_key(|(brel, _, _)| {
                    let same_dir = usize::from(dir_of(brel) != dir);
                    let same_stem = usize::from(stem_prefix(brel) != stem);
                    (same_dir, same_stem, brel.len())
                })
                .map(|(brel, _, _)| brel.clone());

            let mut matching_ibs: Vec<String> = ib_files
                .iter()
                .filter(|(irel, _)| dir_of(irel) == dir)
                .map(|(irel, _)| irel.clone())
                .collect();
            matching_ibs.sort_by_key(|irel| {
                let il = irel.to_ascii_lowercase();
                let is_body = usize::from(!il.contains("body"));
                let same_stem = usize::from(!stem.is_empty() && !il.contains(&stem));
                (same_stem, is_body, irel.len())
            });
            let paired_ib_rel = matching_ibs.first().cloned();

            RawBufferCandidate {
                rel_path: rel,
                abs_path: abs,
                paired_blend_rel,
                paired_ib_rel,
                paired_ib_rels: matching_ibs,
                vertex_count: vcount,
                stride: POSITION_STRIDE,
            }
        })
        .collect()
}

pub fn preview_body_shape(
    mod_root: &Path,
    game_type: GameType,
) -> Result<BodyShapePreviewPlan, AppError> {
    if !is_supported_game(game_type) {
        return Ok(BodyShapePreviewPlan {
            game_type,
            supported: false,
            unsupported_reason: Some(
                "Body Shape currently supports GIMI, SRMI, ZZMI, and HIMI mods with stride-40 Position.buf."
                    .to_string(),
            ),
            has_any_backup: false,
            active_state: None,
            entries: Vec::new(),
        });
    }

    let z_up = is_z_up_game(game_type);
    let candidates = scan_position_targets(mod_root);
    let mut entries = Vec::with_capacity(candidates.len());
    let mut has_any_backup = false;

    for (idx, cand) in candidates.into_iter().enumerate() {
        let bak = backup_path_for(&cand.abs_path);
        let has_backup = bak.is_file();
        if has_backup {
            has_any_backup = true;
        }
        let pos_src = if has_backup { &bak } else { &cand.abs_path };
        let Ok(pos_bytes) = fs::read(pos_src) else {
            continue;
        };
        let blend_bytes = cand
            .paired_blend_rel
            .as_ref()
            .and_then(|brel| fs::read(mod_root.join(brel)).ok());
        let analysis = analyze_mesh_regions(&pos_bytes, blend_bytes.as_deref(), z_up);
        let rel_lower = cand.rel_path.to_ascii_lowercase();
        let is_face_only = rel_lower.contains("face") || rel_lower.contains("weapon");
        let recommended = !is_face_only && (idx == 0 || cand.vertex_count >= 2_500);

        entries.push(BodyShapeTargetEntry {
            rel_path: cand.rel_path,
            paired_blend_rel_path: cand.paired_blend_rel,
            paired_ib_rel_path: cand.paired_ib_rel,
            paired_ib_rel_paths: cand.paired_ib_rels,
            vertex_count: cand.vertex_count as u32,
            stride: cand.stride as u32,
            has_backup,
            recommended,
            regions: analysis.info,
        });
    }

    Ok(BodyShapePreviewPlan {
        game_type,
        supported: true,
        unsupported_reason: None,
        has_any_backup,
        active_state: read_body_shape_active_state(mod_root),
        entries,
    })
}
