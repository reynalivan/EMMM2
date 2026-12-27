//! Pure-Rust chest jiggle `Blend.buf` (stride 32 or EFMI stride 12) bone-weight booster.
//!
//! Safely shifts a controlled fraction of torso vertex weights toward detected
//! left/right chest bones (`analysis.info.chest_bones`), with smooth sternum midline
//! attenuation, strict arm/hand/sleeve/back-hair exclusion, and exact `sum(weights) == 1.0`.

use super::bone_analyzer::{read_blend_weights_and_ids, to_canonical, MeshRegionAnalysis};
use super::{read_f32, smoothstep, wendland_c2, BLEND_STRIDE, EFMI_BLEND_STRIDE};
use rayon::prelude::*;

const MAX_CHEST_WEIGHT: f32 = 0.92;

/// Convenience wrapper for standard stride-40 `Position.buf` + stride-32 `Blend.buf`.
#[cfg(test)]
pub(crate) fn boost_chest_jiggle_blend_buffer(
    pos_bytes: &[u8],
    blend_bytes: &[u8],
    analysis: &MeshRegionAnalysis,
    chest_jiggle: u8,
    is_z_up: bool,
) -> Option<Vec<u8>> {
    boost_chest_jiggle_blend_buffer_with_strides(
        pos_bytes,
        super::POSITION_STRIDE,
        blend_bytes,
        BLEND_STRIDE,
        analysis,
        chest_jiggle,
        is_z_up,
    )
}

/// Scales blend weights around detected chest bones in parallel for stride-32 (`f32x4+i32x4`)
/// or EFMI stride-12 (`u16x4 UNORM + u8x4`) buffers.
pub(crate) fn boost_chest_jiggle_blend_buffer_with_strides(
    pos_bytes: &[u8],
    pos_stride: usize,
    blend_bytes: &[u8],
    blend_stride: usize,
    analysis: &MeshRegionAnalysis,
    chest_jiggle: u8,
    is_z_up: bool,
) -> Option<Vec<u8>> {
    let clamped_pct = chest_jiggle.min(100);
    if clamped_pct == 0 || analysis.info.chest_bones.is_empty() || pos_stride < 12 {
        return None;
    }
    if blend_stride != BLEND_STRIDE && blend_stride != EFMI_BLEND_STRIDE {
        return None;
    }
    let vcount = pos_bytes.len() / pos_stride;
    if vcount == 0 || blend_bytes.len() != vcount * blend_stride {
        return None;
    }

    let chest_l_id = analysis.info.chest_bones[0];
    let chest_r_id = analysis
        .info
        .chest_bones
        .get(1)
        .copied()
        .unwrap_or(chest_l_id);
    if blend_stride == EFMI_BLEND_STRIDE && (chest_l_id > 255 || chest_r_id > 255) {
        return None;
    }
    let strength = (clamped_pct as f32) / 100.0;
    let radius = (analysis.chest_radius * 1.15).max(0.06);

    let mut out = blend_bytes.to_vec();
    out.par_chunks_mut(blend_stride)
        .enumerate()
        .for_each(|(i, slot_bytes)| {
            let p_off = i * pos_stride;
            let native = [
                read_f32(pos_bytes, p_off),
                read_f32(pos_bytes, p_off + 4),
                read_f32(pos_bytes, p_off + 8),
            ];
            if !native[0].is_finite() || !native[1].is_finite() || !native[2].is_finite() {
                return;
            }
            let orig = to_canonical(native, is_z_up);

            let (mut weights, mut bone_ids) =
                read_blend_weights_and_ids(slot_bytes, 0, blend_stride);
            for w in &mut weights {
                *w = w.max(0.0);
            }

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

            // Smooth sternum midline guard prevents L/R bone tearing across X = spine_x.
            let midline_guard = smoothstep(0.004, 0.022, (orig[0] - analysis.spine_x).abs());

            // Forward guard so back/spine vertices stay anchored.
            let z_floor = analysis.spine_z.min(center[2] - radius * 0.45);
            let front_guard = smoothstep(z_floor, z_floor + radius * 0.55, orig[2]);
            let spatial_mask = radial * front_guard * midline_guard;

            let existing_idx = bone_ids.iter().position(|&b| b == target_bone);
            let cur_w = existing_idx.map_or(0.0, |idx| weights[idx]);
            // Vertices already weighted to the chest bone keep smooth jiggle scaling;
            // rigid non-chest accessories far from the core require strong spatial proximity.
            let eff_mask = if cur_w > 1e-4 {
                spatial_mask.max(cur_w * 0.85 * midline_guard) * excl_mask
            } else {
                (spatial_mask * spatial_mask) * excl_mask
            };
            if eff_mask <= 1e-4 || cur_w >= MAX_CHEST_WEIGHT {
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

            if blend_stride == EFMI_BLEND_STRIDE {
                let mut q = [0_u16; 4];
                let mut q_sum: u32 = 0;
                for k in 0..4 {
                    q[k] = (weights[k].clamp(0.0, 1.0) * 65535.0).round() as u16;
                    q_sum += q[k] as u32;
                }
                if q_sum != 65535 {
                    let diff = 65535_i32 - q_sum as i32;
                    q[target_slot] = (q[target_slot] as i32 + diff).clamp(0, 65535) as u16;
                }
                for k in 0..4 {
                    slot_bytes[k * 2..k * 2 + 2].copy_from_slice(&q[k].to_le_bytes());
                    slot_bytes[8 + k] = bone_ids[k].clamp(0, 255) as u8;
                }
            } else {
                for k in 0..4 {
                    slot_bytes[k * 4..k * 4 + 4].copy_from_slice(&weights[k].to_le_bytes());
                    slot_bytes[16 + k * 4..20 + k * 4].copy_from_slice(&bone_ids[k].to_le_bytes());
                }
            }
        });

    Some(out)
}
