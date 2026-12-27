//! Safe discovery and pairing of `Position*.buf` / `VB0` (stride 40 or EFMI stride 16),
//! `Blend*.buf` / `VB2` (stride 32 or EFMI stride 12), and index buffers (`.ib` / `IB.buf`)
//! inside a mod folder without path traversal or symlink escape.

use super::bone_analyzer::{analyze_mesh_regions_with_strides, extract_embedded_blend};
use super::{
    is_combined_draw_vb_stride, BodyShapeActiveState, BodyShapePreviewPlan, BodyShapeTargetEntry,
    BLEND_STRIDE, BODY_SHAPE_BACKUP_SUFFIX, BODY_SHAPE_META_FILENAME, EFMI_BLEND_STRIDE,
    EFMI_POSITION_STRIDE, POSITION_STRIDE,
};
use crate::modules::games::api::domain::models::GameType;
pub(crate) use crate::modules::library::application::glossy_skin::detector::try_rel_unix_inside;
use crate::modules::library::application::mod3d::base_assets::is_disabled_or_hidden_entry;
use crate::modules::library::application::mod_profile::{profile_mod, DrawAnatomyKind};
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::shared::errors::AppError;
use lru::LruCache;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;
const MIN_BODY_VERTICES: usize = 120;

const NON_BODY_KEYWORDS: &[&str] = &[
    "hair", "bang", "ponytail", "twintail", "braid", "ahoge", "face", "eyestar", "eyebrow",
    "eyelash", "weapon", "sword", "claymore", "polearm", "catalyst", "visor", "shadow", "halo",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IbIndexFormat {
    U16,
    U32,
}

#[derive(Debug, Clone)]
pub(crate) struct RawIbTarget {
    pub rel_path: String,
    pub format: Option<IbIndexFormat>,
}

#[derive(Debug, Clone)]
pub(crate) struct RawBufferCandidate {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub paired_blend_rel: Option<String>,
    pub paired_blend_stride: usize,
    pub paired_ib_rel: Option<String>,
    pub paired_ib_rels: Vec<String>,
    pub paired_ibs: Vec<RawIbTarget>,
    pub vertex_count: usize,
    pub stride: usize,
}

fn re_section() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^\s*\[([^\]]+)\]\s*$").expect("valid section regex"))
}

fn re_kv() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*([A-Za-z0-9_.-]+)\s*=\s*(.+?)\s*$").expect("valid kv regex"))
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
        GameType::Gimi | GameType::Srmi | GameType::Zzmi | GameType::Himi | GameType::Efmi
    )
}

pub(crate) fn is_z_up_game(game_type: GameType) -> bool {
    matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi)
}

fn is_disabled_dir_name(name: &str) -> bool {
    is_disabled_or_hidden_entry(name)
}

fn is_non_body_buffer_name(rel_lower: &str) -> bool {
    let fname = rel_lower.rsplit('/').next().unwrap_or(rel_lower);
    if NON_BODY_KEYWORDS.iter().any(|kw| fname.contains(kw)) {
        return true;
    }
    // Exclude standalone "bow" weapon buffers while keeping words like "elbow" or "rainbow".
    if fname.contains("_bow") || fname.contains("-bow") || fname.starts_with("bow") {
        return true;
    }
    false
}

fn stem_prefix(rel_path: &str) -> String {
    let fname = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let lower = fname.to_ascii_lowercase();
    for tok in [
        "position",
        "blend",
        "texcoord",
        "_vb0",
        "_vb1",
        "_vb2",
        "_ib",
        "-component",
        "_component",
        ".buf",
        ".vb",
        ".ib",
    ] {
        if let Some(idx) = lower.find(tok) {
            return lower[..idx].trim_end_matches(['_', '-', ' ']).to_string();
        }
    }
    lower
}

