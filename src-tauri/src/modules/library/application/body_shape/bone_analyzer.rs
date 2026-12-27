//! Pure-Rust automatic anatomical bone-centroid and L/R symmetry detector from
//! `Position.buf` (stride 40 or EFMI stride 16) + `Blend.buf` (stride 32 or EFMI stride 12).
//! Zero hardcoded Bone IDs; handles full, headless, kneeless, and tall-headgear meshes.

use super::{BodyShapeDetectMode, BodyShapeRegionInfo, EFMI_BLEND_STRIDE};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub(crate) struct BoneCentroid {
    pub id: i32,
    pub count: usize,
    pub center: [f32; 3],
    pub y_norm: f32,
    pub x_width: f32,
    pub y_min: f32,
    pub y_max: f32,
}

#[derive(Debug, Clone)]
pub(crate) struct MeshRegionAnalysis {
    pub info: BodyShapeRegionInfo,
    pub is_fragment: bool,
    pub has_upper_torso: bool,
    pub y_min: f32,
    pub y_max: f32,
    pub bone_centroids: Vec<(i32, [f32; 3])>,
    pub arm_bones: Vec<i32>,
    pub back_bones: Vec<i32>,
    pub thigh_l_bones: Vec<i32>,
    pub thigh_r_bones: Vec<i32>,
    pub height: f32,
    pub spine_x: f32,
    pub spine_z: f32,
    pub chest_l: [f32; 3],
    pub chest_r: [f32; 3],
    pub chest_radius: f32,
    pub waist_y: f32,
    pub hips_y: f32,
    pub hips_center: [f32; 3],
    pub thigh_l: [f32; 3],
    pub thigh_r: [f32; 3],
    pub thigh_y_min: f32,
    pub thigh_y_max: f32,
    /// Pre-thicc curvature damping (`0.72..=1.0`) for positive bust expansion on already-large rigs.
    pub bust_damping: f32,
    /// Pre-thicc curvature damping (`0.74..=1.0`) for positive hip/thigh expansion on already-wide rigs.
    pub hip_damping: f32,
}

impl MeshRegionAnalysis {
    /// Aligns a companion clothing/leg buffer (e.g. EFMI jacket/skirt/corset `ComponentN_VB0`
    /// or ZZMI `LegsPosition.buf`) to the primary torso mesh's exact anatomical frame so skin
    /// and outer garments deform in 1:1 lockstep with zero clipping.
    pub(crate) fn inherit_primary_frame(&mut self, primary: &MeshRegionAnalysis) {
        self.height = primary.height;
        self.spine_x = primary.spine_x;
        self.spine_z = primary.spine_z;
        self.chest_l = primary.chest_l;
        self.chest_r = primary.chest_r;
        self.chest_radius = primary.chest_radius;
        self.waist_y = primary.waist_y;
        self.hips_y = primary.hips_y;
        self.hips_center = primary.hips_center;
        self.bust_damping = primary.bust_damping;
        self.hip_damping = primary.hip_damping;
        // Re-filter companion arm_bones & back_bones against the primary torso frame so
        // A-pose arms/sleeves/gloves/cannons & head/hair stay 100% frozen (Belle, Flourite,
        // Perlica, Ember), while central torso corsets/jackets/skirts (|x| < 0.15) stay unlocked!
        let unit_scale = if primary.height > 20.0 {
            100.0_f32
        } else {
            1.0_f32
        };
        let primary_chest_y = (primary.chest_l[1] + primary.chest_r[1]) * 0.5;
        let chest_sep = (primary.chest_r[0] - primary.chest_l[0]).abs();
        let arm_x_thresh = (chest_sep * 0.5 + primary.height * 0.032)
            .clamp(0.115 * unit_scale, 0.155 * unit_scale);
        let lower_arm_x_thresh =
            (primary.height * 0.115).clamp(0.175 * unit_scale, 0.195 * unit_scale);
        let upper_arm_y_cutoff = primary.hips_y + primary.height * 0.07;
        let head_y_floor = primary_chest_y + primary.height * 0.055;
        let core_bones: Vec<i32> = self
            .info
            .chest_bones
            .iter()
            .chain(self.info.waist_bones.iter())
            .chain(self.info.hips_bones.iter())
            .chain(self.info.thigh_bones.iter())
            .copied()
            .collect();
        if !self.bone_centroids.is_empty() {
            self.arm_bones = self
                .bone_centroids
                .iter()
                .filter(|(id, c)| {
                    if core_bones.contains(id) || c[1] > head_y_floor + primary.height * 0.10 {
                        return false;
                    }
                    let rx = (c[0] - primary.spine_x).abs();
                    if c[1] >= upper_arm_y_cutoff {
                        rx > arm_x_thresh
                    } else {
                        rx > lower_arm_x_thresh
                    }
                })
                .map(|(id, _)| *id)
                .collect();
            self.back_bones = self
                .bone_centroids
                .iter()
                .filter(|(id, c)| {
                    if core_bones.contains(id) || self.arm_bones.contains(id) {
                        return false;
                    }
                    c[1] > head_y_floor || c[2] < primary.spine_z - primary.height * 0.075
                })
                .map(|(id, _)| *id)
                .collect();
        }
        if self.info.thigh_bones.is_empty() {
            self.thigh_l = primary.thigh_l;
            self.thigh_r = primary.thigh_r;
            self.thigh_y_min = primary.thigh_y_min;
            self.thigh_y_max = primary.thigh_y_max;
        }
        if !self.has_upper_torso {
            self.info.chest_bones.clear();
        }
    }
}

use super::read_f32;

