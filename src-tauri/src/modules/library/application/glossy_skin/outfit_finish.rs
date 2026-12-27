//! Non-destructive outfit/clothing finish presets (Matte, Satin, Latex/PVC, Metallic,
//! Stocking Sheen) applied strictly on non-skin Cloth/Accent masks.

use super::color_math::{lerp_u8, oklch_to_srgb, srgb_to_oklab, srgb_to_oklch};
use super::recolor::parse_hex_rgb;
use super::GlossyTargetKind;
use image::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum OutfitFinishPreset {
    #[default]
    Off,
    Matte,
    Satin,
    Latex,
    Metallic,
    StockingSheen,
}

/// Deterministic fine weave micro-noise (`-10..=10`) for stocking sheen.
#[inline]
fn stocking_weave_delta(x: u32, y: u32) -> i32 {
    let grid = ((x + y) % 2) as i32 * 2 - 1;
    let fine = (((x.wrapping_mul(31) ^ y.wrapping_mul(17)) & 7) as i32) - 3;
    grid * 4 + fine
}

/// Transforms LightMap / MaterialMap pixels strictly inside `cloth_mask` (never skin!).
/// Supports independent Stocking weave sheen when `stocking_sheer > 0` even if `preset == Off`.
pub fn apply_outfit_finish_lightmap(
    lm_img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    cloth_mask: &[u8],
    preset: OutfitFinishPreset,
    stocking_sheer: u8,
) {
    apply_outfit_finish_lightmap_with_cutout(
        lm_img,
        target_kind,
        cloth_mask,
        preset,
        stocking_sheer,
        true,
    );
}

