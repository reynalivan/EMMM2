//! Pure-Rust parallel (`rayon`) hybrid bone-weight + Wendland C2 volumetric deformer,
//! smooth C1/C2 sternum/midline barrier, spatially-welded normal & TANGENT recomputation,
//! atomic write-once `.bodyshape.bak`, and revert across GIMI, SRMI, ZZMI, HIMI, and EFMI.

use super::bone_analyzer::{
    analyze_mesh_regions_with_strides, extract_embedded_blend, from_canonical,
    read_blend_weights_and_ids, to_canonical, MeshRegionAnalysis,
};
use super::detector::{
    backup_path_for, is_supported_game, is_z_up_game, scan_position_targets, IbIndexFormat,
};
use super::jiggle_weights::boost_chest_jiggle_blend_buffer_with_strides;
use super::{
    read_f32, smoothstep, wendland_c2, BodyShapeActiveState, BodyShapeApplyResult, BodyShapeParams,
    BodyShapePreviewMesh, BodyShapeRevertResult, BODY_SHAPE_BACKUP_SUFFIX,
    BODY_SHAPE_META_FILENAME, BODY_SHAPE_VARIANT_DIR, BODY_SHAPE_VARIANT_INI,
    DEFAULT_BODY_SHAPE_HOTKEY, POSITION_STRIDE,
};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::glossy_skin::variant_ini::{
    remove_resource_variant_sidecar, sanitize_variant_hotkey_with_default, variant_asset_filename,
    variant_asset_path, write_resource_variant_sidecar_ini, VariantSidecarSpec,
};
use crate::platform::fs::atomic_file::atomic_write as write_atomic;
use crate::shared::errors::AppError;
use base64::Engine;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;

/// Flat-topped C1 kernel (`1.0` for `r <= plateau`, smoothly decaying to `0.0` at `r = 1.0`).
/// Ensures outer clothing shells (blouses, jacket lapels, skirts, brooches) expand at least as
/// far as inner bone-weighted skin so skin never clips through garments.
#[inline]
fn plateau_kernel(r: f32, plateau: f32) -> f32 {
    if r >= 1.0 {
        return 0.0;
    }
    1.0 - smoothstep(plateau, 1.0, r)
}

/// C-infinity smooth asymptotic barrier that prevents a lateral vertex at distance `clearance`
/// from `spine_x` from ever crossing the midline (`0 <= result < clearance`).
#[inline]
fn soft_midline_clamp(raw_inward: f32, clearance: f32) -> f32 {
    if raw_inward <= 0.0 || clearance <= 0.0 {
        return 0.0;
    }
    (clearance * raw_inward) / (raw_inward + clearance)
}

#[inline]
fn bone_influence(
    blend_bytes: Option<&[u8]>,
    blend_stride: usize,
    v_idx: usize,
    bone_ids: &[i32],
) -> f32 {
    let Some(bd) = blend_bytes else {
        return 0.0;
    };
    if bone_ids.is_empty() || blend_stride == 0 {
        return 0.0;
    }
    let (ws, bs) = read_blend_weights_and_ids(bd, v_idx, blend_stride);
    let mut sum = 0.0_f32;
    for k in 0..4 {
        if ws[k] > 0.0 && bone_ids.contains(&bs[k]) {
            sum += ws[k];
        }
    }
    sum.clamp(0.0, 1.0)
}

/// Returns `(spatial_mask, bone_mask)` suppressing displacement on detected arm/hand/sleeve
/// and rear hair/cape/accessory bones across all four Body Shape regions.
#[inline]
fn exclusion_masks(
    blend_bytes: Option<&[u8]>,
    blend_stride: usize,
    v_idx: usize,
    arm_bones: &[i32],
    back_bones: &[i32],
) -> (f32, f32) {
    if blend_bytes.is_none() || (arm_bones.is_empty() && back_bones.is_empty()) {
        return (1.0, 1.0);
    }
    let excl_w = (bone_influence(blend_bytes, blend_stride, v_idx, arm_bones)
        + bone_influence(blend_bytes, blend_stride, v_idx, back_bones))
    .min(1.0);
    let spatial_mask = 1.0 - smoothstep(0.08, 0.35, excl_w);
    let bone_mask = 1.0 - smoothstep(0.55, 0.90, excl_w);
    (spatial_mask, bone_mask)
}

const PREVIEW_CACHE_CAPACITY: usize = 12;

type MeshCacheKey = (PathBuf, String, u64, u128, bool);

#[derive(Debug, Clone)]
struct CachedMeshSource {
    pos_bytes: Vec<u8>,
    pos_stride: usize,
    blend_bytes: Option<Vec<u8>>,
    blend_stride: usize,
    ib_slices: Vec<(Vec<u8>, Option<IbIndexFormat>)>,
    analysis: MeshRegionAnalysis,
}

/// Deformed primary body surface KD-tree used by Cross-Buffer `kiddo` Anti-Clip Conformance
/// so separate companion garments (EFMI `Component1/2_VB0`, GIMI/ZZMI `DressPosition.buf`)
/// stay cleanly outside expanded torso/bust/hip/thigh skin without clipping.
pub(crate) struct CrossBufferSkinSurface {
    tree: kiddo::ImmutableKdTree<f32, 3>,
    verts: Vec<SkinSurfaceVert>,
    trimesh: Option<parry3d::shape::TriMesh>,
    y_lo: f32,
    y_hi: f32,
    neck_fade_lo: f32,
    neck_fade_hi: f32,
    spine_x: f32,
}

struct SkinSurfaceVert {
    orig: [f32; 3],
    def: [f32; 3],
    norm: [f32; 3],
}

#[derive(Clone, Copy)]
struct ConformanceParams {
    max_def_dist: f32,
    max_orig_dist: f32,
    min_orig_signed: f32,
    gap_min: f32,
    gap_max: f32,
    dist_gate_lo: f32,
    dist_gate_hi: f32,
    max_push: f32,
}

const CROSS_BUFFER_CONFORMANCE: ConformanceParams = ConformanceParams {
    max_def_dist: 0.058,
    max_orig_dist: 0.052,
    min_orig_signed: -0.0025,
    gap_min: 0.003,
    gap_max: 0.014,
    dist_gate_lo: 0.026,
    dist_gate_hi: 0.056,
    max_push: 0.028,
};

const SAME_BUFFER_CONFORMANCE: ConformanceParams = ConformanceParams {
    max_def_dist: 0.055,
    max_orig_dist: 0.048,
    min_orig_signed: -0.002,
    gap_min: 0.0025,
    gap_max: 0.012,
    dist_gate_lo: 0.024,
    dist_gate_hi: 0.052,
    max_push: 0.022,
};

