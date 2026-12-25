//! Pure-Rust parallel (`rayon`) hybrid bone-weight + Wendland C2 volumetric deformer,
//! smooth area-weighted normal recomputation, atomic write-once `.bodyshape.bak`, and revert.

use super::bone_analyzer::{
    analyze_mesh_regions, from_canonical, to_canonical, MeshRegionAnalysis,
};
use super::detector::{backup_path_for, is_supported_game, is_z_up_game, scan_position_targets};
use super::jiggle_weights::boost_chest_jiggle_blend_buffer;
use super::{
    BodyShapeActiveState, BodyShapeApplyResult, BodyShapeParams, BodyShapePreviewMesh,
    BodyShapeRevertResult, BLEND_STRIDE, BODY_SHAPE_BACKUP_SUFFIX, BODY_SHAPE_META_FILENAME,
    BODY_SHAPE_VARIANT_DIR, BODY_SHAPE_VARIANT_INI, DEFAULT_BODY_SHAPE_HOTKEY, POSITION_STRIDE,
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
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;

#[inline]
fn read_f32(buf: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_i32(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

/// Wendland C2 compactly-supported radial basis kernel (`0` for `r >= 1`, `1` at `r = 0`).
#[inline]
fn wendland_c2(r: f32) -> f32 {
    if r >= 1.0 {
        return 0.0;
    }
    let t = (1.0 - r).max(0.0);
    let t2 = t * t;
    t2 * t2 * (4.0 * r + 1.0)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return 0.0;
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn bone_influence(blend_bytes: Option<&[u8]>, v_idx: usize, bone_ids: &[i32]) -> f32 {
    let Some(bd) = blend_bytes else {
        return 0.0;
    };
    if bone_ids.is_empty() {
        return 0.0;
    }
    let off = v_idx * BLEND_STRIDE;
    let mut sum = 0.0_f32;
    for k in 0..4 {
        let w = read_f32(bd, off + k * 4);
        if w <= 0.0 {
            continue;
        }
        let b = read_i32(bd, off + 16 + k * 4);
        if bone_ids.contains(&b) {
            sum += w;
        }
    }
    sum.clamp(0.0, 1.0)
}

/// Returns `(spatial_mask, bone_mask)` suppressing displacement on detected arm/hand/sleeve
/// and rear hair/cape/accessory bones across all four Body Shape regions.
#[inline]
fn exclusion_masks(
    blend_bytes: Option<&[u8]>,
    v_idx: usize,
    arm_bones: &[i32],
    back_bones: &[i32],
) -> (f32, f32) {
    if blend_bytes.is_none() || (arm_bones.is_empty() && back_bones.is_empty()) {
        return (1.0, 1.0);
    }
    let excl_w = (bone_influence(blend_bytes, v_idx, arm_bones)
        + bone_influence(blend_bytes, v_idx, back_bones))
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
    blend_bytes: Option<Vec<u8>>,
    ib_slices: Vec<Vec<u8>>,
    analysis: MeshRegionAnalysis,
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

fn invalidate_preview_cache() {
    if let Ok(mut guard) = preview_cache().lock() {
        guard.clear();
    }
}

/// Deforms stride-40 `Position.buf` vertices in parallel and returns `(out_buf, positions_f32, normals_f32)`.
pub(crate) fn deform_position_buffer(
    pos_bytes: &[u8],
    blend_bytes: Option<&[u8]>,
    ib_slices: &[Vec<u8>],
    params: &BodyShapeParams,
    analysis: &MeshRegionAnalysis,
    is_z_up: bool,
) -> (Vec<u8>, Vec<f32>, Vec<f32>) {
    let clamped = params.clamped();
    let vcount = pos_bytes.len() / POSITION_STRIDE;
    let valid_blend = blend_bytes.filter(|b| b.len() == vcount * BLEND_STRIDE);

    let chest_mult = clamped.effective_chest_multiplier() as f32;
    let chest_s = (clamped.chest as f32 / 100.0) * chest_mult;
    let waist_s = clamped.waist_belly as f32 / 100.0;
    let hips_s = clamped.hips as f32 / 100.0;
    let thigh_s = clamped.thighs as f32 / 100.0;
    let use_conform = clamped.anti_clip_conform;

    let chest_l_id = analysis.info.chest_bones.first().copied();
    let chest_r_id = analysis.info.chest_bones.get(1).copied();
    let thigh_l_id = analysis.info.thigh_bones.first().copied();
    let thigh_r_id = analysis.info.thigh_bones.get(1).copied();

    let chest_y_avg = (analysis.chest_l[1] + analysis.chest_r[1]) * 0.5;
    let torso_span = (chest_y_avg - analysis.hips_y).max(analysis.height * 0.12);
    let waist_band_half = (torso_span * 0.48).max(0.07);
    let hips_band_half = (analysis.height * 0.095).max(0.11);
    let thigh_r_rad = (analysis.height * 0.092).clamp(0.11, 0.18);
    let thigh_sep = (analysis.thigh_r[0] - analysis.thigh_l[0]).abs();
    let chest_rad = analysis.chest_radius;

    // Parallel per-vertex displacement (computed in canonical Y-Up space, written back in native axes).
    let displaced: Vec<([f32; 3], f32)> = (0..vcount)
        .into_par_iter()
        .map(|i| {
            let off = i * POSITION_STRIDE;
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

            let mut dx = 0.0_f32;
            let mut dy = 0.0_f32;
            let mut dz = 0.0_f32;
            let mut disp_weight = 0.0_f32;
            let (spatial_excl_mask, bone_excl_mask) =
                exclusion_masks(valid_blend, i, &analysis.arm_bones, &analysis.back_bones);

            // 1. Chest / Bust (Left & Right ellipsoidal expansion + lateral arm/hand/back guards).
            if chest_s.abs() > 1e-4 {
                let is_left = orig[0] <= analysis.spine_x;
                let center = if is_left {
                    analysis.chest_l
                } else {
                    analysis.chest_r
                };
                let side_bone = if is_left { chest_l_id } else { chest_r_id };
                let chest_sep = (analysis.chest_r[0] - analysis.chest_l[0]).abs();
                let vx = orig[0] - center[0];
                let vy = orig[1] - center[1];
                let vz = orig[2] - center[2];
                let rx_rad = (chest_rad * 1.12).max(0.075);
                let ry_rad = (chest_rad * 1.25).max(0.085);
                let rz_rad = (chest_rad * 1.35).max(0.090);
                let ellip_r =
                    ((vx / rx_rad).powi(2) + (vy / ry_rad).powi(2) + (vz / rz_rad).powi(2)).sqrt();
                let spatial = wendland_c2(ellip_r);
                let bone_w = match side_bone {
                    Some(bid) => bone_influence(valid_blend, i, &[bid]),
                    None => 0.0,
                };
                // Guard against pulling rear back/hair or lateral/forward arm & hand vertices.
                let front_guard =
                    smoothstep(analysis.spine_z + 0.005, analysis.spine_z + 0.045, orig[2]);
                let chest_arm_in = (chest_sep * 0.5 + analysis.height * 0.020).clamp(0.085, 0.145);
                let chest_arm_out = chest_arm_in + (analysis.height * 0.022).clamp(0.032, 0.050);
                let chest_arm_guard = 1.0
                    - smoothstep(
                        chest_arm_in,
                        chest_arm_out,
                        (orig[0] - analysis.spine_x).abs(),
                    );
                let spatial_w = spatial * front_guard * chest_arm_guard * spatial_excl_mask;
                let w = if side_bone.is_some() && valid_blend.is_some() {
                    let base = if use_conform {
                        bone_w.max(spatial_w * 0.70)
                    } else {
                        bone_w
                    };
                    base * bone_excl_mask
                } else {
                    spatial_w
                };
                if w > 1e-4 {
                    // Smooth boundary falloff prevents sharp creases at the sternum/ribcage seam.
                    let w_smooth = w * (0.65 + 0.35 * w * (3.0 - 2.0 * w));
                    // Gentle sublinear curve keeps 1x responsive while rounding out 2x/4x proportions.
                    let eff_s = chest_s.signum() * chest_s.abs().powf(0.92);
                    let scale = eff_s * 1.12 * w_smooth;
                    let side_sign = if is_left { -1.0_f32 } else { 1.0_f32 };
                    let chest_pos = chest_s.max(0.0);

                    // Teardrop vertical profile: gentle upper slope (no collarbone bulge),
                    // fuller lower pole + natural gravity droop as size increases.
                    let y_radial_factor = if vy >= 0.0 { 0.42 } else { 0.96 };
                    let gravity_droop = chest_pos.powf(1.12) * 0.018 * w_smooth;

                    // Subtle cleavage convergence on inner slope so larger busts stay cohesive.
                    let inner_cleavage = if vx * side_sign < 0.0 {
                        -side_sign * chest_pos.powf(0.88) * 0.008 * w_smooth
                    } else {
                        side_sign * eff_s * 0.010 * w_smooth
                    };

                    dx += vx * scale * 1.02 + inner_cleavage;
                    dy += vy * scale * y_radial_factor - gravity_droop;
                    dz += (vz * scale * 1.02) + eff_s * 0.080 * w_smooth;
                    disp_weight = disp_weight.max(w_smooth);
                }
            }

            // 2. Waist / Belly (Cylindrical X/Z radial slimming or expansion + arm/back guards).
            if waist_s.abs() > 1e-4 {
                let dy_w = (orig[1] - analysis.waist_y).abs();
                let vband = wendland_c2(dy_w / waist_band_half);
                let rx = orig[0] - analysis.spine_x;
                let rz = orig[2] - analysis.spine_z;
                let r_horiz = rx.hypot(rz);
                // Exclude distant arms/sleeves & rear capes (scaled to character height).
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
                    let bw = bone_influence(valid_blend, i, &analysis.info.waist_bones) * vband;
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
                    // Positive belly pushes slightly more forward (+Z); negative slim pulls uniformly.
                    let z_mult = if waist_s > 0.0 && rz > 0.0 {
                        1.35
                    } else {
                        0.90
                    };
                    let belly_fwd = if waist_s > 0.0 && rz > 0.0 {
                        waist_s * 0.048 * w
                    } else {
                        0.0
                    };
                    dz += rz * radial * z_mult + belly_fwd;
                    disp_weight = disp_weight.max(w);
                }
            }

            // 3. Hips / Glutes (Lateral X widen + rear -Z fullness + arm/hand/back guards).
            if hips_s.abs() > 1e-4 {
                let dy_h = (orig[1] - analysis.hips_y).abs();
                let vband = wendland_c2(dy_h / hips_band_half);
                let rx = orig[0] - analysis.hips_center[0];
                let rz = orig[2] - analysis.hips_center[2];
                let back_guard = smoothstep(
                    analysis.spine_z - analysis.height * 0.13,
                    analysis.spine_z - analysis.height * 0.08,
                    orig[2],
                );
                let hip_arm_in = (analysis.height * 0.125).clamp(0.16, 0.24);
                let hip_arm_out = hip_arm_in + (analysis.height * 0.045).clamp(0.06, 0.095);
                let arm_guard = 1.0 - smoothstep(hip_arm_in, hip_arm_out, rx.abs());
                let spatial_w = vband * back_guard * arm_guard * spatial_excl_mask;
                let w = if !analysis.info.hips_bones.is_empty() && valid_blend.is_some() {
                    let bw = bone_influence(valid_blend, i, &analysis.info.hips_bones);
                    let tw = bone_influence(valid_blend, i, &analysis.info.thigh_bones);
                    let combined = (bw + tw * 0.45).min(1.0) * vband;
                    let base = if use_conform {
                        combined.max(spatial_w * 0.80 * vband)
                    } else {
                        combined
                    };
                    (base * bone_excl_mask).clamp(0.0, 1.0)
                } else {
                    spatial_w.clamp(0.0, 1.0)
                };
                if w > 1e-4 {
                    let scale = hips_s * 0.72 * w;
                    dx += rx * scale * 1.05;
                    // Glutes sit toward -Z; give rear side fuller volume without distorting crotch front.
                    let z_mult = if rz < 0.0 { 1.25 } else { 0.45 };
                    let glute_back = if rz < 0.0 { -hips_s * 0.045 * w } else { 0.0 };
                    dz += rz * scale * z_mult + glute_back;
                    disp_weight = disp_weight.max(w);
                }
            }

            // 4. Thighs (Cylindrical X/Z expansion around L/R femur axes + arm/hand/back guards).
            if thigh_s.abs() > 1e-4 {
                let is_left = orig[0] <= analysis.spine_x;
                let center = if is_left {
                    analysis.thigh_l
                } else {
                    analysis.thigh_r
                };
                let side_bone = if is_left { thigh_l_id } else { thigh_r_id };
                let y_lo = analysis.thigh_y_min;
                let y_hi = analysis.thigh_y_max.max(analysis.hips_y + 0.02);
                let y_span = (y_hi - y_lo).max(0.16);
                let y_t = ((orig[1] - y_lo) / y_span).clamp(0.0, 1.0);
                // Bell taper: 0 at knee, peaks mid-upper thigh, smoothly blends into hip.
                let v_taper =
                    smoothstep(0.0, 0.30, y_t) * (1.0 - smoothstep(0.78, 1.0, y_t) * 0.55);
                let rx = orig[0] - center[0];
                let rz = orig[2] - center[2];
                let r_cyl = rx.hypot(rz);
                let spatial = wendland_c2(r_cyl / thigh_r_rad) * v_taper;
                let thigh_arm_in = (thigh_sep * 0.5 + analysis.height * 0.068).clamp(0.14, 0.22);
                let thigh_arm_out = thigh_arm_in + (analysis.height * 0.036).clamp(0.05, 0.08);
                let thigh_arm_guard = 1.0
                    - smoothstep(
                        thigh_arm_in,
                        thigh_arm_out,
                        (orig[0] - analysis.spine_x).abs(),
                    );
                let thigh_back_guard = smoothstep(
                    analysis.spine_z - analysis.height * 0.13,
                    analysis.spine_z - analysis.height * 0.075,
                    orig[2],
                );
                let spatial_w = spatial * thigh_arm_guard * thigh_back_guard * spatial_excl_mask;
                let bone_w = match side_bone {
                    Some(bid) => bone_influence(valid_blend, i, &[bid]),
                    None => 0.0,
                };
                let w = if side_bone.is_some() && valid_blend.is_some() {
                    let base = if use_conform {
                        bone_w.max(spatial_w * 0.80) * v_taper
                    } else {
                        bone_w * v_taper
                    };
                    base * bone_excl_mask
                } else {
                    spatial_w
                };
                if w > 1e-4 {
                    // Protect inner-thigh midline from crossing X = spine_x.
                    let midline_dist = (orig[0] - analysis.spine_x).abs();
                    let inner_guard = smoothstep(0.008, 0.032, midline_dist);
                    let is_inner = (is_left && rx > 0.0) || (!is_left && rx < 0.0);
                    let x_mult = if is_inner { 0.45 * inner_guard } else { 1.05 };
                    let scale = thigh_s * 0.85 * w;
                    dx += rx * scale * x_mult;
                    dz += rz * scale * 1.05;
                    disp_weight = disp_weight.max(w);
                }
            }

            (
                from_canonical([orig[0] + dx, orig[1] + dy, orig[2] + dz], is_z_up),
                disp_weight,
            )
        })
        .collect();

    // Assemble output positions and optionally recompute smooth vertex normals from `.ib`.
    let mut positions_f32 = Vec::with_capacity(vcount * 3);
    let mut normals_f32 = Vec::with_capacity(vcount * 3);
    for (i, (pos, _)) in displaced.iter().enumerate() {
        positions_f32.push(pos[0]);
        positions_f32.push(pos[1]);
        positions_f32.push(pos[2]);
        let off = i * POSITION_STRIDE;
        normals_f32.push(read_f32(pos_bytes, off + 12));
        normals_f32.push(read_f32(pos_bytes, off + 16));
        normals_f32.push(read_f32(pos_bytes, off + 20));
    }

    if clamped.recompute_normals && !clamped.is_neutral() && !ib_slices.is_empty() {
        recompute_blended_normals(vcount, &displaced, ib_slices, &mut normals_f32);
    }

    let mut out_buf = pos_bytes.to_vec();
    for i in 0..vcount {
        let off = i * POSITION_STRIDE;
        let p = i * 3;
        out_buf[off..off + 4].copy_from_slice(&positions_f32[p].to_le_bytes());
        out_buf[off + 4..off + 8].copy_from_slice(&positions_f32[p + 1].to_le_bytes());
        out_buf[off + 8..off + 12].copy_from_slice(&positions_f32[p + 2].to_le_bytes());
        out_buf[off + 12..off + 16].copy_from_slice(&normals_f32[p].to_le_bytes());
        out_buf[off + 16..off + 20].copy_from_slice(&normals_f32[p + 1].to_le_bytes());
        out_buf[off + 20..off + 24].copy_from_slice(&normals_f32[p + 2].to_le_bytes());
    }

    (out_buf, positions_f32, normals_f32)
}

fn recompute_blended_normals(
    vcount: usize,
    displaced: &[([f32; 3], f32)],
    ib_slices: &[Vec<u8>],
    normals_f32: &mut [f32],
) {
    let mut accum = vec![[0.0_f32; 3]; vcount];

    let mut add_tri = |i0: usize, i1: usize, i2: usize| {
        if i0 >= vcount || i1 >= vcount || i2 >= vcount {
            return;
        }
        if displaced[i0].1 <= 1e-4 && displaced[i1].1 <= 1e-4 && displaced[i2].1 <= 1e-4 {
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
        for idx in [i0, i1, i2] {
            accum[idx][0] += fnrm[0];
            accum[idx][1] += fnrm[1];
            accum[idx][2] += fnrm[2];
        }
    };

    for ib_bytes in ib_slices {
        let use_u32 = ib_bytes.len() >= 12 && ib_bytes.len() % 12 == 0;
        if use_u32 {
            for tri in ib_bytes.as_chunks::<12>().0 {
                let i0 = u32::from_le_bytes([tri[0], tri[1], tri[2], tri[3]]) as usize;
                let i1 = u32::from_le_bytes([tri[4], tri[5], tri[6], tri[7]]) as usize;
                let i2 = u32::from_le_bytes([tri[8], tri[9], tri[10], tri[11]]) as usize;
                add_tri(i0, i1, i2);
            }
        } else if ib_bytes.len() >= 6 && ib_bytes.len() % 6 == 0 {
            for tri in ib_bytes.as_chunks::<6>().0 {
                let i0 = u16::from_le_bytes([tri[0], tri[1]]) as usize;
                let i1 = u16::from_le_bytes([tri[2], tri[3]]) as usize;
                let i2 = u16::from_le_bytes([tri[4], tri[5]]) as usize;
                add_tri(i0, i1, i2);
            }
        }
    }

    for i in 0..vcount {
        let w = displaced[i].1;
        if w <= 1e-4 {
            continue;
        }
        let n = accum[i];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len <= 1e-6 {
            continue;
        }
        let mut nx = n[0] / len;
        let mut ny = n[1] / len;
        let mut nz = n[2] / len;
        let p = i * 3;
        let ox = normals_f32[p];
        let oy = normals_f32[p + 1];
        let oz = normals_f32[p + 2];
        // Align winding polarity with original normal so cel-shading never flips inside-out.
        if nx * ox + ny * oy + nz * oz < 0.0 {
            nx = -nx;
            ny = -ny;
            nz = -nz;
        }
        let blend = (w * 0.75).clamp(0.0, 0.75);
        let bx = ox * (1.0 - blend) + nx * blend;
        let by = oy * (1.0 - blend) + ny * blend;
        let bz = oz * (1.0 - blend) + nz * blend;
        let blen = (bx * bx + by * by + bz * bz).sqrt();
        if blen > 1e-6 {
            normals_f32[p] = bx / blen;
            normals_f32[p + 1] = by / blen;
            normals_f32[p + 2] = bz / blen;
        }
    }
}

fn encode_f32_slice_b64(vals: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(vals.len() * 4);
    for v in vals {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(&bytes)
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
    let candidates = scan_position_targets(mod_root);
    let mut out = Vec::new();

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
                    .and_then(|rel| fs::read(mod_root.join(rel)).ok());
                let ib_slices: Vec<Vec<u8>> = cand
                    .paired_ib_rels
                    .iter()
                    .filter_map(|rel| fs::read(mod_root.join(rel)).ok())
                    .collect();
                let analysis = analyze_mesh_regions(&pos_bytes, blend_bytes.as_deref(), z_up);
                let built = CachedMeshSource {
                    pos_bytes,
                    blend_bytes,
                    ib_slices,
                    analysis,
                };
                if let Ok(mut g) = preview_cache().lock() {
                    g.insert(cache_key, built.clone());
                }
                built
            }
        };
        let (_, positions_f32, normals_f32) = deform_position_buffer(
            &source.pos_bytes,
            source.blend_bytes.as_deref(),
            &source.ib_slices,
            params,
            &source.analysis,
            z_up,
        );
        out.push(BodyShapePreviewMesh {
            rel_path: cand.rel_path,
            vertex_count: cand.vertex_count as u32,
            positions_b64: encode_f32_slice_b64(&positions_f32),
            normals_b64: encode_f32_slice_b64(&normals_f32),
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

/// Applies Body Shape deformation atomically to selected `Position*.buf` targets
/// (overwrite with write-once `.bodyshape.bak`, or optional non-destructive hotkey variant sidecar).
pub fn apply_body_shape(
    mod_root: &Path,
    game_type: GameType,
    target_rel_paths: &[String],
    params: &BodyShapeParams,
) -> Result<BodyShapeApplyResult, AppError> {
    if !is_supported_game(game_type) {
        return Err(AppError::Validation(
            "Body Shape currently supports GIMI, SRMI, ZZMI, and HIMI only.".into(),
        ));
    }
    let clamped = params.clamped();
    if clamped.is_neutral() {
        let rev = revert_body_shape(mod_root)?;
        return Ok(BodyShapeApplyResult {
            applied: rev.restored,
            skipped: 0,
            failed: rev.failed,
            errors: rev.errors,
            warnings: Vec::new(),
        });
    }

    let z_up = is_z_up_game(game_type);
    let is_variant_mode = clamped.variant_mode;
    if !is_variant_mode {
        remove_resource_variant_sidecar(mod_root, BODY_SHAPE_VARIANT_INI, BODY_SHAPE_VARIANT_DIR);
    }
    let selected: BTreeSet<&str> = target_rel_paths.iter().map(String::as_str).collect();
    let candidates = scan_position_targets(mod_root);
    let mut result = BodyShapeApplyResult::default();
    let mut variant_styled_map: BTreeMap<String, String> = BTreeMap::new();

    for cand in candidates {
        if !selected.contains(cand.rel_path.as_str()) {
            result.skipped += 1;
            continue;
        }
        let bak = backup_path_for(&cand.abs_path);
        let src_path = if bak.is_file() { &bak } else { &cand.abs_path };
        if !is_variant_mode && !bak.is_file() {
            if let Err(e) = fs::copy(&cand.abs_path, &bak) {
                result.failed += 1;
                result
                    .errors
                    .push(format!("Backup failed for {}: {e}", cand.rel_path));
                continue;
            }
        }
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
        let blend_abs = cand.paired_blend_rel.as_ref().map(|rel| mod_root.join(rel));
        let blend_src_path = blend_abs.as_ref().map(|p| {
            let b_bak = backup_path_for(p);
            if b_bak.is_file() {
                b_bak
            } else {
                p.clone()
            }
        });
        let blend_bytes = blend_src_path
            .as_ref()
            .and_then(|src_p| fs::read(src_p).ok());
        let ib_slices: Vec<Vec<u8>> = cand
            .paired_ib_rels
            .iter()
            .filter_map(|rel| fs::read(mod_root.join(rel)).ok())
            .collect();
        let analysis = analyze_mesh_regions(&pos_bytes, blend_bytes.as_deref(), z_up);
        let (out_buf, _, _) = deform_position_buffer(
            &pos_bytes,
            blend_bytes.as_deref(),
            &ib_slices,
            &clamped,
            &analysis,
            z_up,
        );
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
        if let Err(e) = write_atomic(&out_path, &out_buf) {
            result.failed += 1;
            result
                .errors
                .push(format!("Write failed for {}: {e}", cand.rel_path));
            continue;
        }
        if is_variant_mode {
            variant_styled_map.insert(
                cand.rel_path.clone(),
                variant_asset_filename(&cand.rel_path, "buf"),
            );
        }

        if clamped.chest_jiggle > 0 {
            if let (Some(blend_rel), Some(b_abs), Some(bb)) = (
                cand.paired_blend_rel.as_ref(),
                blend_abs.as_ref(),
                blend_bytes.as_ref(),
            ) {
                match boost_chest_jiggle_blend_buffer(
                    &pos_bytes,
                    bb,
                    &analysis,
                    clamped.chest_jiggle,
                    z_up,
                ) {
                    Some(out_blend) => {
                        let b_bak = backup_path_for(b_abs);
                        if !is_variant_mode && !b_bak.is_file() {
                            if let Err(e) = fs::copy(b_abs, &b_bak) {
                                result.warnings.push(format!(
                                    "Blend backup failed for {blend_rel}: {e}"
                                ));
                            }
                        }
                        let b_out_path = if is_variant_mode {
                            variant_asset_path(
                                mod_root,
                                BODY_SHAPE_VARIANT_DIR,
                                blend_rel,
                                "buf",
                            )
                            .ok()
                        } else if b_bak.is_file() {
                            Some(b_abs.clone())
                        } else {
                            None
                        };
                        if let Some(target_b_path) = b_out_path {
                            if let Err(e) = write_atomic(&target_b_path, &out_blend) {
                                result.warnings.push(format!(
                                    "Blend jiggle write failed for {blend_rel}: {e}"
                                ));
                            } else if is_variant_mode {
                                variant_styled_map.insert(
                                    blend_rel.clone(),
                                    variant_asset_filename(blend_rel, "buf"),
                                );
                            }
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
        result.applied += 1;
    }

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
        invalidate_preview_cache();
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
    let mut result = BodyShapeRevertResult::default();
    let mut backups = Vec::new();

    for entry in WalkDir::new(mod_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
    {
        if !entry.file_type().is_file() || entry.file_type().is_symlink() {
            continue;
        }
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(BODY_SHAPE_BACKUP_SUFFIX) {
            backups.push(path.to_path_buf());
        }
    }

    for bak_path in backups {
        let Some(name) = bak_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(orig_name) = name.strip_suffix(BODY_SHAPE_BACKUP_SUFFIX) else {
            continue;
        };
        let orig_path = bak_path.with_file_name(orig_name);
        if let Err(e) = fs::rename(&bak_path, &orig_path) {
            result.failed += 1;
            result
                .errors
                .push(format!("Restore failed for {orig_name}: {e}"));
            continue;
        }
        result.restored += 1;
    }

    if remove_resource_variant_sidecar(mod_root, BODY_SHAPE_VARIANT_INI, BODY_SHAPE_VARIANT_DIR) {
        result.restored += 1;
    }

    let meta_path = mod_root.join(BODY_SHAPE_META_FILENAME);
    if meta_path.is_file() {
        if let Err(e) = fs::remove_file(&meta_path) {
            result.errors.push(format!(
                "Cleanup failed for {BODY_SHAPE_META_FILENAME}: {e}"
            ));
        }
    }

    invalidate_preview_cache();
    Ok(result)
}