fn dir_of(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

fn strip_ref_prefix(raw: &str) -> &str {
    let trimmed = raw.trim().trim_matches('"');
    let stripped = trimmed
        .strip_prefix("ref ")
        .or_else(|| trimmed.strip_prefix("REF "))
        .or_else(|| trimmed.strip_prefix("Ref "))
        .unwrap_or(trimmed);
    stripped.split(';').next().unwrap_or(stripped).trim()
}

#[derive(Debug, Clone, Default)]
struct IniResourceInfo {
    rel_path: String,
    stride: Option<usize>,
}

#[derive(Debug, Default)]
struct IniBufferGraph {
    /// Lowercase rel_path -> stride declared in INI
    strides: BTreeMap<String, usize>,
    /// Lowercase rel_path -> IB format declared in INI
    ib_formats: BTreeMap<String, IbIndexFormat>,
    /// Lowercase vb0 rel_path -> paired blend rel_path (from vb2/vb1 binding)
    vb0_to_blend: BTreeMap<String, String>,
    /// Lowercase vb0 rel_path -> paired IB rel_paths
    vb0_to_ibs: BTreeMap<String, Vec<String>>,
    /// Lowercase rel_path of resources bound to vb0 (position vertex buffers)
    vb0_rels: BTreeSet<String>,
    /// Lowercase rel_path of resources bound to blend slot
    blend_rels: BTreeSet<String>,
}

fn parse_ib_format(val: &str) -> Option<IbIndexFormat> {
    let up = val.trim().to_ascii_uppercase();
    if up.contains("R16_UINT") {
        Some(IbIndexFormat::U16)
    } else if up.contains("R32_UINT") {
        Some(IbIndexFormat::U32)
    } else {
        None
    }
}

fn collect_ini_buffer_graph(mod_root: &Path, ini_path: &Path, graph: &mut IniBufferGraph) {
    let Ok(content) = fs::read_to_string(ini_path) else {
        return;
    };
    let parent = ini_path.parent().unwrap_or(mod_root);

    let mut resources: BTreeMap<String, IniResourceInfo> = BTreeMap::new();
    #[derive(Default)]
    struct DrawSection {
        vb0: Option<String>,
        vb1: Option<String>,
        vb2: Option<String>,
        ibs: Vec<String>,
    }
    let mut draw_sections: Vec<DrawSection> = Vec::new();

    let mut cur_res_name: Option<String> = None;
    let mut cur_res_stride: Option<usize> = None;
    let mut cur_res_fmt: Option<IbIndexFormat> = None;
    let mut cur_res_file: Option<PathBuf> = None;
    let mut cur_draw: Option<DrawSection> = None;

    let flush = |res_name: &mut Option<String>,
                 res_stride: &mut Option<usize>,
                 res_fmt: &mut Option<IbIndexFormat>,
                 res_file: &mut Option<PathBuf>,
                 draw: &mut Option<DrawSection>,
                 resources: &mut BTreeMap<String, IniResourceInfo>,
                 draw_sections: &mut Vec<DrawSection>,
                 graph: &mut IniBufferGraph| {
        if let (Some(name), Some(fp)) = (res_name.take(), res_file.take()) {
            let st = res_stride.take();
            let fmt = res_fmt.take();
            if let Some(rel) = try_rel_unix_inside(mod_root, &fp) {
                let rel_l = rel.to_ascii_lowercase();
                if let Some(s) = st {
                    graph.strides.insert(rel_l.clone(), s);
                }
                if let Some(f) = fmt {
                    graph.ib_formats.insert(rel_l.clone(), f);
                }
                resources.insert(
                    name,
                    IniResourceInfo {
                        rel_path: rel,
                        stride: st,
                    },
                );
            }
        } else {
            res_name.take();
            res_stride.take();
            res_fmt.take();
            res_file.take();
        }
        if let Some(d) = draw.take() {
            if d.vb0.is_some() {
                draw_sections.push(d);
            }
        }
    };

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        if let Some(cap) = re_section().captures(trimmed) {
            flush(
                &mut cur_res_name,
                &mut cur_res_stride,
                &mut cur_res_fmt,
                &mut cur_res_file,
                &mut cur_draw,
                &mut resources,
                &mut draw_sections,
                graph,
            );
            let cur_sec_lower = cap[1].trim().to_ascii_lowercase();
            if cur_sec_lower.starts_with("resource") {
                cur_res_name = Some(cur_sec_lower.clone());
            } else if cur_sec_lower.starts_with("textureoverride")
                || cur_sec_lower.starts_with("commandlist")
            {
                cur_draw = Some(DrawSection::default());
            }
            continue;
        }
        let Some(cap) = re_kv().captures(trimmed) else {
            continue;
        };
        let key = cap[1].trim().to_ascii_lowercase();
        let val_raw = cap[2].trim();
        let val_clean = val_raw.split(';').next().unwrap_or(val_raw).trim();

        if cur_res_name.is_some() {
            match key.as_str() {
                "stride" => cur_res_stride = val_clean.parse::<usize>().ok(),
                "format" => cur_res_fmt = parse_ib_format(val_clean),
                "filename" => {
                    cur_res_file = Some(parent.join(val_clean.trim_matches('"').replace('\\', "/")))
                }
                _ => {}
            }
        } else if let Some(d) = cur_draw.as_mut() {
            let target = strip_ref_prefix(val_clean).to_ascii_lowercase();
            if target.is_empty() || target == "null" {
                continue;
            }
            match key.as_str() {
                "vb0" if d.vb0.is_none() => d.vb0 = Some(target),
                "vb1" if d.vb1.is_none() => d.vb1 = Some(target),
                "vb2" if d.vb2.is_none() && !target.ends_with("_lod") => d.vb2 = Some(target),
                "ib" if !d.ibs.contains(&target) => {
                    d.ibs.push(target);
                }
                _ => {}
            }
        }
    }

    flush(
        &mut cur_res_name,
        &mut cur_res_stride,
        &mut cur_res_fmt,
        &mut cur_res_file,
        &mut cur_draw,
        &mut resources,
        &mut draw_sections,
        graph,
    );

    for d in draw_sections {
        let Some(vb0_res_name) = d.vb0 else {
            continue;
        };
        let Some(vb0_info) = resources.get(&vb0_res_name) else {
            continue;
        };
        let vb0_rel_l = vb0_info.rel_path.to_ascii_lowercase();
        graph.vb0_rels.insert(vb0_rel_l.clone());

        // Identify paired Blend resource: prefer vb2 if it looks like Blend/VB2 or has stride 32/12,
        // else check vb1 if its resource name/filename indicates Blend (GIMI uses vb2=Blend or vb1=Blend).
        let is_blend_res = |res_name: &str, info: &IniResourceInfo| -> bool {
            let rl = info.rel_path.to_ascii_lowercase();
            let nl = res_name.to_ascii_lowercase();
            if rl.contains("blend")
                || nl.contains("blend")
                || rl.contains("_vb2")
                || nl.contains("_vb2")
            {
                return !rl.contains("_lod") && !nl.contains("_lod");
            }
            info.stride == Some(BLEND_STRIDE)
        };

        let blend_candidate = d
            .vb2
            .as_deref()
            .and_then(|n| resources.get(n).map(|info| (n, info)))
            .filter(|(n, info)| is_blend_res(n, info))
            .or_else(|| {
                d.vb1
                    .as_deref()
                    .and_then(|n| resources.get(n).map(|info| (n, info)))
                    .filter(|(n, info)| is_blend_res(n, info))
            });

        if let Some((_, binfo)) = blend_candidate {
            graph
                .vb0_to_blend
                .entry(vb0_rel_l.clone())
                .or_insert_with(|| binfo.rel_path.clone());
            graph.blend_rels.insert(binfo.rel_path.to_ascii_lowercase());
        }

        for ib_res_name in d.ibs {
            if let Some(ib_info) = resources.get(&ib_res_name) {
                let list = graph.vb0_to_ibs.entry(vb0_rel_l.clone()).or_default();
                if !list
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(&ib_info.rel_path))
                {
                    list.push(ib_info.rel_path.clone());
                }
            }
        }
    }
}