#[inline]
fn canonical_outward_normal(
    raw_native_norm: Option<[f32; 3]>,
    orig: [f32; 3],
    spine_x: f32,
    spine_z: f32,
    is_z_up: bool,
) -> [f32; 3] {
    if let Some(nn) = raw_native_norm {
        let cn = to_canonical(nn, is_z_up);
        let len = (cn[0] * cn[0] + cn[1] * cn[1] + cn[2] * cn[2]).sqrt();
        if len > 0.25 && len.is_finite() {
            return [cn[0] / len, cn[1] / len, cn[2] / len];
        }
    }
    let rx = orig[0] - spine_x;
    let rz = orig[2] - spine_z;
    let rl = rx.hypot(rz).max(1e-4);
    [rx / rl, 0.0, rz / rl]
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn compute_kiddo_conformance_target(
    orig: [f32; 3],
    def: [f32; 3],
    tree: &kiddo::ImmutableKdTree<f32, 3>,
    verts: &[SkinSurfaceVert],
    skin_trimesh: Option<&parry3d::shape::TriMesh>,
    spine_x: f32,
    extra_gate: f32,
    neck_guard: f32,
    bone_excl: f32,
    cfg: &ConformanceParams,
    is_z_up: bool,
) -> Option<[f32; 3]> {
    let nearest = tree.nearest_one::<kiddo::SquaredEuclidean>(&def);
    if nearest.distance > cfg.max_def_dist * cfg.max_def_dist {
        return None;
    }
    let s = &verts[nearest.item as usize];
    let o_dx = orig[0] - s.orig[0];
    let o_dy = orig[1] - s.orig[1];
    let o_dz = orig[2] - s.orig[2];
    let orig_dist = (o_dx * o_dx + o_dy * o_dy + o_dz * o_dz).sqrt();
    if orig_dist > cfg.max_orig_dist {
        return None;
    }
    let orig_signed = o_dx * s.norm[0] + o_dy * s.norm[1] + o_dz * s.norm[2];
    if orig_signed < cfg.min_orig_signed {
        return None;
    }

    // V5 `parry3d` Exact Surface Projection: when a deformed skin `TriMesh` is available,
    // project onto the exact continuous triangle surface & use its outward-oriented triangle
    // normal instead of a discrete nearest-vertex normal (`Skirk`, `Nicole`, `Yanagi`).
    let (surf_pt, push_norm, eff_dist) = if let Some(tm) = skin_trimesh {
        if let Some((cp, mut tn, td)) =
            crate::modules::library::application::mod_profile::mesh_topology::project_point_to_surface(tm, def)
        {
            if td <= cfg.max_def_dist {
                if tn[0] * s.norm[0] + tn[1] * s.norm[1] + tn[2] * s.norm[2] < 0.0 {
                    tn = [-tn[0], -tn[1], -tn[2]];
                }
                (cp, tn, td)
            } else {
                (s.def, s.norm, nearest.distance.sqrt())
            }
        } else {
            (s.def, s.norm, nearest.distance.sqrt())
        }
    } else {
        (s.def, s.norm, nearest.distance.sqrt())
    };

    let def_signed = (def[0] - surf_pt[0]) * push_norm[0]
        + (def[1] - surf_pt[1]) * push_norm[1]
        + (def[2] - surf_pt[2]) * push_norm[2];
    let desired_gap = orig_signed.clamp(cfg.gap_min, cfg.gap_max);
    if def_signed >= desired_gap {
        return None;
    }

    let dist_gate = 1.0 - smoothstep(cfg.dist_gate_lo, cfg.dist_gate_hi, eff_dist);
    let push = (desired_gap - def_signed).clamp(0.0, cfg.max_push)
        * extra_gate
        * dist_gate
        * neck_guard
        * bone_excl;
    if push <= 1e-5 {
        return None;
    }

    let mut nx = def[0] + push_norm[0] * push;
    let ny = def[1] + push_norm[1] * push;
    let nz = def[2] + push_norm[2] * push;
    let orig_side = orig[0] - spine_x;
    if orig_side < -0.002 && nx - spine_x > -0.0005 {
        nx = spine_x - 0.001;
    } else if orig_side > 0.002 && nx - spine_x < 0.0005 {
        nx = spine_x + 0.001;
    }
    Some(from_canonical([nx, ny, nz], is_z_up))
}

fn build_skin_subset_trimesh(
    vcount: usize,
    skin_vert_map: &[u32],
    skin_points: &[[f32; 3]],
    ib_slices: &[(Vec<u8>, Option<IbIndexFormat>)],
) -> Option<parry3d::shape::TriMesh> {
    const MAX_SKIN_TRIS: usize = 65_000;
    if skin_points.len() < 3 || ib_slices.is_empty() {
        return None;
    }
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let mut push_tri = |i0: usize, i1: usize, i2: usize| {
        if tris.len() >= MAX_SKIN_TRIS || i0 >= vcount || i1 >= vcount || i2 >= vcount {
            return;
        }
        let m0 = skin_vert_map[i0];
        let m1 = skin_vert_map[i1];
        let m2 = skin_vert_map[i2];
        if m0 != u32::MAX && m1 != u32::MAX && m2 != u32::MAX && m0 != m1 && m1 != m2 && m0 != m2 {
            tris.push([m0, m1, m2]);
        }
    };
    for (ib_bytes, explicit_fmt) in ib_slices {
        match resolve_ib_format(ib_bytes, vcount, *explicit_fmt) {
            Some(IbIndexFormat::U32) => {
                for tri in ib_bytes.as_chunks::<12>().0 {
                    let i0 = u32::from_le_bytes([tri[0], tri[1], tri[2], tri[3]]) as usize;
                    let i1 = u32::from_le_bytes([tri[4], tri[5], tri[6], tri[7]]) as usize;
                    let i2 = u32::from_le_bytes([tri[8], tri[9], tri[10], tri[11]]) as usize;
                    push_tri(i0, i1, i2);
                }
            }
            Some(IbIndexFormat::U16) => {
                for tri in ib_bytes.as_chunks::<6>().0 {
                    let i0 = u16::from_le_bytes([tri[0], tri[1]]) as usize;
                    let i1 = u16::from_le_bytes([tri[2], tri[3]]) as usize;
                    let i2 = u16::from_le_bytes([tri[4], tri[5]]) as usize;
                    push_tri(i0, i1, i2);
                }
            }
            None => {}
        }
    }
    crate::modules::library::application::mod_profile::mesh_topology::build_canonical_trimesh(
        skin_points,
        &tris,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_cross_buffer_skin_surface(
    orig_pos_bytes: &[u8],
    def_positions_f32: &[f32],
    def_normals_f32: &[f32],
    pos_stride: usize,
    valid_blend: Option<&[u8]>,
    blend_stride: usize,
    ib_slices: &[(Vec<u8>, Option<IbIndexFormat>)],
    analysis: &MeshRegionAnalysis,
    is_z_up: bool,
) -> Option<CrossBufferSkinSurface> {
    let vcount = if pos_stride >= 12 {
        (orig_pos_bytes.len() / pos_stride).min(def_positions_f32.len() / 3)
    } else {
        0
    };
    if vcount < 16 {
        return None;
    }
    let chest_y_avg = (analysis.chest_l[1] + analysis.chest_r[1]) * 0.5;
    let neck_fade_lo = chest_y_avg + analysis.height * 0.042;
    let neck_fade_hi = chest_y_avg + analysis.height * 0.078;
    let y_lo = analysis.thigh_y_min - analysis.height * 0.08;
    let y_hi = neck_fade_lo;
    let has_norm = def_normals_f32.len() >= vcount * 3;

    let mut points: Vec<[f32; 3]> = Vec::new();
    let mut verts: Vec<SkinSurfaceVert> = Vec::new();
    let mut skin_vert_map = vec![u32::MAX; vcount];

    for i in 0..vcount {
        let off = i * pos_stride;
        let orig_native = [
            read_f32(orig_pos_bytes, off),
            read_f32(orig_pos_bytes, off + 4),
            read_f32(orig_pos_bytes, off + 8),
        ];
        if !orig_native[0].is_finite() || !orig_native[1].is_finite() || !orig_native[2].is_finite()
        {
            continue;
        }
        let orig = to_canonical(orig_native, is_z_up);
        if orig[1] < y_lo || orig[1] > y_hi {
            continue;
        }
        let (_, bone_excl) = exclusion_masks(
            valid_blend,
            blend_stride,
            i,
            &analysis.arm_bones,
            &analysis.back_bones,
        );
        if bone_excl < 0.85 {
            continue;
        }
        let def_native = [
            def_positions_f32[i * 3],
            def_positions_f32[i * 3 + 1],
            def_positions_f32[i * 3 + 2],
        ];
        let def = to_canonical(def_native, is_z_up);
        let disp_sq =
            (def[0] - orig[0]).powi(2) + (def[1] - orig[1]).powi(2) + (def[2] - orig[2]).powi(2);
        if disp_sq < 0.0008 * 0.0008 {
            continue;
        }
        let raw_norm = has_norm.then(|| {
            [
                def_normals_f32[i * 3],
                def_normals_f32[i * 3 + 1],
                def_normals_f32[i * 3 + 2],
            ]
        });
        let norm =
            canonical_outward_normal(raw_norm, orig, analysis.spine_x, analysis.spine_z, is_z_up);
        skin_vert_map[i] = points.len() as u32;
        points.push(def);
        verts.push(SkinSurfaceVert { orig, def, norm });
    }

    if points.len() < 12 {
        return None;
    }
    let tree = kiddo::ImmutableKdTree::<f32, 3>::new_from_slice(&points);
    let trimesh = build_skin_subset_trimesh(vcount, &skin_vert_map, &points, ib_slices);
    Some(CrossBufferSkinSurface {
        tree,
        verts,
        trimesh,
        y_lo,
        y_hi,
        neck_fade_lo,
        neck_fade_hi,
        spine_x: analysis.spine_x,
    })
}

/// Conforms a separate companion outer-garment buffer (`Component1/2_VB0`, `DressPosition.buf`)
/// against the deformed primary torso skin KD-tree so expanded skin never clips through clothes,
/// while preserving A-pose arms/sleeves, head/hair, and non-position bytes verbatim.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_cross_buffer_kiddo_conformance(
    out_buf: &mut [u8],
    positions_f32: &mut [f32],
    normals_f32: &mut [f32],
    orig_pos_bytes: &[u8],
    pos_stride: usize,
    valid_blend: Option<&[u8]>,
    blend_stride: usize,
    ib_slices: &[(Vec<u8>, Option<IbIndexFormat>)],
    analysis: &MeshRegionAnalysis,
    primary_surface: &CrossBufferSkinSurface,
    recompute_normals: bool,
    is_z_up: bool,
) -> usize {
    let vcount = if pos_stride >= 12 {
        (orig_pos_bytes.len() / pos_stride).min(positions_f32.len() / 3)
    } else {
        0
    };
    if vcount < 8 {
        return 0;
    }
    let updates: Vec<Option<[f32; 3]>> = (0..vcount)
        .into_par_iter()
        .map(|i| {
            let off = i * pos_stride;
            let orig_native = [
                read_f32(orig_pos_bytes, off),
                read_f32(orig_pos_bytes, off + 4),
                read_f32(orig_pos_bytes, off + 8),
            ];
            if !orig_native[0].is_finite()
                || !orig_native[1].is_finite()
                || !orig_native[2].is_finite()
            {
                return None;
            }
            let orig = to_canonical(orig_native, is_z_up);
            if orig[1] < primary_surface.y_lo || orig[1] > primary_surface.y_hi {
                return None;
            }
            let neck_guard = 1.0
                - smoothstep(
                    primary_surface.neck_fade_lo,
                    primary_surface.neck_fade_hi,
                    orig[1],
                );
            if neck_guard <= 1e-4 {
                return None;
            }
            let (spatial_excl, bone_excl) = exclusion_masks(
                valid_blend,
                blend_stride,
                i,
                &analysis.arm_bones,
                &analysis.back_bones,
            );
            if bone_excl < 0.85 || spatial_excl < 0.85 {
                return None;
            }

            let def = to_canonical(
                [
                    positions_f32[i * 3],
                    positions_f32[i * 3 + 1],
                    positions_f32[i * 3 + 2],
                ],
                is_z_up,
            );
            compute_kiddo_conformance_target(
                orig,
                def,
                &primary_surface.tree,
                &primary_surface.verts,
                primary_surface.trimesh.as_ref(),
                primary_surface.spine_x,
                1.0,
                neck_guard,
                bone_excl,
                &CROSS_BUFFER_CONFORMANCE,
                is_z_up,
            )
        })
        .collect();

    let mut pushed = 0_usize;
    let mut displaced_pairs = Vec::with_capacity(vcount);
    for (i, upd) in updates.into_iter().enumerate() {
        let p = i * 3;
        if let Some(next_pos) = upd {
            positions_f32[p] = next_pos[0];
            positions_f32[p + 1] = next_pos[1];
            positions_f32[p + 2] = next_pos[2];
            let off = i * pos_stride;
            out_buf[off..off + 4].copy_from_slice(&next_pos[0].to_le_bytes());
            out_buf[off + 4..off + 8].copy_from_slice(&next_pos[1].to_le_bytes());
            out_buf[off + 8..off + 12].copy_from_slice(&next_pos[2].to_le_bytes());
            displaced_pairs.push((next_pos, 0.65_f32));
            pushed += 1;
        } else {
            displaced_pairs.push((
                [positions_f32[p], positions_f32[p + 1], positions_f32[p + 2]],
                0.0_f32,
            ));
        }
    }

    let has_float_normals = pos_stride >= POSITION_STRIDE;
    if pushed > 0 && recompute_normals && !ib_slices.is_empty() {
        let _ = recompute_welded_normals(
            vcount,
            &displaced_pairs,
            ib_slices,
            normals_f32,
            has_float_normals,
        );
        if has_float_normals {
            for (i, &(_, w)) in displaced_pairs.iter().enumerate() {
                if w > 0.0 {
                    let off = i * pos_stride;
                    let p = i * 3;
                    out_buf[off + 12..off + 16].copy_from_slice(&normals_f32[p].to_le_bytes());
                    out_buf[off + 16..off + 20].copy_from_slice(&normals_f32[p + 1].to_le_bytes());
                    out_buf[off + 20..off + 24].copy_from_slice(&normals_f32[p + 2].to_le_bytes());
                }
            }
        }
    }
    pushed
}

struct BoundedPreviewCache {
    entries: VecDeque<(MeshCacheKey, CachedMeshSource)>,
}

impl BoundedPreviewCache {
    fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(PREVIEW_CACHE_CAPACITY),
        }
    }

    fn get(&mut self, key: &MeshCacheKey) -> Option<CachedMeshSource> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        let value = entry.1.clone();
        self.entries.push_back(entry);
        Some(value)
    }

    fn insert(&mut self, key: MeshCacheKey, value: CachedMeshSource) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        } else if self.entries.len() >= PREVIEW_CACHE_CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back((key, value));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

fn preview_cache() -> &'static Mutex<BoundedPreviewCache> {
    static CACHE: OnceLock<Mutex<BoundedPreviewCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedPreviewCache::new()))
}

fn file_stamp(path: &Path) -> (u64, u128) {
    match fs::metadata(path) {
        Ok(m) => (
            m.len(),
            m.modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        ),
        Err(_) => (0, 0),
    }
}

pub(crate) fn invalidate_preview_cache_only() {
    if let Ok(mut guard) = preview_cache().lock() {
        guard.clear();
    }
}

fn invalidate_preview_cache(mod_root: Option<&Path>) {
    crate::modules::library::application::mod_profile::invalidate_mod_caches(mod_root);
}

/// Phase 2 `kiddo::ImmutableKdTree` anti-clip conformance pass: builds a 3D KD-Tree over
/// expanded core skin vertices (primary body bone weight >= 0.72) and smoothly pushes only
/// nearby outer-garment vertices (originally outside skin within 4.5cm, weighted to cloth/spine
/// bones < 0.55) along the skin outward normal so cloth maintains its original clearance.
#[allow(clippy::too_many_arguments)]
fn apply_kiddo_cloth_conformance(
    displaced: &mut [([f32; 3], f32)],
    pos_bytes: &[u8],
    pos_stride: usize,
    valid_blend: Option<&[u8]>,
    blend_stride: usize,
    ib_slices: &[(Vec<u8>, Option<IbIndexFormat>)],
    has_float_normals: bool,
    analysis: &MeshRegionAnalysis,
    neck_fade_lo: f32,
    neck_fade_hi: f32,
    is_z_up: bool,
) {
    let vcount = displaced.len();
    if vcount < 16 {
        return;
    }
    let y_lo = analysis.thigh_y_min - analysis.height * 0.06;
    let y_hi = neck_fade_lo;
    let mut primary_bones: Vec<i32> = Vec::new();
    primary_bones.extend_from_slice(&analysis.info.chest_bones);
    primary_bones.extend_from_slice(&analysis.info.hips_bones);
    primary_bones.extend_from_slice(&analysis.info.thigh_bones);
    if primary_bones.is_empty() {
        return;
    }

    let mut skin_points: Vec<[f32; 3]> = Vec::new();
    let mut skin_meta: Vec<SkinSurfaceVert> = Vec::new();
    let mut skin_vert_map = vec![u32::MAX; vcount];

    for (i, &(def_native, disp_w)) in displaced.iter().enumerate() {
        if disp_w < 0.08 {
            continue;
        }
        let off = i * pos_stride;
        let orig_native = [
            read_f32(pos_bytes, off),
            read_f32(pos_bytes, off + 4),
            read_f32(pos_bytes, off + 8),
        ];
        if !orig_native[0].is_finite() || !orig_native[1].is_finite() || !orig_native[2].is_finite()
        {
            continue;
        }
        let orig = to_canonical(orig_native, is_z_up);
        if orig[1] < y_lo || orig[1] > y_hi {
            continue;
        }
        let (_, bone_excl) = exclusion_masks(
            valid_blend,
            blend_stride,
            i,
            &analysis.arm_bones,
            &analysis.back_bones,
        );
        if bone_excl < 0.9 {
            continue;
        }
        let primary_bw = bone_influence(valid_blend, blend_stride, i, &primary_bones);
        if primary_bw < 0.72 {
            continue;
        }
        let def = to_canonical(def_native, is_z_up);
        let raw_norm = has_float_normals.then(|| {
            [
                read_f32(pos_bytes, off + 12),
                read_f32(pos_bytes, off + 16),
                read_f32(pos_bytes, off + 20),
            ]
        });
        let norm =
            canonical_outward_normal(raw_norm, orig, analysis.spine_x, analysis.spine_z, is_z_up);
        skin_vert_map[i] = skin_points.len() as u32;
        skin_points.push(def);
        skin_meta.push(SkinSurfaceVert { orig, def, norm });
    }

    if skin_points.len() < 12 {
        return;
    }
    let tree: kiddo::ImmutableKdTree<f32, 3> = kiddo::ImmutableKdTree::new_from_slice(&skin_points);
    let skin_trimesh = build_skin_subset_trimesh(vcount, &skin_vert_map, &skin_points, ib_slices);

    let updates: Vec<Option<([f32; 3], f32)>> = (0..vcount)
        .into_par_iter()
        .map(|i| {
            let off = i * pos_stride;
            let orig_native = [
                read_f32(pos_bytes, off),
                read_f32(pos_bytes, off + 4),
                read_f32(pos_bytes, off + 8),
            ];
            if !orig_native[0].is_finite()
                || !orig_native[1].is_finite()
                || !orig_native[2].is_finite()
            {
                return None;
            }
            let orig = to_canonical(orig_native, is_z_up);
            if orig[1] < y_lo || orig[1] > y_hi {
                return None;
            }
            let neck_guard = 1.0 - smoothstep(neck_fade_lo, neck_fade_hi, orig[1]);
            if neck_guard <= 1e-4 {
                return None;
            }
            let (spatial_excl, bone_excl) = exclusion_masks(
                valid_blend,
                blend_stride,
                i,
                &analysis.arm_bones,
                &analysis.back_bones,
            );
            if bone_excl < 0.85 || spatial_excl < 0.85 {
                return None;
            }
            let primary_bw = bone_influence(valid_blend, blend_stride, i, &primary_bones);
            if primary_bw >= 0.55 {
                return None;
            }

            let (def_native, disp_w) = displaced[i];
            let def = to_canonical(def_native, is_z_up);
            let cloth_gate = 1.0 - smoothstep(0.35, 0.55, primary_bw);
            let next = compute_kiddo_conformance_target(
                orig,
                def,
                &tree,
                &skin_meta,
                skin_trimesh.as_ref(),
                analysis.spine_x,
                cloth_gate,
                neck_guard,
                bone_excl,
                &SAME_BUFFER_CONFORMANCE,
                is_z_up,
            )?;
            Some((next, disp_w.max(0.25)))
        })
        .collect();

    for (i, upd) in updates.into_iter().enumerate() {
        if let Some(next) = upd {
            displaced[i] = next;
        }
    }
}