#[inline]
fn read_i32(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_u16(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

/// Detects the embedded 32-byte `BLENDWEIGHT + BLENDINDICES` byte offset inside a Combined
/// DrawVB (`stride = 84 | 92 | 96 | 100`) by sampling vertices and validating `sum(weights) ≈ 1.0`.
/// Checks `stride - 32` first (`[Pos40 | TC | Blend32]`), then offset `40` (`[Pos40 | Blend32 | TC]`).
pub(crate) fn detect_embedded_blend_offset(pos_bytes: &[u8], pos_stride: usize) -> Option<usize> {
    if !super::is_combined_draw_vb_stride(pos_stride) || pos_bytes.len() < pos_stride * 8 {
        return None;
    }
    let vcount = pos_bytes.len() / pos_stride;
    let step = (vcount / 64).max(1);
    for cand_off in [pos_stride - super::BLEND_STRIDE, super::POSITION_STRIDE] {
        if cand_off + super::BLEND_STRIDE > pos_stride {
            continue;
        }
        let mut checked = 0_usize;
        let mut valid = 0_usize;
        for vi in (0..vcount).step_by(step).take(64) {
            let off = vi * pos_stride + cand_off;
            let w0 = read_f32(pos_bytes, off);
            let w1 = read_f32(pos_bytes, off + 4);
            let w2 = read_f32(pos_bytes, off + 8);
            let w3 = read_f32(pos_bytes, off + 12);
            let b0 = read_i32(pos_bytes, off + 16);
            let b1 = read_i32(pos_bytes, off + 20);
            let b2 = read_i32(pos_bytes, off + 24);
            let b3 = read_i32(pos_bytes, off + 28);
            checked += 1;
            let ws_ok = [w0, w1, w2, w3]
                .iter()
                .all(|w| w.is_finite() && (-0.01..=1.05).contains(w));
            let sum = w0 + w1 + w2 + w3;
            let bs_ok = [b0, b1, b2, b3].iter().all(|&b| (0..=512).contains(&b));
            if ws_ok && (0.80..=1.20).contains(&sum) && bs_ok {
                valid += 1;
            }
        }
        if checked > 0 && valid * 100 >= checked * 70 {
            return Some(cand_off);
        }
    }
    None
}

/// Extracts a tightly-packed stride-32 `Blend` byte slice from an interleaved Combined DrawVB,
/// returning `(packed_blend_bytes, byte_offset_inside_vertex)`.
pub(crate) fn extract_embedded_blend(
    pos_bytes: &[u8],
    pos_stride: usize,
) -> Option<(Vec<u8>, usize)> {
    let blend_off = detect_embedded_blend_offset(pos_bytes, pos_stride)?;
    let vcount = pos_bytes.len() / pos_stride;
    let mut packed = Vec::with_capacity(vcount * super::BLEND_STRIDE);
    for vi in 0..vcount {
        let off = vi * pos_stride + blend_off;
        packed.extend_from_slice(&pos_bytes[off..off + super::BLEND_STRIDE]);
    }
    Some((packed, blend_off))
}

/// Decodes 4 `(weight, bone_id)` pairs from either stride-32 (`f32x4 + i32x4`) or
/// EFMI stride-12 (`u16x4 UNORM + u8x4`) blend buffers.
#[inline]
pub(crate) fn read_blend_weights_and_ids(
    bd: &[u8],
    v_idx: usize,
    blend_stride: usize,
) -> ([f32; 4], [i32; 4]) {
    let off = v_idx * blend_stride;
    if blend_stride == EFMI_BLEND_STRIDE {
        let inv = 1.0_f32 / 65535.0;
        let ws = [
            read_u16(bd, off) as f32 * inv,
            read_u16(bd, off + 2) as f32 * inv,
            read_u16(bd, off + 4) as f32 * inv,
            read_u16(bd, off + 6) as f32 * inv,
        ];
        let bs = [
            bd[off + 8] as i32,
            bd[off + 9] as i32,
            bd[off + 10] as i32,
            bd[off + 11] as i32,
        ];
        (ws, bs)
    } else {
        let ws = [
            read_f32(bd, off),
            read_f32(bd, off + 4),
            read_f32(bd, off + 8),
            read_f32(bd, off + 12),
        ];
        let bs = [
            read_i32(bd, off + 16),
            read_i32(bd, off + 20),
            read_i32(bd, off + 24),
            read_i32(bd, off + 28),
        ];
        (ws, bs)
    }
}

#[allow(clippy::too_many_arguments)]
fn find_symmetric_pair(
    bones: &[BoneCentroid],
    y_lo: f32,
    y_hi: f32,
    x_lo: f32,
    x_hi: f32,
    spine_x: f32,
    spine_z: f32,
    front_min_dz: Option<f32>,
    back_min_dz: Option<f32>,
    min_abs_y: Option<f32>,
    target_y: Option<f32>,
    exclude_ids: &[i32],
    unit_scale: f32,
) -> Option<(BoneCentroid, BoneCentroid)> {
    let max_x_width = 0.42 * unit_scale;
    let cands: Vec<&BoneCentroid> = bones
        .iter()
        .filter(|b| {
            let rx = (b.center[0] - spine_x).abs();
            !exclude_ids.contains(&b.id)
                && b.y_norm >= y_lo
                && b.y_norm <= y_hi
                && rx >= x_lo
                && rx <= x_hi
                && b.x_width < max_x_width
                && front_min_dz.is_none_or(|min_dz| b.center[2] > spine_z + min_dz)
                && back_min_dz.is_none_or(|min_dz| b.center[2] >= spine_z + min_dz)
                && min_abs_y.is_none_or(|min_y| b.center[1] >= min_y)
        })
        .collect();

    let mut best: Option<(BoneCentroid, BoneCentroid)> = None;
    let mut best_score = f32::NEG_INFINITY;

    for i in 0..cands.len() {
        for j in (i + 1)..cands.len() {
            let a = cands[i];
            let b = cands[j];
            let ax = a.center[0] - spine_x;
            let bx = b.center[0] - spine_x;
            if ax * bx >= 0.0 {
                continue;
            }
            let dy = (a.y_norm - b.y_norm).abs();
            let dx = (ax.abs() - bx.abs()).abs() / unit_scale;
            let dz = (a.center[2] - b.center[2]).abs() / unit_scale;
            let (max_dy, max_dz) = if front_min_dz.is_some() {
                (0.035, 0.035)
            } else {
                (0.08, 0.085)
            };
            if dy > max_dy || dx > 0.055 || dz > max_dz {
                continue;
            }
            let cnt_min = a.count.min(b.count) as f32;
            let cnt_max = a.count.max(b.count).max(1) as f32;
            let cnt_ratio = cnt_min / cnt_max;
            let count_score = ((a.count + b.count) as f32).min(6000.0) * cnt_ratio;
            let mut score = count_score - (dy * 1500.0 + dx * 2000.0 + dz * 1200.0);
            if front_min_dz.is_some() {
                let avg_z = (a.center[2] + b.center[2]) * 0.5;
                score += ((avg_z - spine_z) / unit_scale) * 3200.0;
            }
            if let Some(ty) = target_y {
                let avg_y = (a.center[1] + b.center[1]) * 0.5;
                let y_err = ((avg_y - ty) / unit_scale).abs();
                score -= y_err * 3200.0;
            }
            if score > best_score {
                best_score = score;
                let (left, right) = if ax < bx {
                    (a.clone(), b.clone())
                } else {
                    (b.clone(), a.clone())
                };
                best = Some((left, right));
            }
        }
    }
    best
}

/// Maps native mesh coordinates into canonical Y-Up (+Y up, +Z front, X left/right).
/// ZZMI & EFMI use Z-Up (matching `webGpuEngine.ts` `rotation.x = -PI/2`), so `(x, y, z) -> (x, z, -y)`.
#[inline]
pub(crate) fn to_canonical(p: [f32; 3], is_z_up: bool) -> [f32; 3] {
    crate::modules::library::application::mod_profile::primitives::to_canonical_yup(p, is_z_up)
}

/// Inverse of `to_canonical`: maps canonical Y-Up coordinates back to native buffer axes.
#[inline]
pub(crate) fn from_canonical(c: [f32; 3], is_z_up: bool) -> [f32; 3] {
    crate::modules::library::application::mod_profile::primitives::from_canonical_yup(c, is_z_up)
}

/// Convenience wrapper for standard stride-40 `Position.buf` + stride-32 `Blend.buf`.
#[cfg(test)]
pub(crate) fn analyze_mesh_regions(
    pos_bytes: &[u8],
    blend_bytes: Option<&[u8]>,
    is_z_up: bool,
) -> MeshRegionAnalysis {
    analyze_mesh_regions_with_strides(
        pos_bytes,
        super::POSITION_STRIDE,
        blend_bytes,
        super::BLEND_STRIDE,
        is_z_up,
    )
}

/// Computes anatomical bone assignments and region anchors from raw position + optional blend buffers
/// with explicit strides (40/32 for GIMI/SRMI/ZZMI/HIMI, 16/12 for EFMI).
pub(crate) fn analyze_mesh_regions_with_strides(
    pos_bytes: &[u8],
    pos_stride: usize,
    blend_bytes: Option<&[u8]>,
    blend_stride: usize,
    is_z_up: bool,
) -> MeshRegionAnalysis {
    let vcount = if pos_stride >= 12 {
        pos_bytes.len() / pos_stride
    } else {
        0
    };
    let mut y_min = f32::INFINITY;
    let mut y_max = f32::NEG_INFINITY;
    let mut x_sum = 0.0_f64;
    let mut z_sum = 0.0_f64;
    let mut valid_n = 0_usize;

    for i in 0..vcount {
        let off = i * pos_stride;
        let [x, y, z] = to_canonical(
            [
                read_f32(pos_bytes, off),
                read_f32(pos_bytes, off + 4),
                read_f32(pos_bytes, off + 8),
            ],
            is_z_up,
        );
        if x.is_finite()
            && y.is_finite()
            && z.is_finite()
            && x.abs() < 500.0
            && y.abs() < 500.0
            && z.abs() < 500.0
        {
            if y < y_min {
                y_min = y;
            }
            if y > y_max {
                y_max = y;
            }
            x_sum += x as f64;
            z_sum += z as f64;
            valid_n += 1;
        }
    }

    if valid_n == 0 || !y_min.is_finite() || !y_max.is_finite() {
        y_min = 0.0;
        y_max = 1.65;
    }
    let raw_height = (y_max - y_min).max(0.25);
    // Support cm-scale meshes cleanly while keeping meter-scale meshes at unit_scale = 1.0.
    let unit_scale = if raw_height > 15.0 {
        raw_height / 1.65
    } else {
        1.0
    };
    let y_min_m = y_min / unit_scale;
    let y_max_m = y_max / unit_scale;
    let raw_h_m = raw_height / unit_scale;

    // Shield/weapon-proof torso midline X: prefer median X of central vertices (`|x| < 0.22m`)
    // so asymmetric left-hand shields/gauntlets/weapons (e.g. ZZMI Caesar) never skew spine_x.
    let mut all_xs: Vec<f32> = Vec::new();
    let mut central_xs: Vec<f32> = Vec::new();
    let step_x = (vcount / 4096).max(1);
    for i in (0..vcount).step_by(step_x) {
        let off = i * pos_stride;
        let [x, y, z] = to_canonical(
            [
                read_f32(pos_bytes, off),
                read_f32(pos_bytes, off + 4),
                read_f32(pos_bytes, off + 8),
            ],
            is_z_up,
        );
        if x.is_finite() && y.is_finite() && z.is_finite() && x.abs() < 500.0 {
            all_xs.push(x);
            if x.abs() < 0.22 * unit_scale {
                central_xs.push(x);
            }
        }
    }
    all_xs.sort_by(|a, b| a.total_cmp(b));
    central_xs.sort_by(|a, b| a.total_cmp(b));
    let median_slice = |xs: &[f32]| -> f32 {
        let mid = xs.len() / 2;
        if xs.len().is_multiple_of(2) {
            (xs[mid - 1] + xs[mid]) * 0.5
        } else {
            xs[mid]
        }
    };
    let median_all_x = if !all_xs.is_empty() {
        median_slice(&all_xs)
    } else if valid_n > 0 {
        (x_sum / valid_n as f64) as f32
    } else {
        0.0
    };
    let is_offcenter_weapon = !all_xs.is_empty()
        && central_xs.len() * 5 < all_xs.len()
        && median_all_x.abs() > 0.16 * unit_scale;
    let fallback_x = if central_xs.len() >= (all_xs.len() / 6).max(16) {
        median_slice(&central_xs)
    } else {
        median_all_x
    };

    // Detect isolated head/hair/hat (above neck), shoe/ankle (below thighs), or handheld off-center weapon fragments.
    // Keep torso/jacket/corset/skirt/holster/leg clothing components (`y_min_m <= 1.22 && y_max_m >= 0.48`)!
    let is_fragment = y_min_m > 1.22 || y_max_m < 0.48 || is_offcenter_weapon;
    let has_upper_torso = !is_fragment && y_max_m >= 1.02;
    let is_floor_anchored = y_min_m < 0.18;
    let is_headless_or_cropped = !is_fragment && (y_max_m <= 1.50 || y_min_m >= 0.16);

    // Estimate anatomical stature (protected against headless/kneeless clipping and tall bunny ears).
    let mut anat_height = if is_headless_or_cropped {
        raw_h_m.clamp(1.42, 1.72) * unit_scale
    } else {
        raw_h_m.clamp(1.15, 1.85) * unit_scale
    };
    if raw_height < 0.8 * unit_scale && !is_headless_or_cropped {
        anat_height = raw_height;
    }

    // Compute median torso Z (excluding trailing hair/weapons) for reliable SpatialFallback guards.
    let mut core_zs: Vec<f32> = Vec::new();
    let step_z = (vcount / 2048).max(1);
    for i in (0..vcount).step_by(step_z) {
        let off = i * pos_stride;
        let [x, y, z] = to_canonical(
            [
                read_f32(pos_bytes, off),
                read_f32(pos_bytes, off + 4),
                read_f32(pos_bytes, off + 8),
            ],
            is_z_up,
        );
        if x.is_finite()
            && y.is_finite()
            && z.is_finite()
            && (x - fallback_x).abs() < 0.16 * unit_scale
            && y >= y_min + raw_height * 0.35
            && y <= y_min + raw_height * 0.85
        {
            core_zs.push(z);
        }
    }
    core_zs.sort_by(|a, b| a.total_cmp(b));
    let fallback_z = if !core_zs.is_empty() {
        core_zs[core_zs.len() / 2]
    } else if valid_n > 0 {
        (z_sum / valid_n as f64) as f32
    } else {
        0.05 * unit_scale
    };

    let lat_chest = (anat_height * 0.045).clamp(0.025 * unit_scale, 0.085 * unit_scale);
    let lat_thigh = (anat_height * 0.048).clamp(0.028 * unit_scale, 0.09 * unit_scale);
    let chest_y_fb = if is_headless_or_cropped {
        y_max - anat_height * 0.14
    } else {
        y_min + raw_height * 0.72
    };

    let mut fallback = MeshRegionAnalysis {
        info: BodyShapeRegionInfo {
            detected_mode: BodyShapeDetectMode::SpatialFallback,
            chest_bones: Vec::new(),
            waist_bones: Vec::new(),
            hips_bones: Vec::new(),
            thigh_bones: Vec::new(),
        },
        is_fragment,
        has_upper_torso,
        y_min,
        y_max,
        bone_centroids: Vec::new(),
        arm_bones: Vec::new(),
        back_bones: Vec::new(),
        thigh_l_bones: Vec::new(),
        thigh_r_bones: Vec::new(),
        height: anat_height,
        spine_x: fallback_x,
        spine_z: fallback_z,
        chest_l: [
            fallback_x - lat_chest,
            chest_y_fb,
            fallback_z + anat_height * 0.055,
        ],
        chest_r: [
            fallback_x + lat_chest,
            chest_y_fb,
            fallback_z + anat_height * 0.055,
        ],
        chest_radius: (anat_height * 0.072).clamp(0.045 * unit_scale, 0.118 * unit_scale),
        waist_y: chest_y_fb - anat_height * 0.09,
        hips_y: chest_y_fb - anat_height * 0.19,
        hips_center: [fallback_x, chest_y_fb - anat_height * 0.19, fallback_z],
        thigh_l: [
            fallback_x - lat_thigh,
            chest_y_fb - anat_height * 0.30,
            fallback_z,
        ],
        thigh_r: [
            fallback_x + lat_thigh,
            chest_y_fb - anat_height * 0.30,
            fallback_z,
        ],
        thigh_y_min: (chest_y_fb - anat_height * 0.45).max(y_min),
        thigh_y_max: chest_y_fb - anat_height * 0.19,
        bust_damping: 1.0,
        hip_damping: 1.0,
    };

    if is_fragment {
        return fallback;
    }

    let Some(bd) = blend_bytes.filter(|b| blend_stride > 0 && b.len() == vcount * blend_stride)
    else {
        return fallback;
    };

    // Accumulate per-bone weighted centroids across ALL 4 weight slots (not just slot 0).
    struct Acc {
        sx: f64,
        sy: f64,
        sz: f64,
        w_sum: f64,
        n: usize,
        x0: f32,
        x1: f32,
        y0: f32,
        y1: f32,
    }
    let mut accs: HashMap<i32, Acc> = HashMap::new();
    for i in 0..vcount {
        let poff = i * pos_stride;
        let [x, y, z] = to_canonical(
            [
                read_f32(pos_bytes, poff),
                read_f32(pos_bytes, poff + 4),
                read_f32(pos_bytes, poff + 8),
            ],
            is_z_up,
        );
        if !(x.is_finite()
            && y.is_finite()
            && z.is_finite()
            && x.abs() < 500.0
            && y.abs() < 500.0
            && z.abs() < 500.0)
        {
            continue;
        }
        let (ws, bs) = read_blend_weights_and_ids(bd, i, blend_stride);
        for k in 0..4 {
            let w = ws[k];
            let b = bs[k];
            if w >= 0.25 && (0..512).contains(&b) {
                let entry = accs.entry(b).or_insert(Acc {
                    sx: 0.0,
                    sy: 0.0,
                    sz: 0.0,
                    w_sum: 0.0,
                    n: 0,
                    x0: f32::INFINITY,
                    x1: f32::NEG_INFINITY,
                    y0: f32::INFINITY,
                    y1: f32::NEG_INFINITY,
                });
                let wf = w as f64;
                entry.sx += x as f64 * wf;
                entry.sy += y as f64 * wf;
                entry.sz += z as f64 * wf;
                entry.w_sum += wf;
                entry.n += 1;
                if x < entry.x0 {
                    entry.x0 = x;
                }
                if x > entry.x1 {
                    entry.x1 = x;
                }
                if y < entry.y0 {
                    entry.y0 = y;
                }
                if y > entry.y1 {
                    entry.y1 = y;
                }
            }
        }
    }

    let min_bone_verts = (vcount / 800).clamp(12, 40);
    let bones: Vec<BoneCentroid> = accs
        .into_iter()
        .filter(|(_, a)| a.n >= min_bone_verts && a.w_sum > 1e-4)
        .map(|(id, a)| {
            let cx = (a.sx / a.w_sum) as f32;
            let cy = (a.sy / a.w_sum) as f32;
            let cz = (a.sz / a.w_sum) as f32;
            BoneCentroid {
                id,
                count: a.n,
                center: [cx, cy, cz],
                y_norm: (cy - y_min) / raw_height,
                x_width: a.x1 - a.x0,
                y_min: a.y0,
                y_max: a.y1,
            }
        })
        .collect();

    // Estimate spine X and Z from major centered torso bones (vertex-count weighted so tiny
    // front zipper/button bones never skew spine_z forward into the chest).
    let spine_y_lo = if is_headless_or_cropped { 0.30 } else { 0.44 };
    let spine_y_hi = if is_headless_or_cropped { 0.90 } else { 0.78 };
    let mut mid_x_weighted: Vec<(f32, usize)> = bones
        .iter()
        .filter(|b| {
            (spine_y_lo..=spine_y_hi).contains(&b.y_norm)
                && (b.center[0] - fallback_x).abs() < 0.06 * unit_scale
        })
        .map(|b| (b.center[0], b.count))
        .collect();
    mid_x_weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let spine_x = if mid_x_weighted.is_empty() {
        fallback_x
    } else {
        let total_w: usize = mid_x_weighted.iter().map(|(_, c)| *c).sum();
        let half = total_w / 2;
        let mut acc_w = 0_usize;
        let mut picked = mid_x_weighted[mid_x_weighted.len() / 2].0;
        for &(val, c) in &mid_x_weighted {
            acc_w += c;
            if acc_w >= half {
                picked = val;
                break;
            }
        }
        picked
    };

    let mut mid_z_weighted: Vec<(f32, usize)> = bones
        .iter()
        .filter(|b| {
            (spine_y_lo..=spine_y_hi).contains(&b.y_norm)
                && (b.center[0] - spine_x).abs() < 0.05 * unit_scale
        })
        .map(|b| (b.center[2], b.count))
        .collect();
    mid_z_weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let spine_z = if mid_z_weighted.is_empty() {
        fallback_z
    } else {
        // Vertex-count weighted 60th percentile rejects rear trailing hair/capes AND tiny front zipper buttons.
        let total_w: usize = mid_z_weighted.iter().map(|(_, c)| *c).sum();
        let target = (total_w * 3) / 5;
        let mut acc_w = 0_usize;
        let mut picked = mid_z_weighted[(mid_z_weighted.len() * 2) / 3].0;
        for &(val, c) in &mid_z_weighted {
            acc_w += c;
            if acc_w >= target {
                picked = val;
                break;
            }
        }
        picked
    };
    fallback.spine_x = spine_x;
    fallback.spine_z = spine_z;
    fallback.chest_l[2] = spine_z + anat_height * 0.055;
    fallback.chest_r[2] = spine_z + anat_height * 0.055;
    fallback.hips_center[2] = spine_z;
    fallback.thigh_l[2] = spine_z;
    fallback.thigh_r[2] = spine_z;

    let chest_x_lo = (anat_height * 0.015).clamp(0.012 * unit_scale, 0.03 * unit_scale);
    let chest_x_hi = (anat_height * 0.078).clamp(0.06 * unit_scale, 0.125 * unit_scale);
    let chest_front_min = (anat_height * 0.022).clamp(0.022 * unit_scale, 0.055 * unit_scale);

    // Widen Y band on headless/cropped-torso meshes (ZZMI Burnice=0.84, Miyabi=0.84, Belle=0.56, EFMI Endmin=0.91)
    // and tall headgear mods (GIMI Arlecchino bunny ears=0.67). On full-height meshes, keep `chest_y_lo = 0.63`
    // and absolute Y floor so low front cloak tassels (Columbina y=0.90m) or kneecaps (Ardelia y=0.55m) never match chest.
    let (chest_y_lo, chest_y_hi) = if is_headless_or_cropped {
        (if raw_h_m < 0.85 { 0.42 } else { 0.60 }, 0.96)
    } else {
        (0.63, 0.86)
    };
    let thigh_y_hi = if is_headless_or_cropped { 0.72 } else { 0.58 };
    let chest_abs_y_min = if is_floor_anchored {
        if raw_h_m >= 1.56 {
            Some(1.05 * unit_scale)
        } else {
            Some(0.80 * unit_scale)
        }
    } else {
        None
    };
    let thigh_abs_y_min = if is_floor_anchored {
        Some(0.48 * unit_scale)
    } else {
        None
    };

    let min_chest_verts = (vcount / 800).max(16);
    let chest_pair = if has_upper_torso {
        find_symmetric_pair(
            &bones,
            chest_y_lo,
            chest_y_hi,
            chest_x_lo,
            chest_x_hi,
            spine_x,
            spine_z,
            Some(chest_front_min),
            None,
            chest_abs_y_min,
            None,
            &[],
            unit_scale,
        )
        .filter(|(cl, cr)| cl.count >= min_chest_verts && cr.count >= min_chest_verts)
    } else {
        None
    };

    let mut found_any = false;
    let mut chest_exclude: Vec<i32> = Vec::new();
    let mut thigh_y_lo_eff = if is_headless_or_cropped { 0.28 } else { 0.36 };
    let mut thigh_y_hi_eff = thigh_y_hi;
    let mut thigh_target_y: Option<f32> = None;

    if let Some((cl, cr)) = &chest_pair {
        found_any = true;
        fallback.info.chest_bones = vec![cl.id, cr.id];
        chest_exclude.push(cl.id);
        chest_exclude.push(cr.id);
        fallback.chest_l = cl.center;
        fallback.chest_r = cr.center;
        // Lock sternum midline to exact anatomical midpoint of L/R chest bones.
        fallback.spine_x = (cl.center[0] + cr.center[0]) * 0.5;
        let sep = (cr.center[0] - cl.center[0]).abs();
        let max_rad = (anat_height * 0.072).clamp(0.055 * unit_scale, 0.118 * unit_scale);
        fallback.chest_radius = (sep * 0.65).clamp(0.055 * unit_scale, max_rad);

        // Anchor thigh search strictly in anatomical femur band below chest (rejects calves/knees AND chest collisions).
        let cy = (cl.center[1] + cr.center[1]) * 0.5;
        let femur_lo_y = cy - anat_height * 0.42;
        let femur_hi_y = cy - anat_height * 0.16;
        thigh_y_lo_eff = ((femur_lo_y - y_min) / raw_height).clamp(0.18, 0.72);
        thigh_y_hi_eff = ((femur_hi_y - y_min) / raw_height).clamp(thigh_y_lo_eff + 0.06, 0.80);
        thigh_target_y = Some(cy - anat_height * 0.29);
    }

    // Strict femur filter: reject far-rear coat panels (`z < spine_z - 0.10`, forgiving enough for forward-chest
    // spine_z on Black Swan `[8,10]`) and wide skirt bones (`|x| > 0.125`).
    let thigh_pair = find_symmetric_pair(
        &bones,
        thigh_y_lo_eff,
        thigh_y_hi_eff,
        0.035 * unit_scale,
        0.125 * unit_scale,
        fallback.spine_x,
        spine_z,
        None,
        Some(-0.10 * unit_scale),
        thigh_abs_y_min,
        thigh_target_y,
        &chest_exclude,
        unit_scale,
    );

    let thigh_y_norm = if let Some((tl, tr)) = &thigh_pair {
        found_any = true;
        fallback.thigh_l_bones = vec![tl.id];
        fallback.thigh_r_bones = vec![tr.id];
        fallback.info.thigh_bones = vec![tl.id, tr.id];
        fallback.thigh_l = tl.center;
        fallback.thigh_r = tr.center;
        fallback.thigh_y_min = tl.y_min.min(tr.y_min);
        fallback.thigh_y_max = tl.y_max.max(tr.y_max);

        // Collect secondary LOWER femur twist bone pair strictly BELOW primary thigh (never upward
        // into abdomen/pelvis/arm bones like EFMI Xaihi `[18,25]`).
        let mut sec_exclude = chest_exclude.clone();
        sec_exclude.push(tl.id);
        sec_exclude.push(tr.id);
        let prim_x = ((tl.center[0] - fallback.spine_x).abs()
            + (tr.center[0] - fallback.spine_x).abs())
            * 0.5;
        let prim_y = (tl.center[1] + tr.center[1]) * 0.5;
        let sec_y_lo = ((prim_y - anat_height * 0.24 - y_min) / raw_height).clamp(0.22, 0.85);
        let sec_y_hi = ((prim_y - 0.04 * unit_scale - y_min) / raw_height).clamp(0.0, 0.85);
        if sec_y_hi > sec_y_lo + 0.01 {
            if let Some((tl2, tr2)) = find_symmetric_pair(
                &bones,
                sec_y_lo,
                sec_y_hi,
                (prim_x - 0.035 * unit_scale).max(0.035 * unit_scale),
                (prim_x + 0.035 * unit_scale).min(0.125 * unit_scale),
                fallback.spine_x,
                spine_z,
                None,
                Some(-0.10 * unit_scale),
                thigh_abs_y_min,
                None,
                &sec_exclude,
                unit_scale,
            ) {
                if tl2.count >= 40 && tr2.count >= 40 {
                    fallback.thigh_l_bones.push(tl2.id);
                    fallback.thigh_r_bones.push(tr2.id);
                    fallback.info.thigh_bones.push(tl2.id);
                    fallback.info.thigh_bones.push(tr2.id);
                    fallback.thigh_y_min = fallback.thigh_y_min.min(tl2.y_min.min(tr2.y_min));
                    fallback.thigh_y_max = fallback.thigh_y_max.max(tl2.y_max.max(tr2.y_max));
                }
            }
        }
        (tl.y_norm + tr.y_norm) * 0.5
    } else if is_headless_or_cropped {
        0.35
    } else {
        0.43
    };

    let chest_y_norm = chest_pair
        .as_ref()
        .map(|(a, b)| (a.y_norm + b.y_norm) * 0.5)
        .unwrap_or(if is_headless_or_cropped { 0.83 } else { 0.72 });

    // Refine anatomical stature from true chest-to-thigh separation when both are present.
    if let (Some((cl, cr)), Some((tl, tr))) = (&chest_pair, &thigh_pair) {
        let cy = (cl.center[1] + cr.center[1]) * 0.5;
        let ty = (tl.center[1] + tr.center[1]) * 0.5;
        let span = cy - ty;
        if span > 0.25 * unit_scale {
            anat_height = (span / 0.29).clamp(1.15 * unit_scale, 1.88 * unit_scale);
            fallback.height = anat_height;
        }
    }

    // Hips / Pelvis: centered torso/pelvis bone above Thighs & below Chest (allow wider x_width for skirt/cloak pelvis bones).
    let hips_lo = (thigh_y_norm + 0.025).clamp(0.28, 0.66);
    let hips_hi = (thigh_y_norm + 0.30)
        .min(chest_y_norm - 0.04)
        .max(hips_lo + 0.05);
    let ideal_hips_y_norm = (thigh_y_norm + chest_y_norm) * 0.46;
    if let Some(hips_bone) = bones
        .iter()
        .filter(|b| {
            !chest_exclude.contains(&b.id)
                && !fallback.info.thigh_bones.contains(&b.id)
                && b.y_norm >= hips_lo
                && b.y_norm <= hips_hi
                && (b.center[0] - fallback.spine_x).abs() < 0.055 * unit_scale
                && b.center[2] > spine_z - 0.14 * unit_scale
                && b.x_width < 1.45 * unit_scale
        })
        .max_by(|a, b| {
            let score = |x: &BoneCentroid| {
                (x.count as f32).min(8000.0) - (x.y_norm - ideal_hips_y_norm).abs() * 12000.0
            };
            score(a).total_cmp(&score(b))
        })
    {
        found_any = true;
        fallback.info.hips_bones = vec![hips_bone.id];
        fallback.hips_y = hips_bone.center[1];
        fallback.hips_center = hips_bone.center;
    } else if let Some((cl, cr)) = &chest_pair {
        // Anchor spatial hips fallback directly below detected chest rather than raw bounds.
        let cy = (cl.center[1] + cr.center[1]) * 0.5;
        fallback.hips_y = cy - anat_height * 0.19;
        fallback.hips_center = [fallback.spine_x, fallback.hips_y, spine_z];
    }

    // Hybrid Bone + Spatial Cross-Calibration:
    // 1) When `chest_bones` are missing on a BoneGuided rig (e.g. Furina, Columbina, Varesa, Clara,
    //    Xiangling, Ardelia, Xaihi), calibrate spatial chest height from real hips/thigh anchors so
    //    tall hats/veils/ears never shift the spatial chest dome upward.
    if chest_pair.is_none() && (!fallback.info.hips_bones.is_empty() || thigh_pair.is_some()) {
        let est_cy = if !fallback.info.hips_bones.is_empty() {
            fallback.hips_y + anat_height * 0.19
        } else {
            let ty = (fallback.thigh_l[1] + fallback.thigh_r[1]) * 0.5;
            ty + anat_height * 0.29
        };
        let lo = y_min + anat_height * 0.58;
        let hi = (y_max - anat_height * 0.14).max(lo + 0.04 * unit_scale);
        let calibrated_cy = est_cy.clamp(lo, hi);
        let lat = (anat_height * 0.045).clamp(0.025 * unit_scale, 0.085 * unit_scale);
        fallback.chest_l = [
            fallback.spine_x - lat,
            calibrated_cy,
            spine_z + anat_height * 0.048,
        ];
        fallback.chest_r = [
            fallback.spine_x + lat,
            calibrated_cy,
            spine_z + anat_height * 0.048,
        ];
    }
    // 2) When `thigh_bones` are missing on a BoneGuided rig (e.g. EFMI Leavatain, Perlica, Ember,
    //    SRMI Hook), calibrate spatial thigh anchors directly below real chest/hips.
    if thigh_pair.is_none() && (chest_pair.is_some() || !fallback.info.hips_bones.is_empty()) {
        let ref_hips = fallback.hips_y;
        let est_ty = ref_hips - anat_height * 0.10;
        let lat = (anat_height * 0.048).clamp(0.028 * unit_scale, 0.09 * unit_scale);
        fallback.thigh_l = [fallback.spine_x - lat, est_ty, spine_z];
        fallback.thigh_r = [fallback.spine_x + lat, est_ty, spine_z];
        fallback.thigh_y_min = (ref_hips - anat_height * 0.25).max(y_min);
        fallback.thigh_y_max = ref_hips + anat_height * 0.04;
    }

    // Pre-Thicc Curvature Damping: measure base front-chest depth & hip half-width on central torso
    // vertices so already-extreme meshes (Miyabi, Yanagi, Lauma_breast_xl, Sushang) expand smoothly
    // without ballooning or crease pinching while standard rigs remain at 1.0x.
    let chest_y_probe = (fallback.chest_l[1] + fallback.chest_r[1]) * 0.5;
    let mut max_front_chest_dz = 0.0_f32;
    let mut max_hip_half_w = 0.0_f32;
    let probe_step = (vcount / 2048).max(1);
    for i in (0..vcount).step_by(probe_step) {
        let off = i * pos_stride;
        let [x, y, z] = to_canonical(
            [
                read_f32(pos_bytes, off),
                read_f32(pos_bytes, off + 4),
                read_f32(pos_bytes, off + 8),
            ],
            is_z_up,
        );
        if !(x.is_finite() && y.is_finite() && z.is_finite()) {
            continue;
        }
        let rx = (x - fallback.spine_x).abs();
        if (y - chest_y_probe).abs() < anat_height * 0.06 && rx < anat_height * 0.11 {
            let dz = z - spine_z;
            if dz > max_front_chest_dz && dz < anat_height * 0.28 {
                max_front_chest_dz = dz;
            }
        }
        if (y - fallback.hips_y).abs() < anat_height * 0.06
            && rx < anat_height * 0.24
            && (z - spine_z).abs() < anat_height * 0.14
            && rx > max_hip_half_w
        {
            max_hip_half_w = rx;
        }
    }
    let bust_ratio = max_front_chest_dz / anat_height.max(1e-3);
    if bust_ratio > 0.105 {
        let excess = ((bust_ratio - 0.105) / 0.085).clamp(0.0, 1.0);
        fallback.bust_damping = 1.0 - excess * 0.46;
    }
    let hip_ratio = max_hip_half_w / anat_height.max(1e-3);
    if hip_ratio > 0.125 {
        let excess = ((hip_ratio - 0.125) / 0.085).clamp(0.0, 1.0);
        fallback.hip_damping = 1.0 - excess * 0.48;
    }

    let hips_y_norm = (fallback.hips_y - y_min) / raw_height;

    // Waist / Belly: centered Spine bone(s) strictly between Hips and Chest.
    let waist_lo = (hips_y_norm + 0.025).min(chest_y_norm - 0.02);
    let waist_hi_cap = if is_headless_or_cropped { 0.94 } else { 0.78 };
    let waist_hi = (chest_y_norm + 0.025).min(waist_hi_cap);
    let mut waist_cands: Vec<&BoneCentroid> = bones
        .iter()
        .filter(|b| {
            !fallback.info.hips_bones.contains(&b.id)
                && !fallback.info.chest_bones.contains(&b.id)
                && b.y_norm >= waist_lo
                && b.y_norm <= waist_hi
                && (b.center[0] - spine_x).abs() < 0.045 * unit_scale
                && b.center[2] > spine_z - 0.12 * unit_scale
                && b.x_width < 0.45 * unit_scale
        })
        .collect();
    waist_cands.sort_by_key(|cand| std::cmp::Reverse(cand.count));
    if !waist_cands.is_empty() {
        found_any = true;
        fallback.info.waist_bones = waist_cands.iter().take(2).map(|b| b.id).collect();
        fallback.waist_y = waist_cands[0].center[1];
    } else {
        fallback.waist_y =
            (fallback.hips_y + (fallback.chest_l[1] + fallback.chest_r[1]) * 0.5) * 0.5;
    }

    fallback.bone_centroids = bones.iter().map(|b| (b.id, b.center)).collect();
    let chest_y_avg = (fallback.chest_l[1] + fallback.chest_r[1]) * 0.5;
    let head_y_floor = chest_y_avg + anat_height * 0.055;

    // Auto-detect lateral arm/sleeve/hand bones WITHOUT freezing lower-body skirt, coat, or
    // thigh-holster physics bones (`|x| <= 0.185m` in hip/thigh band are skirts/coats; A-pose hands sit at `|x| >= 0.19m`).
    let chest_sep = (fallback.chest_r[0] - fallback.chest_l[0]).abs();
    let arm_x_threshold =
        (chest_sep * 0.5 + anat_height * 0.028).clamp(0.085 * unit_scale, 0.145 * unit_scale);
    let lower_arm_x_threshold = (anat_height * 0.105).clamp(0.175 * unit_scale, 0.19 * unit_scale);
    let core_bones: Vec<i32> = fallback
        .info
        .chest_bones
        .iter()
        .chain(fallback.info.waist_bones.iter())
        .chain(fallback.info.hips_bones.iter())
        .chain(fallback.info.thigh_bones.iter())
        .copied()
        .collect();
    let excl_y_lo = if is_headless_or_cropped { 0.10 } else { 0.24 };
    let excl_y_hi = if is_headless_or_cropped { 0.98 } else { 0.86 };
    let upper_arm_y_cutoff = (fallback.hips_y + anat_height * 0.07).min(y_min + raw_height * 0.62);
    fallback.arm_bones = bones
        .iter()
        .filter(|b| {
            if core_bones.contains(&b.id) || !(excl_y_lo..=excl_y_hi).contains(&b.y_norm) {
                return false;
            }
            let rx = (b.center[0] - fallback.spine_x).abs();
            if b.center[1] >= upper_arm_y_cutoff {
                rx > arm_x_threshold
            } else {
                rx > lower_arm_x_threshold
            }
        })
        .map(|b| b.id)
        .collect();
    // Auto-detect head/hair/crown/chin-bob bones + rear ponytails/capes without freezing rear skirt panels.
    fallback.back_bones = bones
        .iter()
        .filter(|b| {
            if core_bones.contains(&b.id) || fallback.arm_bones.contains(&b.id) {
                return false;
            }
            if b.center[1] > head_y_floor {
                return true;
            }
            if !(excl_y_lo..=excl_y_hi.max(0.90)).contains(&b.y_norm) {
                return false;
            }
            if b.center[1] >= fallback.waist_y {
                b.center[2] < spine_z - anat_height * 0.070
            } else {
                b.center[2] < spine_z - anat_height * 0.075
            }
        })
        .map(|b| b.id)
        .collect();

    if found_any {
        fallback.info.detected_mode = BodyShapeDetectMode::BoneGuided;
    }

    fallback
}