/// Extended LightMap/MaterialMap cloth finish respecting `ModProfile::channel_map.zzmi_mat_r_is_cutout`.
pub fn apply_outfit_finish_lightmap_with_cutout(
    lm_img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    cloth_mask: &[u8],
    preset: OutfitFinishPreset,
    stocking_sheer: u8,
    zzmi_mat_r_is_cutout: bool,
) {
    let effective_preset = if preset == OutfitFinishPreset::Off && stocking_sheer > 0 {
        OutfitFinishPreset::StockingSheen
    } else {
        preset
    };
    if effective_preset == OutfitFinishPreset::Off || target_kind.is_diffuse_only() {
        return;
    }
    let (width, height) = lm_img.dimensions();
    let w_usize = width as usize;
    if cloth_mask.len() != w_usize * height as usize {
        return;
    }

    let (hoyo_r, hoyo_b, zzmi_b) = match effective_preset {
        OutfitFinishPreset::Off => return,
        OutfitFinishPreset::Matte => (24_u8, 22_u8, 18_u8),
        OutfitFinishPreset::Satin => (148_u8, 78_u8, 130_u8),
        OutfitFinishPreset::Latex => (218_u8, 165_u8, 232_u8),
        OutfitFinishPreset::Metallic => (245_u8, 200_u8, 240_u8),
        OutfitFinishPreset::StockingSheen => (180_u8, 108_u8, 168_u8),
    };
    let apply_weave = effective_preset == OutfitFinishPreset::StockingSheen || stocking_sheer > 0;

    let raw = lm_img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let y = y_idx as u32;
            let row_off = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let m = cloth_mask[row_off + x_idx];
                if m == 0 {
                    continue;
                }
                let eff = m as f32 / 255.0;
                let p = x_idx * 4;
                let orig_r = row[p];
                let orig_g = row[p + 1];
                let orig_b = row[p + 2];
                let orig_a = row[p + 3];
                let weave = if apply_weave {
                    stocking_weave_delta(x_idx as u32, y)
                } else {
                    0
                };

                match target_kind {
                    GlossyTargetKind::GimiLightMap | GlossyTargetKind::HimiLightMap => {
                        let tr = (hoyo_r as i32 + weave).clamp(0, 255) as u8;
                        let tb = (hoyo_b as i32 + weave / 2).clamp(0, 255) as u8;
                        row[p] = lerp_u8(orig_r, tr, eff);
                        row[p + 1] = orig_g;
                        row[p + 2] = lerp_u8(orig_b, tb, eff);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::SrmiLightMap => {
                        // Preserve HSR LightMap.R (Ambient Occlusion); apply sheen/weave to B & G.
                        let tb = (hoyo_b as i32 + weave).clamp(0, 255) as u8;
                        let tg = if matches!(
                            preset,
                            OutfitFinishPreset::Metallic | OutfitFinishPreset::Latex
                        ) {
                            (orig_g.max(hoyo_r.min(205)) as i32 + weave / 2).clamp(0, 255) as u8
                        } else {
                            orig_g
                        };
                        row[p] = orig_r;
                        row[p + 1] = lerp_u8(orig_g, tg, eff * 0.55);
                        row[p + 2] = lerp_u8(orig_b, tb, eff);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::ZzmiLightMap => {
                        let tb = (zzmi_b as i32 + weave).clamp(0, 255) as u8;
                        row[p] = orig_r;
                        row[p + 1] = orig_g;
                        row[p + 2] = lerp_u8(orig_b, tb, eff);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::ZzmiMaterialMap => {
                        // Only skip `R > 16` when ModProfile confirms R is a sparse transparency cutout.
                        if zzmi_mat_r_is_cutout && orig_r > 16 {
                            continue;
                        }
                        let tb = (zzmi_b as i32 + weave).clamp(0, 255) as u8;
                        row[p] = orig_r;
                        row[p + 1] = if preset == OutfitFinishPreset::Metallic {
                            lerp_u8(orig_g, 210, eff)
                        } else {
                            orig_g
                        };
                        row[p + 2] = lerp_u8(orig_b, tb, eff);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::FaceDiffuse | GlossyTargetKind::BodyDiffuse => {}
                }
            }
        });
}

/// Applies paired Diffuse contrast and independent Stocking Sheer / Nylon Tint.
pub fn apply_outfit_finish_diffuse(
    diff_img: &mut RgbaImage,
    cloth_mask: &[u8],
    preset: OutfitFinishPreset,
    stocking_tint_hex: Option<&str>,
    stocking_sheer: u8,
) {
    let has_stocking = stocking_sheer > 0 || preset == OutfitFinishPreset::StockingSheen;
    if !has_stocking && matches!(preset, OutfitFinishPreset::Off | OutfitFinishPreset::Satin) {
        return;
    }
    let (width, height) = diff_img.dimensions();
    let w_usize = width as usize;
    if cloth_mask.len() != w_usize * height as usize {
        return;
    }

    let nylon_target = if stocking_sheer > 0 {
        let hex = stocking_tint_hex.unwrap_or("#1a161c");
        let (tr, tg, tb) = parse_hex_rgb(hex);
        Some((
            srgb_to_oklab(tr, tg, tb),
            stocking_sheer.min(100) as f32 / 100.0,
        ))
    } else {
        None
    };

    let raw = diff_img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let row_off = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let m = cloth_mask[row_off + x_idx];
                if m == 0 {
                    continue;
                }
                let eff = m as f32 / 255.0;
                let p = x_idx * 4;
                let (mut l, mut c, mut h) = srgb_to_oklch(row[p], row[p + 1], row[p + 2]);
                match preset {
                    OutfitFinishPreset::Matte => {
                        l = (l + 0.03 * eff).clamp(0.0, 0.98);
                        c *= 1.0 - 0.08 * eff;
                    }
                    OutfitFinishPreset::Latex => {
                        l = (l * (1.0 - 0.08 * eff)).clamp(0.06, 0.98);
                        c = (c * (1.0 + 0.12 * eff)).clamp(0.0, 0.22);
                    }
                    OutfitFinishPreset::Metallic => {
                        l = l.clamp(0.10, 0.98);
                        c = (c * (1.0 - 0.22 * eff)).clamp(0.0, 0.18);
                    }
                    OutfitFinishPreset::StockingSheen if nylon_target.is_none() => {
                        l = (l + 0.02 * eff * (0.5 - (l - 0.5).abs())).clamp(0.06, 0.98);
                    }
                    _ => {}
                }
                if let Some(((tl, ta, tb_ok), opacity)) = nylon_target {
                    // Sheer nylon blend in Cartesian OKLab (avoids rainbow hue-angle swings on
                    // dark/black/white stockings while retaining underlying shading & sheen).
                    let sheen_lift = 0.06 * (1.0 - opacity) * l.powf(2.0);
                    let blend = (eff * opacity).clamp(0.0, 0.92);
                    let target_l = (tl * 0.72 + l * (0.28 + 0.18 * (1.0 - opacity)) + sheen_lift)
                        .clamp(0.05, 0.98);
                    let src_a = c * h.cos();
                    let src_b = c * h.sin();
                    let tgt_a = ta * 0.85 + src_a * 0.15;
                    let tgt_b = tb_ok * 0.85 + src_b * 0.15;
                    let bl_a = src_a + (tgt_a - src_a) * blend;
                    let bl_b = src_b + (tgt_b - src_b) * blend;
                    let bl_c = bl_a.hypot(bl_b).clamp(0.0, 0.16);
                    l += (target_l - l) * blend;
                    c = bl_c;
                    h = bl_b.atan2(bl_a);
                }
                let (nr, ng, nb) = oklch_to_srgb(l, c, h);
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
            }
        });
}
