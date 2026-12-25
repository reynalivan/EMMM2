//! Pure-Rust automatic anatomical bone-centroid and L/R symmetry detector from
//! `Position.buf` (stride 40) + `Blend.buf` (stride 32). Zero hardcoded Bone IDs.

use super::{BodyShapeDetectMode, BodyShapeRegionInfo, BLEND_STRIDE, POSITION_STRIDE};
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
    pub arm_bones: Vec<i32>,
    pub back_bones: Vec<i32>,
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
}

#[inline]
fn read_f32(buf: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_i32(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn find_symmetric_pair(
    bones: &[BoneCentroid],
    y_lo: f32,
    y_hi: f32,
    x_lo: f32,
    x_hi: f32,
    spine_z: f32,
    front_min_dz: Option<f32>,
) -> Option<(BoneCentroid, BoneCentroid)> {
    let cands: Vec<&BoneCentroid> = bones
        .iter()
        .filter(|b| {
            b.y_norm >= y_lo
                && b.y_norm <= y_hi
                && b.center[0].abs() >= x_lo
                && b.center[0].abs() <= x_hi
                && b.x_width < 0.42
                && front_min_dz.is_none_or(|min_dz| b.center[2] > spine_z + min_dz)
        })
        .collect();

    let mut best: Option<(BoneCentroid, BoneCentroid)> = None;
    let mut best_score = f32::NEG_INFINITY;

    for i in 0..cands.len() {
        for j in (i + 1)..cands.len() {
            let a = cands[i];
            let b = cands[j];
            if a.center[0] * b.center[0] >= 0.0 {
                continue;
            }
            let dy = (a.y_norm - b.y_norm).abs();
            let dx = (a.center[0].abs() - b.center[0].abs()).abs();
            let dz = (a.center[2] - b.center[2]).abs();
            if dy > 0.07 || dx > 0.05 || dz > 0.08 {
                continue;
            }
            let cnt_min = a.count.min(b.count) as f32;
            let cnt_max = a.count.max(b.count).max(1) as f32;
            let cnt_ratio = cnt_min / cnt_max;
            let mut score =
                (a.count + b.count) as f32 * cnt_ratio - (dy * 1500.0 + dx * 2000.0 + dz * 1200.0);
            if front_min_dz.is_some() {
                let avg_z = (a.center[2] + b.center[2]) * 0.5;
                score += (avg_z - spine_z) * 3200.0;
            }
            if score > best_score {
                best_score = score;
                let (left, right) = if a.center[0] < b.center[0] {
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
/// ZZMI uses Z-Up (matching `webGpuEngine.ts` `rotation.x = -PI/2`), so `(x, y, z) -> (x, z, -y)`.
#[inline]
pub(crate) fn to_canonical(p: [f32; 3], is_z_up: bool) -> [f32; 3] {
    if is_z_up {
        [p[0], p[2], -p[1]]
    } else {
        p
    }
}

/// Inverse of `to_canonical`: maps canonical Y-Up coordinates back to native buffer axes.
#[inline]
pub(crate) fn from_canonical(c: [f32; 3], is_z_up: bool) -> [f32; 3] {
    if is_z_up {
        [c[0], -c[2], c[1]]
    } else {
        c
    }
}

/// Computes anatomical bone assignments and region anchors from raw `Position.buf` and optional `Blend.buf`.
pub(crate) fn analyze_mesh_regions(
    pos_bytes: &[u8],
    blend_bytes: Option<&[u8]>,
    is_z_up: bool,
) -> MeshRegionAnalysis {
    let vcount = pos_bytes.len() / POSITION_STRIDE;
    let mut y_min = f32::INFINITY;
    let mut y_max = f32::NEG_INFINITY;
    let mut x_sum = 0.0_f64;
    let mut z_sum = 0.0_f64;
    let mut valid_n = 0_usize;

    for i in 0..vcount {
        let off = i * POSITION_STRIDE;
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
            && x.abs() < 10.0
            && y.abs() < 10.0
            && z.abs() < 10.0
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
    let height = (y_max - y_min).max(0.25);
    let fallback_x = if valid_n > 0 {
        (x_sum / valid_n as f64) as f32
    } else {
        0.0
    };
    let fallback_z = if valid_n > 0 {
        (z_sum / valid_n as f64) as f32
    } else {
        0.05
    };

    let lat_chest = (height * 0.045).clamp(0.025, 0.085);
    let lat_thigh = (height * 0.048).clamp(0.028, 0.09);

    let mut fallback = MeshRegionAnalysis {
        info: BodyShapeRegionInfo {
            detected_mode: BodyShapeDetectMode::SpatialFallback,
            chest_bones: Vec::new(),
            waist_bones: Vec::new(),
            hips_bones: Vec::new(),
            thigh_bones: Vec::new(),
        },
        arm_bones: Vec::new(),
        back_bones: Vec::new(),
        height,
        spine_x: fallback_x,
        spine_z: fallback_z,
        chest_l: [
            fallback_x - lat_chest,
            y_min + height * 0.72,
            fallback_z + height * 0.055,
        ],
        chest_r: [
            fallback_x + lat_chest,
            y_min + height * 0.72,
            fallback_z + height * 0.055,
        ],
        chest_radius: (height * 0.085).clamp(0.04, 0.17),
        waist_y: y_min + height * 0.64,
        hips_y: y_min + height * 0.54,
        hips_center: [fallback_x, y_min + height * 0.54, fallback_z],
        thigh_l: [fallback_x - lat_thigh, y_min + height * 0.43, fallback_z],
        thigh_r: [fallback_x + lat_thigh, y_min + height * 0.43, fallback_z],
        thigh_y_min: y_min + height * 0.27,
        thigh_y_max: y_min + height * 0.53,
    };

    let Some(bd) = blend_bytes.filter(|b| b.len() == vcount * BLEND_STRIDE) else {
        return fallback;
    };

    // Accumulate per-bone centroids & bounds.
    struct Acc {
        sx: f64,
        sy: f64,
        sz: f64,
        n: usize,
        x0: f32,
        x1: f32,
        y0: f32,
        y1: f32,
    }
    let mut accs: HashMap<i32, Acc> = HashMap::new();
    for i in 0..vcount {
        let poff = i * POSITION_STRIDE;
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
            && x.abs() < 10.0
            && y.abs() < 10.0
            && z.abs() < 10.0)
        {
            continue;
        }
        let boff = i * BLEND_STRIDE;
        let w0 = read_f32(bd, boff);
        let b0 = read_i32(bd, boff + 16);
        if w0 >= 0.35 && (0..512).contains(&b0) {
            let entry = accs.entry(b0).or_insert(Acc {
                sx: 0.0,
                sy: 0.0,
                sz: 0.0,
                n: 0,
                x0: f32::INFINITY,
                x1: f32::NEG_INFINITY,
                y0: f32::INFINITY,
                y1: f32::NEG_INFINITY,
            });
            entry.sx += x as f64;
            entry.sy += y as f64;
            entry.sz += z as f64;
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

    let min_bone_verts = (vcount / 800).clamp(12, 40);
    let bones: Vec<BoneCentroid> = accs
        .into_iter()
        .filter(|(_, a)| a.n >= min_bone_verts)
        .map(|(id, a)| {
            let cx = (a.sx / a.n as f64) as f32;
            let cy = (a.sy / a.n as f64) as f32;
            let cz = (a.sz / a.n as f64) as f32;
            BoneCentroid {
                id,
                count: a.n,
                center: [cx, cy, cz],
                y_norm: (cy - y_min) / height,
                x_width: a.x1 - a.x0,
                y_min: a.y0,
                y_max: a.y1,
            }
        })
        .collect();

    // Estimate spine Z from centered mid-torso bones (excluding far-back hair/cape).
    let mut mid_zs: Vec<f32> = bones
        .iter()
        .filter(|b| (0.48..=0.74).contains(&b.y_norm) && b.center[0].abs() < 0.04)
        .map(|b| b.center[2])
        .collect();
    mid_zs.sort_by(|a, b| a.total_cmp(b));
    let spine_z = if mid_zs.is_empty() {
        fallback_z
    } else {
        // Upper-median rejects trailing hair/cape bones at negative Z.
        mid_zs[(mid_zs.len() * 2) / 3]
    };
    fallback.spine_z = spine_z;
    // Anchor fallback chest & hips on spine_z rather than hair-skewed mean Z.
    fallback.chest_l[2] = spine_z + height * 0.055;
    fallback.chest_r[2] = spine_z + height * 0.055;
    fallback.hips_center[2] = spine_z;
    fallback.thigh_l[2] = spine_z;
    fallback.thigh_r[2] = spine_z;

    let chest_x_lo = (height * 0.015).clamp(0.012, 0.03);
    let chest_x_hi = (height * 0.08).clamp(0.06, 0.125);
    let chest_front_min = (height * 0.025).clamp(0.025, 0.06);
    let chest_pair = find_symmetric_pair(
        &bones,
        0.62,
        0.80,
        chest_x_lo,
        chest_x_hi,
        spine_z,
        Some(chest_front_min),
    );
    let thigh_pair = find_symmetric_pair(&bones, 0.28, 0.56, 0.04, 0.16, spine_z, None);

    let mut found_any = false;

    if let Some((cl, cr)) = &chest_pair {
        found_any = true;
        fallback.info.chest_bones = vec![cl.id, cr.id];
        fallback.chest_l = cl.center;
        fallback.chest_r = cr.center;
        let sep = (cr.center[0] - cl.center[0]).abs();
        fallback.chest_radius = (sep * 0.68).clamp(0.06, 0.18);
    }

    let thigh_y_norm = if let Some((tl, tr)) = &thigh_pair {
        found_any = true;
        fallback.info.thigh_bones = vec![tl.id, tr.id];
        fallback.thigh_l = tl.center;
        fallback.thigh_r = tr.center;
        fallback.thigh_y_min = tl.y_min.min(tr.y_min);
        fallback.thigh_y_max = tl.y_max.max(tr.y_max);
        (tl.y_norm + tr.y_norm) * 0.5
    } else {
        0.43
    };

    let chest_y_norm = chest_pair
        .as_ref()
        .map(|(a, b)| (a.y_norm + b.y_norm) * 0.5)
        .unwrap_or(0.72);

    // Hips / Pelvis: centered torso bone right above Thighs, excluding rear hair/capes.
    let hips_lo = (thigh_y_norm + 0.03).clamp(0.45, 0.58);
    let hips_hi = (thigh_y_norm + 0.18)
        .min(chest_y_norm - 0.06)
        .max(hips_lo + 0.04);
    if let Some(hips_bone) = bones
        .iter()
        .filter(|b| {
            b.y_norm >= hips_lo
                && b.y_norm <= hips_hi
                && b.center[0].abs() < 0.04
                && b.center[2] > spine_z - 0.12
                && b.x_width < 0.55
        })
        .max_by_key(|b| b.count)
    {
        found_any = true;
        fallback.info.hips_bones = vec![hips_bone.id];
        fallback.hips_y = hips_bone.center[1];
        fallback.hips_center = hips_bone.center;
    }

    let hips_y_norm = (fallback.hips_y - y_min) / height;

    // Waist / Belly: centered Spine bone(s) strictly between Hips and Chest.
    let waist_lo = (hips_y_norm + 0.025).min(chest_y_norm - 0.02);
    let waist_hi = (chest_y_norm + 0.025).min(0.76);
    let mut waist_cands: Vec<&BoneCentroid> = bones
        .iter()
        .filter(|b| {
            !fallback.info.hips_bones.contains(&b.id)
                && b.y_norm >= waist_lo
                && b.y_norm <= waist_hi
                && b.center[0].abs() < 0.04
                && b.center[2] > spine_z - 0.12
                && b.x_width < 0.45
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

    // Auto-detect lateral arm/sleeve/hand bones so chest/torso deformation never dents limbs.
    let chest_sep = (fallback.chest_r[0] - fallback.chest_l[0]).abs();
    let arm_x_threshold = (chest_sep * 0.5 + height * 0.028).clamp(0.085, 0.155);
    let core_bones: Vec<i32> = fallback
        .info
        .chest_bones
        .iter()
        .chain(fallback.info.waist_bones.iter())
        .chain(fallback.info.hips_bones.iter())
        .chain(fallback.info.thigh_bones.iter())
        .copied()
        .collect();
    fallback.arm_bones = bones
        .iter()
        .filter(|b| {
            !core_bones.contains(&b.id)
                && (0.26..=0.84).contains(&b.y_norm)
                && (b.center[0] - fallback.spine_x).abs() > arm_x_threshold
        })
        .map(|b| b.id)
        .collect();
    // Auto-detect rear hair, capes, ponytails, and back accessories behind spine_z.
    fallback.back_bones = bones
        .iter()
        .filter(|b| {
            !core_bones.contains(&b.id)
                && !fallback.arm_bones.contains(&b.id)
                && (0.20..=0.90).contains(&b.y_norm)
                && b.center[2] < spine_z - height * 0.055
        })
        .map(|b| b.id)
        .collect();

    if found_any {
        fallback.info.detected_mode = BodyShapeDetectMode::BoneGuided;
    }

    fallback
}