const SCAN_POSITION_CACHE_CAP: usize = 32;
const MAX_POSITION_WATCHED_DIRS: usize = 64;
const MAX_POSITION_WATCHED_FILES: usize = 256;

#[derive(Clone)]
struct CachedPositionTargets {
    watched_dirs: Vec<(PathBuf, u128)>,
    watched_files: Vec<(PathBuf, u64, u128)>,
    targets: Vec<RawBufferCandidate>,
}

fn scan_position_cache() -> &'static Mutex<LruCache<(PathBuf, u8), CachedPositionTargets>> {
    static CACHE: OnceLock<Mutex<LruCache<(PathBuf, u8), CachedPositionTargets>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(SCAN_POSITION_CACHE_CAP).expect("nonzero position cache cap"),
        ))
    })
}

fn path_stamp_ns(path: &Path) -> Option<(u64, u128)> {
    let meta = fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime_ns))
}

fn is_position_cache_fresh(cached: &CachedPositionTargets) -> bool {
    for (dir, expected_mtime) in &cached.watched_dirs {
        let Some((_, mtime)) = path_stamp_ns(dir) else {
            return false;
        };
        if mtime != *expected_mtime {
            return false;
        }
    }
    for (file, expected_len, expected_mtime) in &cached.watched_files {
        let Some((len, mtime)) = path_stamp_ns(file) else {
            return false;
        };
        if len != *expected_len || mtime != *expected_mtime {
            return false;
        }
    }
    true
}

