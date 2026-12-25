//! Pure-Rust chest jiggle `Blend.buf` (stride 32) bone-weight booster.
//!
//! Safely shifts a controlled fraction of torso vertex weights toward detected
//! left/right chest bones (`analysis.info.chest_bones`), while leaving arm, hand,
//! sleeve, and rear hair/cape/accessory bones strictly untouched and preserving
//! exact `sum(weights) == 1.0` normalization per vertex.

use super::bone_analyzer::{to_canonical, MeshRegionAnalysis};
use super::{BLEND_STRIDE, POSITION_STRIDE};
use rayon::prelude::*;

const MAX_CHEST_WEIGHT: f32 = 0.92;

#[inline]
fn read_f32(buf: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_i32(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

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

/// Scales `Blend.buf` weights around detected chest bones in parallel.
/// Returns `None` when `chest_jiggle == 0`, no chest bones were detected,
/// or buffer lengths do not match `vcount`.
pub(crate) fn boost_chest_jiggle_blend_buffer(
    pos_bytes: &[u8],
    blend_bytes: &[u8],
    analysis: &MeshRegionAnalysis,
    chest_jiggle: u8,
    is_z_up: bool,
) -> Option<Vec<u8>> {
    let clamped_pct = chest_jiggle.min(100);
    if clamped_pct == 0 || analysis.info.chest_bones.is_empty() {
        return None;
    }
    let vcount = pos_bytes.len() / POSITION_STRIDE;
    if vcount == 0 || blend_bytes.len() != vcount * BLEND_STRIDE {
        return None;
    }

    let chest_l_id = analysis.info.chest_bones[0];
    let chest_r_id = analysis
        .info
        .chest_bones
        .get(1)
        .copied()
        .unwrap_or(chest_l_id);
    let strength = (clamped_pct as f32) / 100.0;
    let radius = (analysis.chest_radius * 1.15).max(0.06);

    let mut out = blend_bytes.to_vec();
    out.par_chunks_mut(BLEND_STRIDE)
        .enumerate()
        .for_each(|(i, slot_bytes)| {
            let p_off = i * POSITION_STRIDE;
            let native = [
                read_f32(pos_bytes, p_off),
                read_f32(pos_bytes, p_off + 4),
                read_f32(pos_bytes, p_off + 8),
            ];
            if !native[0].is_finite() || !native[1].is_finite() || !native[2].is_finite() {
                return;
            }
            let orig = to_canonical(native, is_z_up);

            let mut weights = [
                read_f32(slot_bytes, 0).max(0.0),
                read_f32(slot_bytes, 4).max(0.0),
                read_f32(slot_bytes, 8).max(0.0),
                read_f32(slot_bytes, 12).max(0.0),
            ];
            let mut bone_ids = [
                read_i32(slot_bytes, 16),
                read_i32(slot_bytes, 20),
                read_i32(slot_bytes, 24),
                read_i32(slot_bytes, 28),
            ];

            // Exclusion mask: arm/hand/sleeve and rear hair/cape bones stay 100% untouched.
            let mut excl_w = 0.0_f32;
            for k in 0..4 {
                if weights[k] <= 0.0 {
                    continue;
                }
                if analysis.arm_bones.contains(&bone_ids[k])
                    || analysis.back_bones.contains(&bone_ids[k])
                {
                    excl_w += weights[k];
                }
            }
            let excl_mask = 1.0 - smoothstep(0.08, 0.35, excl_w.min(1.0));
            if excl_mask <= 1e-4 {
                return;
            }

            let is_left = orig[0] <= analysis.spine_x;
            let center = if is_left {
                analysis.chest_l
            } else {
                analysis.chest_r
            };
            let target_bone = if is_left { chest_l_id } else { chest_r_id };

            let dx = orig[0] - center[0];
            let dy = orig[1] - center[1];
            let dz = orig[2] - center[2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            let radial = wendland_c2(dist / radius);

            // Forward guard so back/spine vertices stay anchored.
            let z_floor = analysis.spine_z.min(center[2] - radius * 0.45);
            let front_guard = smoothstep(z_floor, z_floor + radius * 0.55, orig[2]);
            let spatial_mask = radial * front_guard;

            let existing_idx = bone_ids.iter().position(|&b| b == target_bone);
            let cur_w = existing_idx.map_or(0.0, |idx| weights[idx]);
            let eff_mask = spatial_mask.max(cur_w * 0.85) * excl_mask;
            if eff_mask <= 1e-4 {
                return;
            }

            if cur_w >= MAX_CHEST_WEIGHT {
                return;
            }
            let desired_w = (cur_w + (MAX_CHEST_WEIGHT - cur_w) * strength * eff_mask)
                .clamp(cur_w, MAX_CHEST_WEIGHT);
            if desired_w - cur_w <= 1e-5 {
                return;
            }

            let target_slot = existing_idx.unwrap_or_else(|| {
                let mut min_idx = 0_usize;
                for k in 1..4 {
                    if weights[k] < weights[min_idx] {
                        min_idx = k;
                    }
                }
                min_idx
            });

            let mut other_sum = 0.0_f32;
            for (k, &w) in weights.iter().enumerate() {
                if k != target_slot {
                    other_sum += w;
                }
            }

            bone_ids[target_slot] = target_bone;
            if other_sum <= 1e-6 {
                weights = [0.0; 4];
                weights[target_slot] = 1.0;
            } else {
                let scale = (1.0 - desired_w).max(0.0) / other_sum;
                weights[target_slot] = desired_w;
                for (k, w) in weights.iter_mut().enumerate() {
                    if k != target_slot {
                        *w *= scale;
                    }
                }
            }

            for k in 0..4 {
                slot_bytes[k * 4..k * 4 + 4].copy_from_slice(&weights[k].to_le_bytes());
                slot_bytes[16 + k * 4..20 + k * 4].copy_from_slice(&bone_ids[k].to_le_bytes());
            }
        });

    Some(out)
}