/// Convenience wrapper for standard stride-40 `Position.buf` + stride-32 `Blend.buf`.
#[cfg(test)]
pub(crate) fn deform_position_buffer(
    pos_bytes: &[u8],
    blend_bytes: Option<&[u8]>,
    ib_slices: &[Vec<u8>],
    params: &BodyShapeParams,
    analysis: &MeshRegionAnalysis,
    is_z_up: bool,
) -> (Vec<u8>, Vec<f32>, Vec<f32>) {
    let tagged: Vec<(Vec<u8>, Option<IbIndexFormat>)> =
        ib_slices.iter().map(|b| (b.clone(), None)).collect();
    deform_position_buffer_with_strides(
        pos_bytes,
        POSITION_STRIDE,
        blend_bytes,
        super::BLEND_STRIDE,
        &tagged,
        params,
        analysis,
        is_z_up,
    )
}

/// Deforms stride-40 (GIMI/SRMI/ZZMI/HIMI) or stride-16 (EFMI) position buffers in parallel,
/// returning `(out_buf, positions_f32, normals_f32)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn deform_position_buffer_with_strides(
    pos_bytes: &[u8],
    pos_stride: usize,
    blend_bytes: Option<&[u8]>,
    blend_stride: usize,
    ib_slices: &[(Vec<u8>, Option<IbIndexFormat>)],
    params: &BodyShapeParams,
    analysis: &MeshRegionAnalysis,
    is_z_up: bool,
) -> (Vec<u8>, Vec<f32>, Vec<f32>) {
    let clamped = params.clamped();
    let vcount = if pos_stride >= 12 {
        pos_bytes.len() / pos_stride
    } else {
        0
    };
    let valid_blend = blend_bytes.filter(|b| blend_stride > 0 && b.len() == vcount * blend_stride);
    let has_float_normals = pos_stride >= POSITION_STRIDE;

    let chest_mult = clamped.effective_chest_multiplier() as f32;
    let raw_chest_s = (clamped.chest as f32 / 100.0) * chest_mult;
    let chest_s = if raw_chest_s > 0.0 {
        raw_chest_s * analysis.bust_damping.clamp(0.50, 1.0)
    } else {
        raw_chest_s
    };
    let waist_s = clamped.waist_belly as f32 / 100.0;
    let raw_hips_s = clamped.hips as f32 / 100.0;
    let hips_s = if raw_hips_s > 0.0 {
        raw_hips_s * analysis.hip_damping.clamp(0.50, 1.0)
    } else {
        raw_hips_s
    };
    let raw_thigh_s = clamped.thighs as f32 / 100.0;
    let thigh_s = if raw_thigh_s > 0.0 {
        raw_thigh_s * analysis.hip_damping.clamp(0.50, 1.0)
    } else {
        raw_thigh_s
    };
    let use_conform = clamped.anti_clip_conform;

    let chest_l_id = analysis.info.chest_bones.first().copied();
    let chest_r_id = analysis.info.chest_bones.get(1).copied();
    let fallback_tl: Vec<i32> = analysis
        .info
        .thigh_bones
        .first()
        .copied()
        .into_iter()
        .collect();
    let fallback_tr: Vec<i32> = analysis
        .info
        .thigh_bones
        .get(1)
        .copied()
        .into_iter()
        .collect();
    let thigh_l_ids: &[i32] = if !analysis.thigh_l_bones.is_empty() {
        &analysis.thigh_l_bones
    } else {
        &fallback_tl
    };
    let thigh_r_ids: &[i32] = if !analysis.thigh_r_bones.is_empty() {
        &analysis.thigh_r_bones
    } else {
        &fallback_tr
    };

    let chest_y_avg = (analysis.chest_l[1] + analysis.chest_r[1]) * 0.5;
    let torso_span = (chest_y_avg - analysis.hips_y).max(analysis.height * 0.12);
    let waist_band_half = (torso_span * 0.54).max(0.085);
    // Broad gentle downward hip bell blends smoothly into mid-thighs (prevents stocking/garter overhang shelves).
    let hips_band_half = (analysis.height * 0.25).max(0.32);
    let thigh_r_rad = (analysis.height * 0.145).clamp(0.16, 0.25);
    let thigh_sep = (analysis.thigh_r[0] - analysis.thigh_l[0]).abs();
    let chest_rad = analysis.chest_radius;
    // Universal collarbone/neck ceiling: strictly freezes hair crowns (chibi Aino), chin-length hair bobs
    // (ZZMI Caesar), forehead bangs (EFMI Leavatain/Estella/Ember), and faces across all rigs.
    let neck_fade_lo = chest_y_avg + analysis.height * 0.042;
    let neck_fade_hi = chest_y_avg + analysis.height * 0.078;

    // Parallel per-vertex displacement (computed in canonical Y-Up space, written back in native axes).
    let displaced: Vec<([f32; 3], f32)> = (0..vcount)
        .into_par_iter()
        .map(|i| {
            let off = i * pos_stride;
            let native = [
                read_f32(pos_bytes, off),
                read_f32(pos_bytes, off + 4),
                read_f32(pos_bytes, off + 8),
            ];
            if clamped.is_neutral()
                || !native[0].is_finite()
                || !native[1].is_finite()
                || !native[2].is_finite()
            {
                return (native, 0.0_f32);
            }
            let orig = to_canonical(native, is_z_up);
            let neck_guard = 1.0 - smoothstep(neck_fade_lo, neck_fade_hi, orig[1]);
            if neck_guard <= 1e-4 {
                return (native, 0.0_f32);
            }

            let mut dx = 0.0_f32;
            let mut dy = 0.0_f32;
            let mut dz = 0.0_f32;
            let mut disp_weight = 0.0_f32;
            let (spatial_excl_mask, bone_excl_mask) = exclusion_masks(
                valid_blend,
                blend_stride,
                i,
                &analysis.arm_bones,
                &analysis.back_bones,
            );

            // 1. Chest / Bust (Smooth C1/C2 ellipsoidal expansion + Sternum Midline Barrier + concentric anti-clip).
            if chest_s.abs() > 1e-4 && (analysis.has_upper_torso || chest_l_id.is_some()) {
                let rel_x = orig[0] - analysis.spine_x;
                let is_left = rel_x <= 0.0;
                let center = if is_left {
                    analysis.chest_l
                } else {
                    analysis.chest_r
                };
                let side_bone = if is_left { chest_l_id } else { chest_r_id };
                let other_bone = if is_left { chest_r_id } else { chest_l_id };
                let chest_sep = (analysis.chest_r[0] - analysis.chest_l[0]).abs();
                let vx = orig[0] - center[0];
                let vy = orig[1] - center[1];
                let vz = orig[2] - center[2];
                let conform_expand = if use_conform { 1.28_f32 } else { 1.0_f32 };
                let rx_rad = (chest_rad * 1.12 * conform_expand).max(0.075);
                // Asymmetric vertical radius stops crisply at the inframammary crease (`vy < 0`)
                // so bare stomach/ribcage skin beneath the bra NEVER bulges into a double-underboob shelf.
                let ry_rad = if vy < 0.0 {
                    (chest_rad * 0.94).max(0.066)
                } else {
                    (chest_rad * 1.25 * conform_expand).max(0.085)
                };
                let rz_rad = (chest_rad * 1.42 * conform_expand).max(0.098);
                let ellip_r =
                    ((vx / rx_rad).powi(2) + (vy / ry_rad).powi(2) + (vz / rz_rad).powi(2)).sqrt();
                // Blend flat-topped `plateau_kernel` across the bust dome (`vy > -0.74*chest_rad && vz > -0.025`)
                // so outer blouses/jacket lapels/corsets match >=1.0x skin expansion without bulging the lower ribcage!
                let spatial = if use_conform {
                    let dome_t = smoothstep(-chest_rad * 0.74, -chest_rad * 0.28, vy)
                        * smoothstep(-0.025, 0.012, vz);
                    wendland_c2(ellip_r) * (1.0 - dome_t) + plateau_kernel(ellip_r, 0.56) * dome_t
                } else {
                    wendland_c2(ellip_r)
                };

                // Smoothly include blended weight from opposite chest bone near sternum to eliminate midline crease,
                // and taper bone_w smoothly below the inframammary crease so bare skin never outruns lower jacket/corset hems.
                let side_bw = side_bone
                    .map(|bid| bone_influence(valid_blend, blend_stride, i, &[bid]))
                    .unwrap_or(0.0);
                let other_bw = other_bone
                    .map(|bid| bone_influence(valid_blend, blend_stride, i, &[bid]))
                    .unwrap_or(0.0);
                let midline_blend = 1.0 - smoothstep(0.0, 0.022, rel_x.abs());
                let bone_v_env = if vy < 0.0 {
                    1.0 - smoothstep(ry_rad * 0.68, ry_rad * 1.18, -vy)
                } else {
                    1.0
                };
                let bone_w = ((side_bw + other_bw * 0.5 * midline_blend).min(1.0)) * bone_v_env;

                // Guard against pulling rear back/hair or lateral/forward arm & hand vertices.
                let front_guard =
                    smoothstep(analysis.spine_z + 0.005, analysis.spine_z + 0.042, orig[2]);
                let chest_arm_in = (chest_sep * 0.5 + analysis.height * 0.016).clamp(0.080, 0.138);
                let chest_arm_out = chest_arm_in + (analysis.height * 0.020).clamp(0.030, 0.046);
                let chest_arm_guard = 1.0 - smoothstep(chest_arm_in, chest_arm_out, rel_x.abs());
                let spatial_w = spatial * front_guard * chest_arm_guard * spatial_excl_mask;
                let w = if side_bone.is_some() && valid_blend.is_some() {
                    let base = if use_conform {
                        bone_w.max((spatial_w * 1.08).min(1.0))
                    } else {
                        bone_w
                    };
                    base * bone_excl_mask
                } else if use_conform {
                    // Hybrid bone-exclusion + spatial fallback for bone-less chest rigs & outer jackets.
                    (spatial_w * 1.18).min(1.0) * bone_excl_mask
                } else {
                    spatial_w * bone_excl_mask
                };
                if w > 1e-4 {
                    let w_smooth = w * (0.65 + 0.35 * w * (3.0 - 2.0 * w));
                    let eff_s = chest_s.signum() * chest_s.abs().powf(0.92);
                    let scale = eff_s * 1.10 * w_smooth;
                    let side_sign = if is_left { -1.0_f32 } else { 1.0_f32 };
                    let chest_pos = chest_s.max(0.0);

                    // C1 smooth teardrop vertical profile (no slope kink at vy == 0).
                    let upper_t = smoothstep(-ry_rad * 0.35, ry_rad * 0.35, vy);
                    let y_radial_factor = 0.94 * (1.0 - upper_t) + 0.42 * upper_t;
                    let gravity_droop = chest_pos.powf(1.12) * 0.018 * w_smooth;

                    // C1 smooth inner/outer horizontal shaping (wider sternum_guard protects medallions, brooches, ID badges).
                    let vx_norm = (vx * side_sign) / rx_rad;
                    let inner_t = smoothstep(0.0, 0.55, -vx_norm);
                    let outer_t = smoothstep(0.0, 0.55, vx_norm);
                    let sternum_guard = smoothstep(0.015, 0.042, rel_x.abs());
                    let cleavage_term =
                        (-side_sign * chest_pos.powf(0.88) * 0.005 * inner_t * sternum_guard
                            + side_sign * eff_s * 0.005 * outer_t)
                            * w_smooth;

                    // C-infinity Sternum Midline Barrier: never allows left/right breasts to cross X = spine_x.
                    let mut raw_dx = vx * scale * 0.70 + cleavage_term;
                    let moving_inward = (is_left && raw_dx > 0.0) || (!is_left && raw_dx < 0.0);
                    if moving_inward {
                        let clearance = (rel_x.abs() - 0.0015).max(0.0);
                        let safe_mag = soft_midline_clamp(raw_dx.abs(), clearance);
                        raw_dx = if is_left { safe_mag } else { -safe_mag };
                    }

                    // Concentric outer-garment clearance: front blouses/jacket lapels/sternum brooches
                    // strictly within the bust dome (`vy > -0.50 * chest_rad && vz > -0.005`) get gentle forward clearance
                    // without ever bulging bare ribcage skin below the inframammary fold.
                    let bust_dome_gate = smoothstep(-chest_rad * 0.62, -chest_rad * 0.25, vy)
                        * smoothstep(-0.012, 0.012, vz);
                    let cloth_clearance =
                        if use_conform && chest_pos > 0.0 && bone_w < 0.75 && bust_dome_gate > 1e-4
                        {
                            (1.0 - bone_w)
                                * spatial_w
                                * bust_dome_gate
                                * chest_pos.min(1.2)
                                * 0.010
                                * bone_excl_mask
                        } else {
                            0.0
                        };

                    dx += raw_dx;
                    dy += vy * scale * y_radial_factor - gravity_droop;
                    dz += (vz * scale * 1.02) + eff_s * 0.080 * w_smooth + cloth_clearance;
                    disp_weight = disp_weight.max(w_smooth);
                }
            }

            // 2. Waist / Belly (C1 smooth cylindrical X/Z radial morph + arm/back guards).
            if waist_s.abs() > 1e-4 {
                let dy_w = (orig[1] - analysis.waist_y).abs();
                let vband = wendland_c2(dy_w / waist_band_half);
                let rx = orig[0] - analysis.spine_x;
                let rz = orig[2] - analysis.spine_z;
                let r_horiz = rx.hypot(rz);
                let waist_arm_in = (analysis.height * 0.090).clamp(0.11, 0.18);
                let waist_arm_out = waist_arm_in + (analysis.height * 0.042).clamp(0.055, 0.09);
                let arm_guard = 1.0 - smoothstep(waist_arm_in, waist_arm_out, rx.abs());
                let back_guard = smoothstep(
                    analysis.spine_z - analysis.height * 0.095,
                    analysis.spine_z - analysis.height * 0.045,
                    orig[2],
                );
                let spatial_w = vband * arm_guard * back_guard * spatial_excl_mask;
                let w = if !analysis.info.waist_bones.is_empty() && valid_blend.is_some() {
                    let bw =
                        bone_influence(valid_blend, blend_stride, i, &analysis.info.waist_bones)
                            * vband;
                    let base = if use_conform {
                        bw.max(spatial_w * 0.75 * vband)
                    } else {
                        bw
                    };
                    (base * bone_excl_mask).clamp(0.0, 1.0)
                } else {
                    spatial_w.clamp(0.0, 1.0)
                };
                if w > 1e-4 && r_horiz > 1e-4 {
                    let radial = waist_s * 0.78 * w;
                    dx += rx * radial * 0.90;
                    // C1 smooth transition across rz == 0 (no side-seam cliff on belly expand).
                    let front_t = smoothstep(-0.025, 0.025, rz);
                    let pos_belly = waist_s.max(0.0);
                    let z_mult = if waist_s > 0.0 {
                        0.90 + 0.45 * front_t
                    } else {
                        0.90
                    };
                    let belly_fwd = pos_belly * 0.048 * w * front_t;
                    dz += rz * radial * z_mult + belly_fwd;
                    disp_weight = disp_weight.max(w);
                }
            }

            // 3. Hips / Glutes (Asymmetric C1 bell: stops cleanly below chest/waist upward, broad downward into thighs).
            if hips_s.abs() > 1e-4 {
                let dy_signed = orig[1] - analysis.hips_y;
                let up_band = (analysis.waist_y - analysis.hips_y)
                    .max(analysis.height * 0.115)
                    .min(hips_band_half);
                let band_half = if dy_signed > 0.0 {
                    up_band
                } else {
                    hips_band_half
                };
                let r_h = (dy_signed.abs() / band_half).min(1.0);
                // Broad C1 bell `(1 - r^2)^2` with hard upper waist cutoff so `hips=[0]` never bleeds upward.
                let waist_cap = 1.0
                    - smoothstep(
                        analysis.waist_y,
                        analysis.waist_y + analysis.height * 0.055,
                        orig[1],
                    );
                let vband = (1.0 - r_h * r_h).powi(2) * waist_cap;
                let rx = orig[0] - analysis.hips_center[0];
                let rz = orig[2] - analysis.hips_center[2];
                let back_guard = smoothstep(
                    analysis.spine_z - analysis.height * 0.19,
                    analysis.spine_z - analysis.height * 0.11,
                    orig[2],
                );
                let hip_arm_in = if use_conform {
                    (analysis.height * 0.19).clamp(0.22, 0.34)
                } else {
                    (analysis.height * 0.155).clamp(0.18, 0.28)
                };
                let hip_arm_out = hip_arm_in + (analysis.height * 0.055).clamp(0.075, 0.12);
                let arm_guard = 1.0 - smoothstep(hip_arm_in, hip_arm_out, rx.abs());
                let spatial_w = vband * back_guard * arm_guard * spatial_excl_mask;
                let bw = if !analysis.info.hips_bones.is_empty() && valid_blend.is_some() {
                    bone_influence(valid_blend, blend_stride, i, &analysis.info.hips_bones)
                } else {
                    0.0
                };
                let tw = if !analysis.info.thigh_bones.is_empty() && valid_blend.is_some() {
                    bone_influence(valid_blend, blend_stride, i, &analysis.info.thigh_bones)
                } else {
                    0.0
                };
                // Continuous pelvis-to-femur union (`bw + tw`) eliminates the 35% step cliff right at the stocking/garter line!
                let body_bw = (bw + tw).min(1.0);
                let w = if !analysis.info.hips_bones.is_empty() && valid_blend.is_some() {
                    let combined = body_bw * vband;
                    let base = if use_conform {
                        combined.max(spatial_w)
                    } else {
                        combined
                    };
                    (base * bone_excl_mask).clamp(0.0, 1.0)
                } else {
                    (spatial_w * bone_excl_mask).clamp(0.0, 1.0)
                };
                if w > 1e-4 {
                    // Unified smooth radial curve for skin, garters, belts, and outer cloth (eliminates
                    // hard discontinuity spikes where accessory/garter bones meet pelvis/thigh bones).
                    let scale = hips_s * 0.50 * w;
                    let rx_eff = rx / (1.0 + (rx.abs() / (analysis.height * 0.18)).powi(2) * 0.22);
                    dx += rx_eff * scale * 1.02;
                    // C1 smooth transition across rz == 0 (no side-seam cliff on glute expand).
                    let back_t = smoothstep(0.03, -0.03, rz);
                    let z_mult = 0.42 + 0.78 * back_t;
                    let glute_back = -hips_s * 0.042 * w * back_t;
                    dz += rz * scale * z_mult + glute_back;
                    // Gentle concentric radial clearance strictly on outer loose skirts/coats (`r_len > 0.11m`,
                    // never on tight garters/stocking rims sitting directly on skin).
                    let cloth_t = if use_conform && hips_s > 0.0 {
                        1.0 - smoothstep(0.15, 0.65, body_bw)
                    } else {
                        0.0
                    };
                    if cloth_t > 1e-4
                        && !analysis.info.hips_bones.is_empty()
                        && valid_blend.is_some()
                    {
                        let r_len = rx.hypot(rz);
                        let outer_gate = smoothstep(0.10, 0.16, r_len);
                        if outer_gate > 1e-4 {
                            let boost = cloth_t
                                * outer_gate
                                * spatial_w
                                * hips_s.min(1.2)
                                * 0.0045
                                * bone_excl_mask;
                            dx += (rx / r_len) * boost;
                            dz += (rz / r_len) * boost;
                        }
                    }
                    disp_weight = disp_weight.max(w);
                }
            }

            // 4. Thighs (Full two-bone femur expansion merging seamlessly into hips & knees — zero stocking-cuff shelf).
            if thigh_s.abs() > 1e-4 {
                let rel_x = orig[0] - analysis.spine_x;
                let is_left = rel_x <= 0.0;
                let center = if is_left {
                    analysis.thigh_l
                } else {
                    analysis.thigh_r
                };
                let side_bones = if is_left { thigh_l_ids } else { thigh_r_ids };
                // Extend lower thigh taper smoothly toward the knee so thigh-high stocking cuffs
                // sitting right at the upper-femur bone boundary (`thigh_y_min`) never form a step shelf.
                let y_lo = (analysis.thigh_y_min - analysis.height * 0.085)
                    .max(analysis.y_min + analysis.height * 0.22);
                let y_hi = analysis.thigh_y_max.max(analysis.hips_y + 0.08);
                let y_span = (y_hi - y_lo).max(0.28);
                let y_t = ((orig[1] - y_lo) / y_span).clamp(0.0, 1.0);
                // Smooth C1 taper from knee up into hips (partition-of-unity overlap prevents double-stacking/creases).
                let v_taper =
                    smoothstep(0.0, 0.40, y_t) * (1.0 - smoothstep(0.64, 0.98, y_t) * 0.54);
                let rx = orig[0] - center[0];
                let rz = orig[2] - center[2];
                let r_cyl = rx.hypot(rz);
                let conform_r = if use_conform {
                    thigh_r_rad * 1.45
                } else {
                    thigh_r_rad
                };
                let spatial = if use_conform {
                    plateau_kernel(r_cyl / conform_r, 0.45) * v_taper
                } else {
                    wendland_c2(r_cyl / conform_r) * v_taper
                };
                let thigh_arm_in = if use_conform {
                    (thigh_sep * 0.5 + analysis.height * 0.12).clamp(0.20, 0.30)
                } else {
                    (thigh_sep * 0.5 + analysis.height * 0.085).clamp(0.16, 0.25)
                };
                let thigh_arm_out = thigh_arm_in + (analysis.height * 0.045).clamp(0.06, 0.095);
                let thigh_arm_guard = 1.0 - smoothstep(thigh_arm_in, thigh_arm_out, rel_x.abs());
                let thigh_back_guard = smoothstep(
                    analysis.spine_z - analysis.height * 0.19,
                    analysis.spine_z - analysis.height * 0.10,
                    orig[2],
                );
                let spatial_w = spatial * thigh_arm_guard * thigh_back_guard * spatial_excl_mask;
                let bone_w = if !side_bones.is_empty() {
                    bone_influence(valid_blend, blend_stride, i, side_bones)
                } else {
                    0.0
                };
                let w = if !side_bones.is_empty() && valid_blend.is_some() {
                    let base = if use_conform {
                        (bone_w * v_taper).max(spatial_w)
                    } else {
                        bone_w * v_taper
                    };
                    base * bone_excl_mask
                } else {
                    spatial_w * bone_excl_mask
                };
                if w > 1e-4 {
                    let midline_dist = rel_x.abs();
                    let inner_guard = smoothstep(0.008, 0.032, midline_dist);
                    let side_sign = if is_left { -1.0_f32 } else { 1.0_f32 };
                    let inner_t = smoothstep(0.0, 0.03, -(rx * side_sign));
                    let x_mult = 0.95 * (1.0 - inner_t) + (0.45 * inner_guard) * inner_t;
                    let scale = thigh_s * 0.78 * w;
                    dx += rx * scale * x_mult;
                    dz += rz * scale * 0.95;
                    // Gentle outer-holster/skirt clearance strictly for loose accessories outside the leg surface
                    // (`r_cyl > 0.095m` & upper-thigh `y_t > 0.35`, preventing spikes on garters & stocking rims).
                    let thigh_cloth_t = if use_conform
                        && !side_bones.is_empty()
                        && valid_blend.is_some()
                        && thigh_s > 0.0
                    {
                        (1.0 - smoothstep(0.15, 0.65, bone_w))
                            * smoothstep(0.32, 0.55, y_t)
                            * smoothstep(0.09, 0.14, r_cyl)
                    } else {
                        0.0
                    };
                    if thigh_cloth_t > 1e-4 && r_cyl > 0.025 {
                        let boost =
                            thigh_cloth_t * spatial_w * thigh_s.min(1.2) * 0.0045 * bone_excl_mask;
                        dx += (rx / r_cyl) * boost * x_mult;
                        dz += (rz / r_cyl) * boost;
                    }
                    disp_weight = disp_weight.max(w);
                }
            }

            // Apply universal head/neck zero-displacement ceiling across all regions.
            dx *= neck_guard;
            dy *= neck_guard;
            dz *= neck_guard;
            disp_weight *= neck_guard;

            // Final global midline guard: combined region displacements cannot cross X = spine_x.
            let orig_side = orig[0] - analysis.spine_x;
            if orig_side < -0.002 && orig_side + dx > -0.0005 {
                let clearance = (-orig_side - 0.001).max(0.0);
                dx = soft_midline_clamp(dx, clearance);
            } else if orig_side > 0.002 && orig_side + dx < 0.0005 {
                let clearance = (orig_side - 0.001).max(0.0);
                dx = -soft_midline_clamp(-dx, clearance);
            }

            (
                from_canonical([orig[0] + dx, orig[1] + dy, orig[2] + dz], is_z_up),
                disp_weight,
            )
        })
        .collect();

    // V5 Phase 1.5: `faer` Sparse Cholesky Cotangent-Laplacian Displacement Diffusion.
    // Smooths sharp waist/hip/thigh pinch shelves (`Yanagi`, `Miyabi`) and boxy bust corners
    // (`Lauma XL`, `Nicole`) across spatially-welded UV seams before cloth conformance.
    let mut displaced = displaced;
    if !clamped.is_neutral() && !ib_slices.is_empty() {
        super::laplacian::smooth_displaced_mesh_laplacian(
            &mut displaced,
            pos_bytes,
            pos_stride,
            ib_slices,
            analysis.spine_x,
            neck_fade_lo,
            neck_fade_hi,
            1.15,
            true,
            is_z_up,
        );
    }

    // Phase 2: O(N log N) KD-Tree (`kiddo`) + `parry3d::TriMesh` exact-surface cloth-to-skin anti-clip.
    // Preserves original outer garment clearance whenever expanded chest/hip/thigh skin pushes
    // into an adjacent cloth shell (skirts, jacket lapels, garters) weighted to non-body bones.
    if use_conform
        && !clamped.is_neutral()
        && valid_blend.is_some()
        && (chest_s > 0.0 || hips_s > 0.0 || thigh_s > 0.0)
    {
        apply_kiddo_cloth_conformance(
            &mut displaced,
            pos_bytes,
            pos_stride,
            valid_blend,
            blend_stride,
            ib_slices,
            has_float_normals,
            analysis,
            neck_fade_lo,
            neck_fade_hi,
            is_z_up,
        );
    }

    // Assemble output positions and base normals (sanitizing any corrupt non-finite source normals).
    let fallback_unit_normal = if is_z_up {
        [0.0_f32, -1.0, 0.0]
    } else {
        [0.0_f32, 0.0, 1.0]
    };
    let mut positions_f32 = Vec::with_capacity(vcount * 3);
    let mut normals_f32 = Vec::with_capacity(vcount * 3);
    for (i, (pos, _)) in displaced.iter().enumerate() {
        positions_f32.push(pos[0]);
        positions_f32.push(pos[1]);
        positions_f32.push(pos[2]);
        if has_float_normals {
            let off = i * pos_stride;
            let nx = read_f32(pos_bytes, off + 12);
            let ny = read_f32(pos_bytes, off + 16);
            let nz = read_f32(pos_bytes, off + 20);
            if nx.is_finite() && ny.is_finite() && nz.is_finite() {
                normals_f32.push(nx);
                normals_f32.push(ny);
                normals_f32.push(nz);
            } else {
                normals_f32.push(fallback_unit_normal[0]);
                normals_f32.push(fallback_unit_normal[1]);
                normals_f32.push(fallback_unit_normal[2]);
            }
        } else {
            normals_f32.push(fallback_unit_normal[0]);
            normals_f32.push(fallback_unit_normal[1]);
            normals_f32.push(fallback_unit_normal[2]);
        }
    }

    let mut welded_smooth_normals: Option<Vec<[f32; 3]>> = None;
    if !ib_slices.is_empty()
        && ((clamped.recompute_normals && !clamped.is_neutral()) || !has_float_normals)
    {
        welded_smooth_normals = Some(recompute_welded_normals(
            vcount,
            &displaced,
            ib_slices,
            &mut normals_f32,
            has_float_normals,
        ));
    }

    // Zero-NaN Normal Sanitizer: guarantee every deformed vertex normal is finite and non-degenerate
    // (fixes Citlali `nanNormCount: 2` while keeping valid neutral buffers bit-identical).
    if !clamped.is_neutral() || !has_float_normals {
        for i in 0..vcount {
            let p = i * 3;
            let nx = normals_f32[p];
            let ny = normals_f32[p + 1];
            let nz = normals_f32[p + 2];
            let len2 = nx * nx + ny * ny + nz * nz;
            if !(nx.is_finite()
                && ny.is_finite()
                && nz.is_finite()
                && len2.is_finite()
                && len2 > 1e-10)
            {
                normals_f32[p] = fallback_unit_normal[0];
                normals_f32[p + 1] = fallback_unit_normal[1];
                normals_f32[p + 2] = fallback_unit_normal[2];
            }
        }
    }

    let mut out_buf = pos_bytes.to_vec();
    let tangent_mode = if has_float_normals && clamped.recompute_normals && !clamped.is_neutral() {
        detect_tangent_mode(pos_bytes, vcount, pos_stride)
    } else {
        TangentMode::Preserve
    };

    for (i, &(_, disp_w)) in displaced.iter().enumerate().take(vcount) {
        let off = i * pos_stride;
        let p = i * 3;
        out_buf[off..off + 4].copy_from_slice(&positions_f32[p].to_le_bytes());
        out_buf[off + 4..off + 8].copy_from_slice(&positions_f32[p + 1].to_le_bytes());
        out_buf[off + 8..off + 12].copy_from_slice(&positions_f32[p + 2].to_le_bytes());
        if has_float_normals {
            out_buf[off + 12..off + 16].copy_from_slice(&normals_f32[p].to_le_bytes());
            out_buf[off + 16..off + 20].copy_from_slice(&normals_f32[p + 1].to_le_bytes());
            out_buf[off + 20..off + 24].copy_from_slice(&normals_f32[p + 2].to_le_bytes());

            let pos_or_normal_changed = out_buf[off..off + 24] != pos_bytes[off..off + 24];
            if disp_w > 1e-4 || pos_or_normal_changed {
                match tangent_mode {
                    TangentMode::OutlineSmoothNormal => {
                        let sm = welded_smooth_normals
                            .as_ref()
                            .and_then(|v| v.get(i).copied())
                            .filter(|n| n[0] * n[0] + n[1] * n[1] + n[2] * n[2] > 0.25)
                            .unwrap_or([normals_f32[p], normals_f32[p + 1], normals_f32[p + 2]]);
                        // Preserve original tangent hemisphere while updating smooth outline normal.
                        let otx = read_f32(pos_bytes, off + 24);
                        let oty = read_f32(pos_bytes, off + 28);
                        let otz = read_f32(pos_bytes, off + 32);
                        let sign = if sm[0] * otx + sm[1] * oty + sm[2] * otz < 0.0 {
                            -1.0_f32
                        } else {
                            1.0_f32
                        };
                        out_buf[off + 24..off + 28].copy_from_slice(&(sm[0] * sign).to_le_bytes());
                        out_buf[off + 28..off + 32].copy_from_slice(&(sm[1] * sign).to_le_bytes());
                        out_buf[off + 32..off + 36].copy_from_slice(&(sm[2] * sign).to_le_bytes());
                    }
                    TangentMode::OrthogonalFrame => {
                        let raw_nx = normals_f32[p];
                        let raw_ny = normals_f32[p + 1];
                        let raw_nz = normals_f32[p + 2];
                        let nlen = (raw_nx * raw_nx + raw_ny * raw_ny + raw_nz * raw_nz).sqrt();
                        if nlen.is_finite() && nlen > 1e-5 {
                            let nx = raw_nx / nlen;
                            let ny = raw_ny / nlen;
                            let nz = raw_nz / nlen;
                            let tx = read_f32(pos_bytes, off + 24);
                            let ty = read_f32(pos_bytes, off + 28);
                            let tz = read_f32(pos_bytes, off + 32);
                            let dot = tx * nx + ty * ny + tz * nz;
                            let mut ox = tx - nx * dot;
                            let mut oy = ty - ny * dot;
                            let mut oz = tz - nz * dot;
                            let mut olen = (ox * ox + oy * oy + oz * oz).sqrt();
                            if !olen.is_finite() || olen <= 1e-5 {
                                // Collinear fallback: construct orthogonal basis vector.
                                let up = if ny.abs() < 0.9 {
                                    [0.0_f32, 1.0, 0.0]
                                } else {
                                    [1.0_f32, 0.0, 0.0]
                                };
                                ox = up[1] * nz - up[2] * ny;
                                oy = up[2] * nx - up[0] * nz;
                                oz = up[0] * ny - up[1] * nx;
                                olen = (ox * ox + oy * oy + oz * oz).sqrt().max(1e-6);
                            }
                            out_buf[off + 24..off + 28].copy_from_slice(&(ox / olen).to_le_bytes());
                            out_buf[off + 28..off + 32].copy_from_slice(&(oy / olen).to_le_bytes());
                            out_buf[off + 32..off + 36].copy_from_slice(&(oz / olen).to_le_bytes());
                        }
                    }
                    TangentMode::Preserve => {}
                }
            }
        }
    }

    (out_buf, positions_f32, normals_f32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TangentMode {
    OutlineSmoothNormal,
    OrthogonalFrame,
    Preserve,
}

/// Auto-detects whether stride-40 / Combined DrawVB `TANGENT.xyz` stores welded smooth outline
/// normals (GIMI/SRMI: `mean |dot(N, T)| > 0.70`) or true orthogonal tangents (ZZMI: `< 0.35`).
fn detect_tangent_mode(pos_bytes: &[u8], vcount: usize, pos_stride: usize) -> TangentMode {
    if vcount == 0 || pos_stride < POSITION_STRIDE {
        return TangentMode::Preserve;
    }
    let step = (vcount / 1024).max(1);
    let mut sum = 0.0_f64;
    let mut count = 0_usize;
    for i in (0..vcount).step_by(step) {
        let off = i * pos_stride;
        let nx = read_f32(pos_bytes, off + 12);
        let ny = read_f32(pos_bytes, off + 16);
        let nz = read_f32(pos_bytes, off + 20);
        let tx = read_f32(pos_bytes, off + 24);
        let ty = read_f32(pos_bytes, off + 28);
        let tz = read_f32(pos_bytes, off + 32);
        let nlen = (nx * nx + ny * ny + nz * nz).sqrt();
        let tlen = (tx * tx + ty * ty + tz * tz).sqrt();
        if nlen > 0.2 && tlen > 0.2 && nlen.is_finite() && tlen.is_finite() {
            let d = ((nx * tx + ny * ty + nz * tz) / (nlen * tlen)).abs();
            if d.is_finite() {
                sum += d as f64;
                count += 1;
            }
        }
    }
    if count < 8 {
        return TangentMode::Preserve;
    }
    let mean = sum / count as f64;
    if mean > 0.70 {
        TangentMode::OutlineSmoothNormal
    } else if mean < 0.35 {
        TangentMode::OrthogonalFrame
    } else {
        TangentMode::Preserve
    }
}

/// Detects whether an index buffer is `R32_UINT` or `R16_UINT` using explicit INI format first,
/// falling back to actual decoded index range validation (never `len % 12 == 0` alone).
fn resolve_ib_format(
    ib_bytes: &[u8],
    vcount: usize,
    explicit: Option<IbIndexFormat>,
) -> Option<IbIndexFormat> {
    if let Some(fmt) = explicit {
        let min_tri = match fmt {
            IbIndexFormat::U32 => 12,
            IbIndexFormat::U16 => 6,
        };
        if ib_bytes.len() >= min_tri && ib_bytes.len().is_multiple_of(min_tri) {
            return Some(fmt);
        }
    }
    let can_u32 = ib_bytes.len() >= 12 && ib_bytes.len().is_multiple_of(12);
    let can_u16 = ib_bytes.len() >= 6 && ib_bytes.len().is_multiple_of(6);
    if !can_u32 && !can_u16 {
        return None;
    }
    if can_u32 && !can_u16 {
        return Some(IbIndexFormat::U32);
    }
    if !can_u32 && can_u16 {
        return Some(IbIndexFormat::U16);
    }
    // Both divisible by 12 and 6: validate actual index bounds over a sample of up to 180 u32s.
    if vcount > 65_535 {
        return Some(IbIndexFormat::U32);
    }
    let probe_u32 = (ib_bytes.len() / 4).min(180);
    let mut u32_oob = 0_usize;
    let mut u32_hi_nonzero = 0_usize;
    for k in 0..probe_u32 {
        let v = u32::from_le_bytes([
            ib_bytes[k * 4],
            ib_bytes[k * 4 + 1],
            ib_bytes[k * 4 + 2],
            ib_bytes[k * 4 + 3],
        ]) as usize;
        if v >= vcount {
            u32_oob += 1;
        }
        if (v >> 16) != 0 {
            u32_hi_nonzero += 1;
        }
    }
    if u32_oob == 0 && u32_hi_nonzero == 0 {
        Some(IbIndexFormat::U32)
    } else {
        Some(IbIndexFormat::U16)
    }
}

#[inline]
fn quantize_pos(p: [f32; 3]) -> (i32, i32, i32) {
    (
        (p[0] * 10_000.0).round() as i32,
        (p[1] * 10_000.0).round() as i32,
        (p[2] * 10_000.0).round() as i32,
    )
}

/// Recomputes spatially-welded smooth vertex normals across UV seams with consistent mesh
/// winding polarity (preventing >90deg dot-product inversion artifacts). Returns per-vertex
/// welded unit normals for `TANGENT` outline updates.
fn recompute_welded_normals(
    vcount: usize,
    displaced: &[([f32; 3], f32)],
    ib_slices: &[(Vec<u8>, Option<IbIndexFormat>)],
    normals_f32: &mut [f32],
    has_orig_normals: bool,
) -> Vec<[f32; 3]> {
    let mut accum = vec![[0.0_f32; 3]; vcount];
    let mut weld_accum: HashMap<(i32, i32, i32), [f32; 3]> = HashMap::new();

    let mut add_tri = |i0: usize, i1: usize, i2: usize| {
        if i0 >= vcount || i1 >= vcount || i2 >= vcount {
            return;
        }
        if has_orig_normals
            && displaced[i0].1 <= 1e-4
            && displaced[i1].1 <= 1e-4
            && displaced[i2].1 <= 1e-4
        {
            return;
        }
        let a = displaced[i0].0;
        let b = displaced[i1].0;
        let c = displaced[i2].0;
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let fnrm = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        if !(fnrm[0].is_finite() && fnrm[1].is_finite() && fnrm[2].is_finite()) {
            return;
        }
        for idx in [i0, i1, i2] {
            accum[idx][0] += fnrm[0];
            accum[idx][1] += fnrm[1];
            accum[idx][2] += fnrm[2];
            let key = quantize_pos(displaced[idx].0);
            let entry = weld_accum.entry(key).or_insert([0.0; 3]);
            entry[0] += fnrm[0];
            entry[1] += fnrm[1];
            entry[2] += fnrm[2];
        }
    };

    for (ib_bytes, explicit_fmt) in ib_slices {
        match resolve_ib_format(ib_bytes, vcount, *explicit_fmt) {
            Some(IbIndexFormat::U32) => {
                for tri in ib_bytes.as_chunks::<12>().0 {
                    let i0 = u32::from_le_bytes([tri[0], tri[1], tri[2], tri[3]]) as usize;
                    let i1 = u32::from_le_bytes([tri[4], tri[5], tri[6], tri[7]]) as usize;
                    let i2 = u32::from_le_bytes([tri[8], tri[9], tri[10], tri[11]]) as usize;
                    add_tri(i0, i1, i2);
                }
            }
            Some(IbIndexFormat::U16) => {
                for tri in ib_bytes.as_chunks::<6>().0 {
                    let i0 = u16::from_le_bytes([tri[0], tri[1]]) as usize;
                    let i1 = u16::from_le_bytes([tri[2], tri[3]]) as usize;
                    let i2 = u16::from_le_bytes([tri[4], tri[5]]) as usize;
                    add_tri(i0, i1, i2);
                }
            }
            None => {}
        }
    }

    // Determine global mesh winding sign consistently (never invert isolated vertices rotated >90deg).
    let mut winding_sign = 1.0_f32;
    if has_orig_normals {
        let mut dot_vote = 0.0_f64;
        for (i, &n) in accum.iter().enumerate().take(vcount) {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len <= 1e-6 {
                continue;
            }
            let p = i * 3;
            let d = (n[0] * normals_f32[p] + n[1] * normals_f32[p + 1] + n[2] * normals_f32[p + 2])
                / len;
            if d.is_finite() {
                dot_vote += d as f64;
            }
        }
        if dot_vote < 0.0 {
            winding_sign = -1.0;
        }
    }

    let mut welded_unit = vec![[0.0_f32; 3]; vcount];
    for i in 0..vcount {
        let w = displaced[i].1;
        if has_orig_normals && w <= 1e-4 {
            continue;
        }
        let wn = weld_accum
            .get(&quantize_pos(displaced[i].0))
            .copied()
            .unwrap_or(accum[i]);
        let wlen = (wn[0] * wn[0] + wn[1] * wn[1] + wn[2] * wn[2]).sqrt();
        if wlen <= 1e-6 {
            continue;
        }
        let nx = (wn[0] / wlen) * winding_sign;
        let ny = (wn[1] / wlen) * winding_sign;
        let nz = (wn[2] / wlen) * winding_sign;
        welded_unit[i] = [nx, ny, nz];

        let p = i * 3;
        if !has_orig_normals {
            normals_f32[p] = nx;
            normals_f32[p + 1] = ny;
            normals_f32[p + 2] = nz;
            continue;
        }

        let ox = normals_f32[p];
        let oy = normals_f32[p + 1];
        let oz = normals_f32[p + 2];
        if !(ox.is_finite() && oy.is_finite() && oz.is_finite()) {
            normals_f32[p] = nx;
            normals_f32[p + 1] = ny;
            normals_f32[p + 2] = nz;
            continue;
        }
        let blend = (w * 0.78).clamp(0.0, 0.78);
        let bx = ox * (1.0 - blend) + nx * blend;
        let by = oy * (1.0 - blend) + ny * blend;
        let bz = oz * (1.0 - blend) + nz * blend;
        let blen = (bx * bx + by * by + bz * bz).sqrt();
        if blen.is_finite() && blen > 1e-5 {
            normals_f32[p] = bx / blen;
            normals_f32[p + 1] = by / blen;
            normals_f32[p + 2] = bz / blen;
        } else {
            normals_f32[p] = nx;
            normals_f32[p + 1] = ny;
            normals_f32[p + 2] = nz;
        }
    }
    welded_unit
}

fn encode_f32_slice_b64(vals: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(vals.len() * 4);
    for v in vals {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(&bytes)
}

fn select_primary_body_frame(
    items: &[(String, usize, &MeshRegionAnalysis)],
) -> Option<(String, MeshRegionAnalysis)> {
    let (prim_rel, _, prim_ref) =
        items
            .iter()
            .filter(|(_, _, a)| !a.is_fragment)
            .max_by_key(|(_, vc, a)| {
                let has_chest = usize::from(a.info.chest_bones.len() >= 2);
                let has_hips = usize::from(!a.info.hips_bones.is_empty());
                let has_thighs = usize::from(a.info.thigh_bones.len() >= 2);
                let upper = usize::from(a.has_upper_torso);
                (upper, has_chest * 2 + has_hips + has_thighs, *vc)
            })?;
    let mut merged = (*prim_ref).clone();
    // If multi-component mesh splits upper torso & lower body (e.g. EFMI Leavatain Component8 vs Component0),
    // borrow real hips/thigh anchors from the best sibling component so bare skin & skirt share one exact frame!
    if merged.info.hips_bones.is_empty() {
        if let Some((_, _, hip_src)) = items
            .iter()
            .filter(|(_, _, a)| !a.info.hips_bones.is_empty())
            .max_by_key(|(_, vc, _)| *vc)
        {
            merged.hips_y = hip_src.hips_y;
            merged.hips_center = hip_src.hips_center;
        }
    }
    if merged.info.thigh_bones.is_empty() {
        if let Some((_, _, thigh_src)) = items
            .iter()
            .filter(|(_, _, a)| a.info.thigh_bones.len() >= 2)
            .max_by_key(|(_, vc, _)| *vc)
        {
            merged.thigh_l = thigh_src.thigh_l;
            merged.thigh_r = thigh_src.thigh_r;
            merged.thigh_y_min = thigh_src.thigh_y_min;
            merged.thigh_y_max = thigh_src.thigh_y_max;
        }
    }
    Some((prim_rel.clone(), merged))
}

/// Computes deformed positions & normals in memory for instant Live 3D Preview without modifying disk.
pub fn preview_body_shape_meshes(
    mod_root: &Path,
    game_type: GameType,
    target_rel_paths: &[String],
    params: &BodyShapeParams,
) -> Result<Vec<BodyShapePreviewMesh>, AppError> {
    if !is_supported_game(game_type) {
        return Ok(Vec::new());
    }
    let z_up = is_z_up_game(game_type);
    let selected: BTreeSet<&str> = target_rel_paths.iter().map(String::as_str).collect();
    let candidates = scan_position_targets(mod_root, game_type);
    let mut loaded: Vec<(String, usize, CachedMeshSource)> = Vec::new();

    for cand in candidates {
        if !selected.contains(cand.rel_path.as_str()) {
            continue;
        }
        let bak = backup_path_for(&cand.abs_path);
        let src = if bak.is_file() { &bak } else { &cand.abs_path };
        let (len, mtime) = file_stamp(src);
        let cache_key = (
            mod_root.to_path_buf(),
            cand.rel_path.clone(),
            len,
            mtime,
            z_up,
        );
        let cached = preview_cache()
            .lock()
            .ok()
            .and_then(|mut g| g.get(&cache_key));
        let source = match cached {
            Some(hit) => hit,
            None => {
                let Ok(pos_bytes) = fs::read(src) else {
                    continue;
                };
                let blend_bytes = cand
                    .paired_blend_rel
                    .as_ref()
                    .and_then(|rel| {
                        let blend_abs = mod_root.join(rel);
                        let blend_bak = backup_path_for(&blend_abs);
                        let blend_src = if blend_bak.is_file() {
                            blend_bak
                        } else {
                            blend_abs
                        };
                        fs::read(blend_src).ok()
                    })
                    .or_else(|| extract_embedded_blend(&pos_bytes, cand.stride).map(|(b, _)| b));
                let ib_slices: Vec<(Vec<u8>, Option<IbIndexFormat>)> = cand
                    .paired_ibs
                    .iter()
                    .filter_map(|ib| {
                        fs::read(mod_root.join(&ib.rel_path))
                            .ok()
                            .map(|bytes| (bytes, ib.format))
                    })
                    .collect();
                let analysis = analyze_mesh_regions_with_strides(
                    &pos_bytes,
                    cand.stride,
                    blend_bytes.as_deref(),
                    cand.paired_blend_stride,
                    z_up,
                );
                let built = CachedMeshSource {
                    pos_bytes,
                    pos_stride: cand.stride,
                    blend_bytes,
                    blend_stride: cand.paired_blend_stride,
                    ib_slices,
                    analysis,
                };
                if let Ok(mut g) = preview_cache().lock() {
                    g.insert(cache_key, built.clone());
                }
                built
            }
        };
        loaded.push((cand.rel_path, cand.vertex_count, source));
    }

    let frame_refs: Vec<(String, usize, &MeshRegionAnalysis)> = loaded
        .iter()
        .map(|(rel, vc, src)| (rel.clone(), *vc, &src.analysis))
        .collect();
    let primary_frame = select_primary_body_frame(&frame_refs);
    let clamped = params.clamped();
    let wants_cross_conform = clamped.anti_clip_conform
        && !clamped.is_neutral()
        && loaded.len() >= 2
        && (clamped.chest > 0 || clamped.hips > 0 || clamped.thighs > 0);

    // Deform primary body first so companion garments can conform to its deformed KD-tree surface.
    struct PendingPreviewMesh {
        rel_path: String,
        vertex_count: usize,
        source: CachedMeshSource,
        analysis: MeshRegionAnalysis,
        out_buf: Vec<u8>,
        positions_f32: Vec<f32>,
        normals_f32: Vec<f32>,
    }
    let mut primary_surface: Option<CrossBufferSkinSurface> = None;
    let mut pending: Vec<PendingPreviewMesh> = Vec::with_capacity(loaded.len());

    for (rel_path, vertex_count, source) in loaded {
        let mut analysis = source.analysis.clone();
        let is_primary = primary_frame
            .as_ref()
            .is_some_and(|(prim_rel, _)| &rel_path == prim_rel);
        if let Some((ref primary_rel, ref primary)) = primary_frame {
            if &rel_path != primary_rel {
                let local_span = analysis.y_max - analysis.y_min;
                if local_span < primary.height * 0.72
                    || analysis.info.chest_bones.is_empty()
                    || analysis.info.hips_bones.is_empty()
                {
                    analysis.inherit_primary_frame(primary);
                }
            } else {
                // Primary mesh keeps its own arm/back bones, while adopting merged sibling hips/thigh anchors if missing.
                if analysis.info.hips_bones.is_empty() {
                    analysis.hips_y = primary.hips_y;
                    analysis.hips_center = primary.hips_center;
                }
                if analysis.info.thigh_bones.is_empty() {
                    analysis.thigh_l = primary.thigh_l;
                    analysis.thigh_r = primary.thigh_r;
                    analysis.thigh_y_min = primary.thigh_y_min;
                    analysis.thigh_y_max = primary.thigh_y_max;
                }
            }
        }
        let (out_buf, positions_f32, normals_f32) = deform_position_buffer_with_strides(
            &source.pos_bytes,
            source.pos_stride,
            source.blend_bytes.as_deref(),
            source.blend_stride,
            &source.ib_slices,
            &clamped,
            &analysis,
            z_up,
        );
        if is_primary && wants_cross_conform {
            let valid_b = source.blend_bytes.as_deref().filter(|b| {
                source.blend_stride > 0 && b.len() == vertex_count * source.blend_stride
            });
            primary_surface = build_cross_buffer_skin_surface(
                &source.pos_bytes,
                &positions_f32,
                &normals_f32,
                source.pos_stride,
                valid_b,
                source.blend_stride,
                &source.ib_slices,
                &analysis,
                z_up,
            );
        }
        pending.push(PendingPreviewMesh {
            rel_path,
            vertex_count,
            source,
            analysis,
            out_buf,
            positions_f32,
            normals_f32,
        });
    }

    let mut out = Vec::with_capacity(pending.len());
    for mut item in pending {
        let is_primary = primary_frame
            .as_ref()
            .is_some_and(|(prim_rel, _)| &item.rel_path == prim_rel);
        if !is_primary {
            if let Some(ref surface) = primary_surface {
                let valid_b = item.source.blend_bytes.as_deref().filter(|b| {
                    item.source.blend_stride > 0
                        && b.len() == item.vertex_count * item.source.blend_stride
                });
                let _ = apply_cross_buffer_kiddo_conformance(
                    &mut item.out_buf,
                    &mut item.positions_f32,
                    &mut item.normals_f32,
                    &item.source.pos_bytes,
                    item.source.pos_stride,
                    valid_b,
                    item.source.blend_stride,
                    &item.source.ib_slices,
                    &item.analysis,
                    surface,
                    clamped.recompute_normals,
                    z_up,
                );
            }
        }
        out.push(BodyShapePreviewMesh {
            rel_path: item.rel_path,
            vertex_count: item.vertex_count as u32,
            positions_b64: encode_f32_slice_b64(&item.positions_f32),
            normals_b64: encode_f32_slice_b64(&item.normals_f32),
        });
    }

    Ok(out)
}

const BODY_SHAPE_SIDE_SPEC: VariantSidecarSpec<'static> = VariantSidecarSpec {
    ini_filename: BODY_SHAPE_VARIANT_INI,
    dir_name: BODY_SHAPE_VARIANT_DIR,
    comment: "; Managed by EMMM Body Shape Studio (In-Game Hotkey Toggle Variant)",
    namespace: "EMMM\\BodyShapeVariant",
    toggle_var: "$emmm_bodyshape",
    key_section: "KeyEMMM_BodyShapeToggle",
    resource_prefix: "EMMM_BodyShape",
    command_list: "CommandListEMMM_BodyShapeSwap",
    default_hotkey: DEFAULT_BODY_SHAPE_HOTKEY,
};

enum StagedBufKind {
    Position {
        orig_bytes: Vec<u8>,
        stride: usize,
    },
    Blend {
        stride: usize,
        max_bone_id: Option<i32>,
    },
}

struct StagedBufWrite {
    rel_path: String,
    live_path: PathBuf,
    bak_path: PathBuf,
    out_path: PathBuf,
    bytes: Vec<u8>,
    counts_as_position: bool,
    kind: StagedBufKind,
}

struct CommittedBufWrite {
    live_path: PathBuf,
    bak_path: PathBuf,
    out_path: PathBuf,
    created_bak: bool,
    prev_out_bytes: Option<Vec<u8>>,
}

fn rollback_committed_buf_writes(committed: Vec<CommittedBufWrite>) {
    let entries = committed
        .into_iter()
        .map(
            |item| crate::modules::library::application::mod_profile::file_transaction::CommittedFileWrite {
                live_path: item.live_path,
                bak_path: item.bak_path,
                out_path: item.out_path,
                created_bak: item.created_bak,
                prev_out_bytes: item.prev_out_bytes,
            },
        )
        .collect();
    crate::modules::library::application::mod_profile::file_transaction::rollback_file_writes(
        entries,
    );
}

fn has_any_body_shape_backup(mod_root: &Path) -> bool {
    WalkDir::new(mod_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
        .any(|entry| {
            entry.file_type().is_file()
                && !entry.file_type().is_symlink()
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|n| n.ends_with(BODY_SHAPE_BACKUP_SUFFIX))
        })
}

/// Applies Body Shape deformation atomically to selected position targets
/// (overwrite with write-once `.bodyshape.bak`, or optional non-destructive hotkey variant sidecar).
pub fn apply_body_shape(
    mod_root: &Path,
    game_type: GameType,
    target_rel_paths: &[String],
    params: &BodyShapeParams,
) -> Result<BodyShapeApplyResult, AppError> {
    if !is_supported_game(game_type) {
        return Err(AppError::Validation(
            "Body Shape currently supports GIMI, SRMI, ZZMI, HIMI, and EFMI only.".into(),
        ));
    }
    let clamped = params.clamped();
    let selected: BTreeSet<&str> = target_rel_paths.iter().map(String::as_str).collect();
    let candidates = scan_position_targets(mod_root, game_type);

    if clamped.is_neutral() {
        if clamped.variant_mode {
            return Ok(BodyShapeApplyResult::default());
        }
        let all_targets_selected = !candidates.is_empty()
            && candidates
                .iter()
                .all(|cand| selected.contains(cand.rel_path.as_str()));
        if all_targets_selected {
            let rev = revert_body_shape(mod_root)?;
            return Ok(BodyShapeApplyResult {
                applied: rev.restored,
                skipped: 0,
                failed: rev.failed,
                errors: rev.errors,
                warnings: Vec::new(),
            });
        }
        let mut res = BodyShapeApplyResult::default();
        for cand in candidates {
            if !selected.contains(cand.rel_path.as_str()) {
                res.skipped += 1;
                continue;
            }
            let pos_bak = backup_path_for(&cand.abs_path);
            if pos_bak.is_file() {
                match fs::rename(&pos_bak, &cand.abs_path) {
                    Ok(()) => res.applied += 1,
                    Err(e) => {
                        res.failed += 1;
                        res.errors
                            .push(format!("Restore failed for {}: {e}", cand.rel_path));
                    }
                }
            }
            if let Some(blend_rel) = cand.paired_blend_rel.as_ref() {
                let blend_abs = mod_root.join(blend_rel);
                let blend_bak = backup_path_for(&blend_abs);
                if blend_bak.is_file() {
                    if let Err(e) = fs::rename(&blend_bak, &blend_abs) {
                        res.warnings
                            .push(format!("Blend restore failed for {blend_rel}: {e}"));
                    }
                }
            }
        }
        if res.applied > 0 {
            if !has_any_body_shape_backup(mod_root) {
                let meta_path = mod_root.join(BODY_SHAPE_META_FILENAME);
                if meta_path.is_file() {
                    let _ = fs::remove_file(&meta_path);
                }
            }
            invalidate_preview_cache(Some(mod_root));
        }
        return Ok(res);
    }

    let z_up = is_z_up_game(game_type);
    let is_variant_mode = clamped.variant_mode;
    let mut result = BodyShapeApplyResult::default();
    let mut variant_styled_map: BTreeMap<String, String> = BTreeMap::new();

    // First pass: load & analyze all selected targets purely in memory (ZERO disk writes or `.bak`
    // creation yet) so any read/validation failure aborts cleanly with zero side effects.
    let mut prepared = Vec::new();
    let mut matched_selected: BTreeSet<String> = BTreeSet::new();
    for cand in candidates {
        if !selected.contains(cand.rel_path.as_str()) {
            result.skipped += 1;
            continue;
        }
        matched_selected.insert(cand.rel_path.clone());
        let bak = backup_path_for(&cand.abs_path);
        let src_path = if bak.is_file() { &bak } else { &cand.abs_path };
        let pos_bytes = match fs::read(src_path) {
            Ok(b) => b,
            Err(e) => {
                result.failed += 1;
                result
                    .errors
                    .push(format!("Read failed for {}: {e}", cand.rel_path));
                continue;
            }
        };
        if pos_bytes.len() < cand.stride || !pos_bytes.len().is_multiple_of(cand.stride) {
            result.failed += 1;
            result.errors.push(format!(
                "Invalid buffer size for {} (len={}, stride={})",
                cand.rel_path,
                pos_bytes.len(),
                cand.stride
            ));
            continue;
        }
        let blend_abs = cand.paired_blend_rel.as_ref().map(|rel| mod_root.join(rel));
        let blend_src_path = blend_abs.as_ref().map(|p| {
            let b_bak = backup_path_for(p);
            if b_bak.is_file() {
                b_bak
            } else {
                p.clone()
            }
        });
        let (blend_bytes, embedded_blend_off) = match blend_src_path
            .as_ref()
            .and_then(|src_p| fs::read(src_p).ok())
        {
            Some(bb) => (Some(bb), None),
            None => match extract_embedded_blend(&pos_bytes, cand.stride) {
                Some((bb, off)) => (Some(bb), Some(off)),
                None => (None, None),
            },
        };
        let ib_slices: Vec<(Vec<u8>, Option<IbIndexFormat>)> = cand
            .paired_ibs
            .iter()
            .filter_map(|ib| {
                fs::read(mod_root.join(&ib.rel_path))
                    .ok()
                    .map(|bytes| (bytes, ib.format))
            })
            .collect();
        let analysis = analyze_mesh_regions_with_strides(
            &pos_bytes,
            cand.stride,
            blend_bytes.as_deref(),
            cand.paired_blend_stride,
            z_up,
        );
        prepared.push((
            cand,
            pos_bytes,
            blend_abs,
            blend_bytes,
            embedded_blend_off,
            ib_slices,
            analysis,
        ));
    }

    for requested in &selected {
        if !matched_selected.contains(*requested) {
            result.failed += 1;
            result
                .errors
                .push(format!("Target buffer not found or invalid: {requested}"));
        }
    }
    if result.failed > 0 {
        return Ok(result);
    }

    let apply_frame_refs: Vec<(String, usize, &MeshRegionAnalysis)> = prepared
        .iter()
        .map(|(c, _, _, _, _, _, a)| (c.rel_path.clone(), c.vertex_count, a))
        .collect();
    let primary_frame = select_primary_body_frame(&apply_frame_refs);
    let wants_cross_conform = clamped.anti_clip_conform
        && prepared.len() >= 2
        && (clamped.chest > 0 || clamped.hips > 0 || clamped.thighs > 0);

    // Stage 1: Deform all buffers & construct primary deformed surface KD-tree in memory.
    let mut primary_surface: Option<CrossBufferSkinSurface> = None;
    let mut deformed_batch = Vec::with_capacity(prepared.len());
    for (cand, pos_bytes, blend_abs, blend_bytes, embedded_blend_off, ib_slices, mut analysis) in
        prepared
    {
        let is_primary = primary_frame
            .as_ref()
            .is_some_and(|(prim_rel, _)| &cand.rel_path == prim_rel);
        if let Some((ref primary_rel, ref primary)) = primary_frame {
            if &cand.rel_path != primary_rel {
                let local_span = analysis.y_max - analysis.y_min;
                if local_span < primary.height * 0.72
                    || analysis.info.chest_bones.is_empty()
                    || analysis.info.hips_bones.is_empty()
                {
                    analysis.inherit_primary_frame(primary);
                }
            } else {
                if analysis.info.hips_bones.is_empty() {
                    analysis.hips_y = primary.hips_y;
                    analysis.hips_center = primary.hips_center;
                }
                if analysis.info.thigh_bones.is_empty() {
                    analysis.thigh_l = primary.thigh_l;
                    analysis.thigh_r = primary.thigh_r;
                    analysis.thigh_y_min = primary.thigh_y_min;
                    analysis.thigh_y_max = primary.thigh_y_max;
                }
            }
        }
        let (out_buf, positions_f32, normals_f32) = deform_position_buffer_with_strides(
            &pos_bytes,
            cand.stride,
            blend_bytes.as_deref(),
            cand.paired_blend_stride,
            &ib_slices,
            &clamped,
            &analysis,
            z_up,
        );
        if is_primary && wants_cross_conform {
            let valid_b = blend_bytes.as_deref().filter(|b| {
                cand.paired_blend_stride > 0
                    && b.len() == cand.vertex_count * cand.paired_blend_stride
            });
            primary_surface = build_cross_buffer_skin_surface(
                &pos_bytes,
                &positions_f32,
                &normals_f32,
                cand.stride,
                valid_b,
                cand.paired_blend_stride,
                &ib_slices,
                &analysis,
                z_up,
            );
        }
        deformed_batch.push((
            cand,
            is_primary,
            pos_bytes,
            blend_abs,
            blend_bytes,
            embedded_blend_off,
            ib_slices,
            analysis,
            out_buf,
            positions_f32,
            normals_f32,
        ));
    }

    // Stage 2: Apply cross-buffer conformance, optional jiggle boost, and stage all output paths
    // & bytes BEFORE touching any file on disk.
    let mut staged_writes: Vec<StagedBufWrite> = Vec::with_capacity(deformed_batch.len() * 2);
    for (
        cand,
        is_primary,
        pos_bytes,
        blend_abs,
        blend_bytes,
        embedded_blend_off,
        ib_slices,
        analysis,
        mut out_buf,
        mut positions_f32,
        mut normals_f32,
    ) in deformed_batch
    {
        if !is_primary {
            if let Some(ref surface) = primary_surface {
                let valid_b = blend_bytes.as_deref().filter(|b| {
                    cand.paired_blend_stride > 0
                        && b.len() == cand.vertex_count * cand.paired_blend_stride
                });
                let _ = apply_cross_buffer_kiddo_conformance(
                    &mut out_buf,
                    &mut positions_f32,
                    &mut normals_f32,
                    &pos_bytes,
                    cand.stride,
                    valid_b,
                    cand.paired_blend_stride,
                    &ib_slices,
                    &analysis,
                    surface,
                    clamped.recompute_normals,
                    z_up,
                );
            }
        }

        // Combined DrawVB inline chest jiggle writes directly into the embedded 32-byte blend slot
        // before flushing `out_buf`, preserving middle Texcoord bytes verbatim.
        let mut handled_inline_jiggle = false;
        if clamped.chest_jiggle > 0 {
            if let (Some(b_off), Some(bb)) = (embedded_blend_off, blend_bytes.as_ref()) {
                if let Some(out_blend) = boost_chest_jiggle_blend_buffer_with_strides(
                    &pos_bytes,
                    cand.stride,
                    bb,
                    cand.paired_blend_stride,
                    &analysis,
                    clamped.chest_jiggle,
                    z_up,
                ) {
                    for vi in 0..cand.vertex_count {
                        let dst = vi * cand.stride + b_off;
                        let src = vi * super::BLEND_STRIDE;
                        out_buf[dst..dst + super::BLEND_STRIDE]
                            .copy_from_slice(&out_blend[src..src + super::BLEND_STRIDE]);
                    }
                    handled_inline_jiggle = true;
                }
            }
        }

        let out_path = if is_variant_mode {
            match variant_asset_path(mod_root, BODY_SHAPE_VARIANT_DIR, &cand.rel_path, "buf") {
                Ok(p) => p,
                Err(e) => {
                    result.failed += 1;
                    result
                        .errors
                        .push(format!("Variant path failed for {}: {e}", cand.rel_path));
                    continue;
                }
            }
        } else {
            cand.abs_path.clone()
        };
        if clamped.chest_jiggle > 0 && !handled_inline_jiggle {
            if let (Some(blend_rel), Some(b_abs), Some(bb)) = (
                cand.paired_blend_rel.as_ref(),
                blend_abs.as_ref(),
                blend_bytes.as_ref(),
            ) {
                match boost_chest_jiggle_blend_buffer_with_strides(
                    &pos_bytes,
                    cand.stride,
                    bb,
                    cand.paired_blend_stride,
                    &analysis,
                    clamped.chest_jiggle,
                    z_up,
                ) {
                    Some(out_blend) => {
                        let max_bone_id = super::buffer_validator::detect_max_bone_id(
                            bb,
                            cand.paired_blend_stride,
                        );
                        let b_out_path = if is_variant_mode {
                            match variant_asset_path(
                                mod_root,
                                BODY_SHAPE_VARIANT_DIR,
                                blend_rel,
                                "buf",
                            ) {
                                Ok(p) => Some(p),
                                Err(e) => {
                                    result.warnings.push(format!(
                                        "Blend variant path failed for {blend_rel}: {e}"
                                    ));
                                    None
                                }
                            }
                        } else {
                            Some(b_abs.clone())
                        };
                        if let Some(target_b_path) = b_out_path {
                            staged_writes.push(StagedBufWrite {
                                rel_path: blend_rel.clone(),
                                live_path: b_abs.clone(),
                                bak_path: backup_path_for(b_abs),
                                out_path: target_b_path,
                                bytes: out_blend,
                                counts_as_position: false,
                                kind: StagedBufKind::Blend {
                                    stride: cand.paired_blend_stride,
                                    max_bone_id,
                                },
                            });
                        }
                    }
                    None => result.warnings.push(format!(
                        "Chest jiggle weight boost skipped for {}: no chest bone IDs detected in Blend.buf",
                        cand.rel_path
                    )),
                }
            } else {
                result.warnings.push(format!(
                    "Chest jiggle weight boost skipped for {}: no paired Blend.buf found",
                    cand.rel_path
                ));
            }
        }

        staged_writes.push(StagedBufWrite {
            rel_path: cand.rel_path.clone(),
            live_path: cand.abs_path.clone(),
            bak_path: backup_path_for(&cand.abs_path),
            out_path,
            bytes: out_buf,
            counts_as_position: true,
            kind: StagedBufKind::Position {
                orig_bytes: pos_bytes,
                stride: cand.stride,
            },
        });
    }

    if result.failed > 0 {
        return Ok(result);
    }

    // Preflight sanity gate: validate every mutated Position/Blend buffer BEFORE creating any
    // backup or writing any file to disk.
    for item in &staged_writes {
        let validation = match &item.kind {
            StagedBufKind::Position { orig_bytes, stride } => {
                super::buffer_validator::validate_position_buffer(orig_bytes, &item.bytes, *stride)
            }
            StagedBufKind::Blend {
                stride,
                max_bone_id,
            } => super::buffer_validator::validate_blend_buffer(&item.bytes, *stride, *max_bone_id),
        };
        if let Err(err) = validation {
            result.failed += 1;
            result.errors.push(format!(
                "Preflight validation failed for {}: {err}",
                item.rel_path
            ));
            return Ok(result);
        }
    }

    // Stage 3: Transactional commit — create missing `.bodyshape.bak` files and write live buffers;
    // roll back all already-written targets and newly created `.bak` files on any mid-commit error.
    let mut committed: Vec<CommittedBufWrite> = Vec::with_capacity(staged_writes.len());
    let mut applied_positions = 0_u32;
    let mut pending_variant_rels: Vec<String> = Vec::new();
    for item in staged_writes {
        let mut created_bak = false;
        let prev_out_bytes = if !is_variant_mode {
            if !item.bak_path.is_file() {
                if let Err(e) = fs::copy(&item.live_path, &item.bak_path) {
                    rollback_committed_buf_writes(committed);
                    result.applied = 0;
                    result.failed += 1;
                    result
                        .errors
                        .push(format!("Backup failed for {}: {e}", item.rel_path));
                    return Ok(result);
                }
                created_bak = true;
                None
            } else {
                fs::read(&item.out_path).ok()
            }
        } else {
            fs::read(&item.out_path).ok()
        };
        if let Err(e) = write_atomic(&item.out_path, &item.bytes) {
            if created_bak {
                let _ = fs::remove_file(&item.bak_path);
            }
            rollback_committed_buf_writes(committed);
            result.applied = 0;
            result.failed += 1;
            result
                .errors
                .push(format!("Write failed for {}: {e}", item.rel_path));
            return Ok(result);
        }
        if is_variant_mode {
            pending_variant_rels.push(item.rel_path);
        }
        if item.counts_as_position {
            applied_positions += 1;
        }
        committed.push(CommittedBufWrite {
            live_path: item.live_path,
            bak_path: item.bak_path,
            out_path: item.out_path,
            created_bak,
            prev_out_bytes,
        });
    }

    if !is_variant_mode && applied_positions > 0 {
        remove_resource_variant_sidecar(mod_root, BODY_SHAPE_VARIANT_INI, BODY_SHAPE_VARIANT_DIR);
    }
    for rel in pending_variant_rels {
        variant_styled_map.insert(rel.clone(), variant_asset_filename(&rel, "buf"));
    }
    result.applied = applied_positions;

    if is_variant_mode && !variant_styled_map.is_empty() {
        let hotkey = sanitize_variant_hotkey_with_default(
            clamped.variant_hotkey.as_deref(),
            DEFAULT_BODY_SHAPE_HOTKEY,
        );
        match write_resource_variant_sidecar_ini(
            mod_root,
            &BODY_SHAPE_SIDE_SPEC,
            &hotkey,
            &variant_styled_map,
        ) {
            Ok(Some(w)) => result.warnings.push(w),
            Ok(None) => {}
            Err(e) => result
                .warnings
                .push(format!("Body Shape variant INI failed: {e}")),
        }
    }

    if result.applied > 0 {
        invalidate_preview_cache(Some(mod_root));
        let clean_hotkey = is_variant_mode.then(|| {
            sanitize_variant_hotkey_with_default(
                clamped.variant_hotkey.as_deref(),
                DEFAULT_BODY_SHAPE_HOTKEY,
            )
        });
        let state = BodyShapeActiveState {
            chest: clamped.chest,
            waist_belly: clamped.waist_belly,
            hips: clamped.hips,
            thighs: clamped.thighs,
            anti_clip_conform: clamped.anti_clip_conform,
            recompute_normals: clamped.recompute_normals,
            variant_mode: is_variant_mode,
            variant_hotkey: clean_hotkey,
            extreme_mode: clamped.extreme_mode,
            chest_multiplier: clamped.chest_multiplier,
            chest_jiggle: clamped.chest_jiggle,
        };
        match serde_json::to_vec_pretty(&state) {
            Ok(json) => {
                if let Err(e) = write_atomic(&mod_root.join(BODY_SHAPE_META_FILENAME), &json) {
                    result
                        .warnings
                        .push(format!("Failed to persist {BODY_SHAPE_META_FILENAME}: {e}"));
                }
            }
            Err(e) => {
                result.warnings.push(format!(
                    "Failed to serialize {BODY_SHAPE_META_FILENAME}: {e}"
                ));
            }
        }
    }

    Ok(result)
}

/// Atomically restores all `*.bodyshape.bak` mesh backups inside `mod_root`.
pub fn revert_body_shape(mod_root: &Path) -> Result<BodyShapeRevertResult, AppError> {
    let summary =
        crate::modules::library::application::mod_profile::file_transaction::revert_backed_up_files(
            mod_root,
            BODY_SHAPE_BACKUP_SUFFIX,
            MAX_SCAN_DEPTH,
            MAX_SCAN_FILES,
            Some(BODY_SHAPE_META_FILENAME),
        );
    let mut result = BodyShapeRevertResult {
        restored: summary.restored,
        failed: summary.failed,
        errors: summary.errors,
    };

    if remove_resource_variant_sidecar(mod_root, BODY_SHAPE_VARIANT_INI, BODY_SHAPE_VARIANT_DIR) {
        result.restored += 1;
    }

    invalidate_preview_cache(Some(mod_root));
    Ok(result)
}