pub(crate) fn invalidate_scan_position_targets_cache(mod_root: Option<&Path>) {
    let Ok(mut guard) = scan_position_cache().lock() else {
        return;
    };
    let Some(root) = mod_root else {
        guard.clear();
        return;
    };
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let keys: Vec<(PathBuf, u8)> = guard
        .iter()
        .filter(|((p, _), _)| p == root || p == &canon)
        .map(|(k, _)| k.clone())
        .collect();
    for key in keys {
        guard.pop(&key);
    }
}

pub(crate) fn scan_position_targets(
    mod_root: &Path,
    game_type: GameType,
) -> Vec<RawBufferCandidate> {
    let cache_key = (
        mod_root
            .canonicalize()
            .unwrap_or_else(|_| mod_root.to_path_buf()),
        crate::modules::library::application::glossy_skin::game_type_cache_key(game_type),
    );
    if let Ok(mut guard) = scan_position_cache().lock() {
        if let Some(cached) = guard.get(&cache_key) {
            if is_position_cache_fresh(cached) {
                return cached.targets.clone();
            }
        }
    }

    let cached = scan_position_targets_uncached(mod_root, game_type);
    let targets = cached.targets.clone();
    if !cached.watched_dirs.is_empty()
        && cached.watched_dirs.len() <= MAX_POSITION_WATCHED_DIRS
        && cached.watched_files.len() <= MAX_POSITION_WATCHED_FILES
    {
        if let Ok(mut guard) = scan_position_cache().lock() {
            guard.put(cache_key, cached);
        }
    }
    targets
}

fn scan_position_targets_uncached(mod_root: &Path, game_type: GameType) -> CachedPositionTargets {
    let allow_efmi_stride16 = game_type == GameType::Efmi;
    let mut graph = IniBufferGraph::default();
    // Seed buffer graph from cached `ModProfile` AST scan (captures ZZMI `Resource_<8hex>`
    // underscore aliases and avoids re-deriving strides already parsed in Stage 1).
    if let Ok(prof) =
        crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type)
    {
        for (k, v) in &prof.buffer_graph.strides {
            graph.strides.entry(k.clone()).or_insert(*v);
        }
        for (k, fmt) in &prof.buffer_graph.ib_formats {
            if let Some(parsed) = parse_ib_format(fmt) {
                graph.ib_formats.entry(k.clone()).or_insert(parsed);
            }
        }
        for (k, v) in &prof.buffer_graph.vb0_to_blend {
            graph
                .vb0_to_blend
                .entry(k.clone())
                .or_insert_with(|| v.clone());
        }
        for (k, v) in &prof.buffer_graph.vb0_to_ibs {
            graph
                .vb0_to_ibs
                .entry(k.clone())
                .or_insert_with(|| v.clone());
        }
        graph
            .vb0_rels
            .extend(prof.buffer_graph.vb0_rels.iter().cloned());
        graph
            .blend_rels
            .extend(prof.buffer_graph.blend_rels.iter().cloned());
    }
    let mut all_files: Vec<(String, PathBuf, usize)> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut watched_dirs: Vec<(PathBuf, u128)> = Vec::new();
    let mut watched_files: Vec<(PathBuf, u64, u128)> = Vec::new();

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
        let path = entry.path();
        if entry.file_type().is_dir() && !entry.file_type().is_symlink() {
            if watched_dirs.len() <= MAX_POSITION_WATCHED_DIRS {
                if let Some((_, mtime)) = path_stamp_ns(path) {
                    watched_dirs.push((path.to_path_buf(), mtime));
                }
            }
            continue;
        }
        if !entry.file_type().is_file() || entry.file_type().is_symlink() {
            continue;
        }
        let fname = entry.file_name().to_str().unwrap_or("");
        let fl = fname.to_ascii_lowercase();
        if fl.ends_with(".ini") {
            if !is_disabled_folder(fname) && !fl.starts_with(".emmm_") {
                if watched_files.len() <= MAX_POSITION_WATCHED_FILES {
                    if let Some((len, mtime)) = path_stamp_ns(path) {
                        watched_files.push((path.to_path_buf(), len, mtime));
                    }
                }
                collect_ini_buffer_graph(mod_root, path, &mut graph);
            }
            continue;
        }
        if fl.ends_with(BODY_SHAPE_BACKUP_SUFFIX) || fl.starts_with(".bodyshape") {
            continue;
        }
        if (fl.ends_with(".buf") || fl.ends_with(".vb") || fl.ends_with(".ib"))
            && watched_files.len() <= MAX_POSITION_WATCHED_FILES
        {
            if let Some((len, mtime)) = path_stamp_ns(path) {
                watched_files.push((path.to_path_buf(), len, mtime));
            }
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
        all_files.push((rel, path.to_path_buf(), meta.len() as usize));
    }

    // (rel, abs, vcount, stride)
    let mut pos_files: Vec<(String, PathBuf, usize, usize)> = Vec::new();
    let mut blend_files: Vec<(String, PathBuf, usize, usize)> = Vec::new();
    let mut ib_files: Vec<(String, PathBuf)> = Vec::new();

    for (rel, abs, sz) in all_files {
        let rel_l = rel.to_ascii_lowercase();
        let fname = rel_l.rsplit('/').next().unwrap_or(&rel_l);
        if fname.ends_with(".ib") || fname.contains("_ib.") || graph.ib_formats.contains_key(&rel_l)
        {
            if sz >= 6 {
                ib_files.push((rel, abs));
            }
            continue;
        }
        if !(fname.ends_with(".buf") || fname.ends_with(".vb")) {
            continue;
        }
        if fname.contains("_lod") {
            continue;
        }
        let ini_stride = graph.strides.get(&rel_l).copied();

        let is_pos_name = fname.contains("position")
            || (ini_stride.is_some_and(is_combined_draw_vb_stride)
                && (graph.vb0_rels.contains(&rel_l)
                    || fname.contains("draw")
                    || fname.contains("vb0")))
            || (allow_efmi_stride16 && (fname.contains("_vb0") || graph.vb0_rels.contains(&rel_l)));
        let is_blend_name = fname.contains("blend")
            || (allow_efmi_stride16
                && (fname.contains("_vb2") || graph.blend_rels.contains(&rel_l)));

        if is_pos_name && !is_blend_name {
            let chosen_stride = match ini_stride {
                Some(POSITION_STRIDE) => Some(POSITION_STRIDE),
                Some(EFMI_POSITION_STRIDE) if allow_efmi_stride16 => Some(EFMI_POSITION_STRIDE),
                Some(s) if is_combined_draw_vb_stride(s) => Some(s),
                Some(_) => None,
                None if !allow_efmi_stride16 => Some(POSITION_STRIDE),
                None => {
                    if fname.contains("_vb0") || sz % POSITION_STRIDE != 0 {
                        Some(EFMI_POSITION_STRIDE)
                    } else {
                        Some(POSITION_STRIDE)
                    }
                }
            };
            if let Some(st) = chosen_stride {
                if sz >= MIN_BODY_VERTICES * st && sz.is_multiple_of(st) {
                    pos_files.push((rel, abs, sz / st, st));
                }
            }
        } else if is_blend_name {
            let chosen_stride = match ini_stride {
                Some(BLEND_STRIDE) => Some(BLEND_STRIDE),
                Some(EFMI_BLEND_STRIDE) if allow_efmi_stride16 => Some(EFMI_BLEND_STRIDE),
                Some(_) => None,
                None if !allow_efmi_stride16 => Some(BLEND_STRIDE),
                None => {
                    if fname.contains("_vb2") || sz % BLEND_STRIDE != 0 {
                        Some(EFMI_BLEND_STRIDE)
                    } else {
                        Some(BLEND_STRIDE)
                    }
                }
            };
            if let Some(st) = chosen_stride {
                if sz >= MIN_BODY_VERTICES * st && sz.is_multiple_of(st) {
                    blend_files.push((rel, abs, sz / st, st));
                }
            }
        }
    }

    pos_files.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

    let targets = pos_files
        .into_iter()
        .map(|(rel, abs, vcount, stride)| {
            let rel_l = rel.to_ascii_lowercase();
            let dir = dir_of(&rel);
            let stem = stem_prefix(&rel);
            let expected_blend_stride = if stride == EFMI_POSITION_STRIDE {
                EFMI_BLEND_STRIDE
            } else {
                BLEND_STRIDE
            };

            // 1. Prefer exact INI-paired Blend buffer (verifying vertex count matches).
            let ini_paired_blend = graph.vb0_to_blend.get(&rel_l).and_then(|brel| {
                blend_files
                    .iter()
                    .find(|(cand_rel, _, bc, bs)| {
                        cand_rel.eq_ignore_ascii_case(brel)
                            && *bc == vcount
                            && *bs == expected_blend_stride
                    })
                    .map(|(cand_rel, _, _, bs)| (cand_rel.clone(), *bs))
            });

            // 2. Fallback: match ONLY inside the SAME directory (never pair across sibling variants!).
            let paired_blend = ini_paired_blend.or_else(|| {
                blend_files
                    .iter()
                    .filter(|(brel, _, bc, bs)| {
                        *bc == vcount && *bs == expected_blend_stride && dir_of(brel) == dir
                    })
                    .min_by_key(|(brel, _, _, _)| {
                        let same_stem = usize::from(stem_prefix(brel) != stem);
                        (same_stem, brel.len())
                    })
                    .map(|(brel, _, _, bs)| (brel.clone(), *bs))
            });

            let (paired_blend_rel, paired_blend_stride) = match paired_blend {
                Some((r, s)) => (Some(r), s),
                None => (None, expected_blend_stride),
            };

            // 1. Prefer exact INI-paired IB files.
            let mut matching_ibs: Vec<String> =
                graph.vb0_to_ibs.get(&rel_l).cloned().unwrap_or_default();

            // 2. Fallback: same-directory IBs, filtered to matching stem prefix if any match.
            if matching_ibs.is_empty() {
                let same_dir_ibs: Vec<String> = ib_files
                    .iter()
                    .filter(|(irel, _)| dir_of(irel) == dir)
                    .map(|(irel, _)| irel.clone())
                    .collect();
                let stem_matched: Vec<String> = if !stem.is_empty() {
                    same_dir_ibs
                        .iter()
                        .filter(|irel| irel.to_ascii_lowercase().contains(&stem))
                        .cloned()
                        .collect()
                } else {
                    Vec::new()
                };
                matching_ibs = if !stem_matched.is_empty() {
                    stem_matched
                } else {
                    same_dir_ibs
                };
                matching_ibs.sort_by_key(|irel| {
                    let il = irel.to_ascii_lowercase();
                    let is_body = usize::from(!il.contains("body"));
                    let same_stem = usize::from(!stem.is_empty() && !il.contains(&stem));
                    (same_stem, is_body, irel.len())
                });
            }

            let paired_ibs: Vec<RawIbTarget> = matching_ibs
                .iter()
                .map(|irel| RawIbTarget {
                    rel_path: irel.clone(),
                    format: graph.ib_formats.get(&irel.to_ascii_lowercase()).copied(),
                })
                .collect();
            let paired_ib_rel = matching_ibs.first().cloned();

            RawBufferCandidate {
                rel_path: rel,
                abs_path: abs,
                paired_blend_rel,
                paired_blend_stride,
                paired_ib_rel,
                paired_ib_rels: matching_ibs,
                paired_ibs,
                vertex_count: vcount,
                stride,
            }
        })
        .collect();
    CachedPositionTargets {
        watched_dirs,
        watched_files,
        targets,
    }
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
                "Body Shape currently supports GIMI, SRMI, ZZMI, HIMI, and EFMI mods.".to_string(),
            ),
            has_any_backup: false,
            active_state: None,
            entries: Vec::new(),
        });
    }

    let z_up = is_z_up_game(game_type);
    let mod_prof = profile_mod(mod_root, game_type).ok();
    // V4 Entity Gate: disable Body Shape on non-humanoid 3D entities (partners/summons,
    // creatures/centaurs, weapon-only, hair-only, prop/accessory, LOD companions).
    if let Some(ref prof) = mod_prof {
        if prof.entity_kind
            != crate::modules::library::application::mod_profile::ModEntityKind::TextureOverrideOnly
            && !prof.entity_kind.allows_body_shape()
        {
            return Ok(BodyShapePreviewPlan {
                game_type,
                supported: false,
                unsupported_reason: Some(format!(
                    "Body Shape is not available for {} mods.",
                    prof.entity_kind
                        .diagnostic_badge()
                        .unwrap_or("non-humanoid")
                )),
                has_any_backup: false,
                active_state: read_body_shape_active_state(mod_root),
                entries: Vec::new(),
            });
        }
    }
    let candidates = scan_position_targets(mod_root, game_type);
    let mut entries = Vec::with_capacity(candidates.len());
    let mut has_any_backup = false;

    for cand in candidates {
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
            .and_then(|brel| fs::read(mod_root.join(brel)).ok())
            .or_else(|| extract_embedded_blend(&pos_bytes, cand.stride).map(|(b, _)| b));
        let analysis = analyze_mesh_regions_with_strides(
            &pos_bytes,
            cand.stride,
            blend_bytes.as_deref(),
            cand.paired_blend_stride,
            z_up,
        );
        let rel_lower = cand.rel_path.to_ascii_lowercase();
        let fname_lower = rel_lower.rsplit('/').next().unwrap_or(&rel_lower);
        // ZZMI mods frequently merge legs/hips/skirts into `*HairPosition.buf` (e.g. Burnice skirt y=0.78,
        // Belle/Caesar legs y=-0.05). Only exclude `"hair"` buffers whose vertices stay strictly above waist/chest!
        let unit_scale = if analysis.height > 15.0 {
            analysis.height / 1.65
        } else {
            1.0
        };
        let is_merged_hair_body = fname_lower.contains("hair")
            && !fname_lower.contains("weapon")
            && !fname_lower.contains("face")
            && (analysis.y_min / unit_scale) < 1.02;
        let vb_anatomy = mod_prof
            .as_ref()
            .map(|p| p.vb0_anatomy(&cand.rel_path))
            .unwrap_or(DrawAnatomyKind::Unknown);
        let profile_non_body = matches!(
            vb_anatomy,
            DrawAnatomyKind::Weapon | DrawAnatomyKind::Face | DrawAnatomyKind::Accessory
        ) || (vb_anatomy == DrawAnatomyKind::HeadHair
            && !is_merged_hair_body);
        let is_non_body = profile_non_body
            || (!is_merged_hair_body && is_non_body_buffer_name(&rel_lower))
            || analysis.is_fragment;
        let has_body_bones = !analysis.info.chest_bones.is_empty()
            || !analysis.info.hips_bones.is_empty()
            || !analysis.info.thigh_bones.is_empty();
        let recommended = !is_non_body
            && (if game_type == GameType::Efmi {
                // Include companion torso/jacket/corset/skirt/holster ComponentN_VB0 buffers so
                // outer garments deform in 1:1 lockstep with the primary body mesh.
                has_body_bones
                    || matches!(
                        vb_anatomy,
                        DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs
                    )
                    || cand.vertex_count >= 500
            } else {
                cand.vertex_count >= 2_500 || has_body_bones
            });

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

    // Prioritize recommended + default/first variant subdirs (`00`/`01`/`02`/`0Default`, fixing
    // SRMI Bronya 80-variant packs) + entries with detected chest bones before raw vertex count.
    let is_primary_variant_rel = |rel: &str| -> bool {
        let low = rel.to_ascii_lowercase();
        !low.contains('/')
            || low.starts_with("00")
            || low.starts_with("01")
            || low.starts_with("02")
            || low.starts_with("0default")
            || low.starts_with("default/")
    };
    entries.sort_by(|a, b| {
        b.recommended
            .cmp(&a.recommended)
            .then_with(|| {
                is_primary_variant_rel(&b.rel_path).cmp(&is_primary_variant_rel(&a.rel_path))
            })
            .then_with(|| {
                (b.regions.chest_bones.len() >= 2).cmp(&(a.regions.chest_bones.len() >= 2))
            })
            .then_with(|| b.vertex_count.cmp(&a.vertex_count))
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });

    // Guarantee at least one non-excluded entry is recommended when any valid body candidate exists.
    if !entries.iter().any(|e| e.recommended) {
        if let Some(first_body) = entries
            .iter_mut()
            .find(|e| !is_non_body_buffer_name(&e.rel_path.to_ascii_lowercase()))
        {
            first_body.recommended = true;
        }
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
