//! Pixel processor, OKLCH melanin tanning, BC7 Linear/sRGB DDS encoder, atomic writer, and revert.

use super::color_math::{
    blush_blend_weight, grain_delta, is_blush_pixel, lerp_u8, oklab_to_srgb, oklch_to_srgb,
    pore_micro_detail, resize_mask_if_needed, srgb_to_oklab, srgb_to_oklch, wrap_hue_delta,
};
use super::detector::{
    backup_path_for, invalidate_scan_targets_light_cache, resolve_paired_metal_map,
    resolve_paired_normal_map, resolve_paired_transparency_mask, scan_targets_light,
    LightTargetEntry,
};
use super::eye_guard::apply_eye_material_guard;
use super::face_sync::{
    apply_face_sidecar, extract_face_hash_from_mod_inis, preview_auto_face_data_url,
    remove_face_sidecar, resolve_auto_face, resolve_auto_face_with_mode,
    write_mod_face_sidecar_ini,
};
use super::material_segment::{
    apply_transparency_protection, build_multi_cluster_mask, cluster_materials_with_aux,
    pick_uv_island_mask, MaterialAuxMaps,
};
use super::outfit_finish::{apply_outfit_finish_diffuse, apply_outfit_finish_lightmap_with_cutout};
use super::recolor::{
    apply_hair_sheen_lightmap_with_cutout, apply_oklch_recolor_with_projected_height,
};
use super::skin_mask::{compute_skin_mask, diffuse_gradient_at};
use super::variant_ini::{
    remove_variant_sidecar, sanitize_variant_hotkey, variant_dds_filename, variant_dds_path,
    write_variant_sidecar_ini,
};
use super::wet_fx::{
    apply_wet_clothes_diffuse, apply_wet_lightmap_with_cutout, apply_wet_normal_map,
    apply_wet_skin_diffuse_glints,
};
use super::{
    CustomUvSeed, FaceSyncContext, GlossyActiveState, GlossyApplyResult, GlossyRevertResult,
    GlossyScope, GlossySkinParams, GlossyTargetKind, HairSheenPreset, OutfitFinishPreset,
    RecolorTarget, ResolvedGlossyParams, SkinHighlightTone, SkinTanUndertone, StockingTargetMode,
    WetPreset, AUTO_FACE_PREVIEW_KEY, GLOSSY_BACKUP_SUFFIX, GLOSSY_META_FILENAME,
};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::mod_profile::{
    profile_mod, uv_projection, DrawAnatomyKind, ModProfile, RoleConfidence, SkinBaselineProfile,
    TextureSemanticRole,
};
use crate::modules::library::application::mods::dds_decoder::{
    decode_dds_to_image, decode_dds_to_image_bounded,
};
use crate::modules::library::application::mods::dds_inspector::inspect_dds_file;
use crate::modules::library::application::texture_tools::execute::encode_rgba8_dx10_dds;
pub(super) use crate::platform::fs::atomic_file::atomic_write as write_atomic;
use crate::shared::errors::AppError;
use base64::Engine;
use image::{imageops::FilterType, DynamicImage, RgbaImage};
use image_dds::{ImageFormat, Mipmaps, Quality, SurfaceRgba8};
use lru::LruCache;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;
/// Crisp Live 3D Studio preview resolution (4x more pixels than legacy 512px while staying responsive).
const LIVE_PREVIEW_MAX_DIM: u32 = 1024;
/// Wider cap for 2:1 / 3:1 atlases (e.g. Natlan `6144x2048`) so vertical resolution stays >= 512px.
const LIVE_PREVIEW_WIDE_MAX_DIM: u32 = 1536;

fn live_preview_max_dim_for_path(path: &Path) -> u32 {
    if let Ok(hdr) = inspect_dds_file(path) {
        if hdr.width >= hdr.height.saturating_mul(2) || hdr.height >= hdr.width.saturating_mul(2) {
            return LIVE_PREVIEW_WIDE_MAX_DIM;
        }
    }
    LIVE_PREVIEW_MAX_DIM
}

/// Computes the mean OKLCH lightness `L` over the active skin mask pixels (used to align
/// face/variant exposure with the character's body skin to eliminate neck seams).
pub(super) fn compute_skin_mean_oklch_l(img: &RgbaImage, mask: Option<&[u8]>) -> Option<f32> {
    let (w, h) = img.dimensions();
    let total = (w as usize) * (h as usize);
    if total == 0 {
        return None;
    }
    let raw = img.as_raw();
    let mut sum_l = 0.0_f64;
    let mut sum_w = 0.0_f64;
    let step = (total / 4096).max(1);
    let mut idx = 0_usize;
    while idx < total {
        let wt = match mask {
            Some(m) => m[idx] as f64 / 255.0,
            None => 1.0,
        };
        if wt > 0.25 {
            let p = idx * 4;
            let (l, _, _) = srgb_to_oklch(raw[p], raw[p + 1], raw[p + 2]);
            sum_l += l as f64 * wt;
            sum_w += wt;
        }
        idx += step;
    }
    (sum_w > 0.0).then_some((sum_l / sum_w) as f32)
}

/// Applies Skin Brightening / Porcelain (`brighten_pct`) and/or Body Contour AO Shading
/// (`contour_pct`) in OKLCH space strictly over the active skin mask.
pub(super) fn apply_skin_brighten_and_contour(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    brighten_pct: u8,
    contour_pct: u8,
    undertone: SkinTanUndertone,
    preserve_blush: bool,
) {
    if brighten_pct == 0 && contour_pct == 0 {
        return;
    }
    let (width, _) = img.dimensions();
    let w_usize = width as usize;
    let brighten = (brighten_pct.min(100) as f32) / 100.0;
    let contour = (contour_pct.min(100) as f32) / 100.0;
    let mean_l = compute_skin_mean_oklch_l(img, mask).unwrap_or(0.75);
    let target_hue = match undertone {
        SkinTanUndertone::Cool => 0.56_f32,
        SkinTanUndertone::Neutral => 0.72_f32,
        SkinTanUndertone::Warm => 0.84_f32,
    };

    let raw = img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let row_offset = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let weight = match mask {
                    Some(m) => m[row_offset + x_idx] as f32 / 255.0,
                    None => 1.0,
                };
                if weight <= 0.0 {
                    continue;
                }
                let p = x_idx * 4;
                let (mut l, mut c, mut h) = srgb_to_oklch(row[p], row[p + 1], row[p + 2]);
                let is_blush = is_blush_pixel(preserve_blush, c, h);

                if brighten > 0.0 {
                    let b_eff = brighten * weight;
                    let l_gain = if is_blush { 0.35 } else { 0.58 };
                    l = (l + (0.955 - l) * (l_gain * b_eff)).clamp(0.0, 0.96);
                    if !is_blush {
                        c = (c * (1.0 - 0.34 * b_eff)).clamp(0.0, 0.17);
                        h += wrap_hue_delta(target_hue, h) * (0.28 * b_eff);
                    }
                }

                if contour > 0.0 {
                    let c_eff = contour * weight;
                    let diff = l - mean_l;
                    if diff < 0.0 {
                        // Gently deepen natural crevices/collarbones/waist without crushing to black.
                        l = (l + diff * (0.48 * c_eff)).clamp(0.14, 0.98);
                        c = (c * (1.0 + 0.18 * c_eff)).clamp(0.0, 0.17);
                    } else {
                        // Subtle specular-ready lift on raised curves (shoulders/thighs/chest).
                        l = (l + diff * (0.22 * c_eff) + 0.015 * c_eff * diff.min(0.25))
                            .clamp(0.14, 0.98);
                    }
                }

                let (nr, ng, nb) = oklch_to_srgb(l, c, h);
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
            }
        });
}

/// Applies warm golden-bronze / satin / crisp-wet specular skin highlight in OKLCH space
/// strictly over lit/raised skin curvature so dark/tanned skin gleams naturally (never chalky grey)
/// and Diffuse-only EFMI / subtle-face-gloss characters receive smooth sheen.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_skin_highlight_diffuse(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    intensity_pct: u8,
    tone: SkinHighlightTone,
    undertone: SkinTanUndertone,
    preserve_blush: bool,
    is_face: bool,
    is_dark_or_tanned: bool,
) {
    if intensity_pct == 0 {
        return;
    }
    let (width, _) = img.dimensions();
    let w_usize = width as usize;
    let face_scale = if is_face { 0.55_f32 } else { 1.0_f32 };
    let strength = (intensity_pct.min(100) as f32 / 100.0) * face_scale;
    let mean_l = compute_skin_mean_oklch_l(img, mask).unwrap_or(0.68);
    let resolved_tone = match tone {
        SkinHighlightTone::Auto => {
            if is_dark_or_tanned || mean_l < 0.65 {
                SkinHighlightTone::WarmGold
            } else {
                SkinHighlightTone::Neutral
            }
        }
        other => other,
    };
    let anchor_hue = match resolved_tone {
        SkinHighlightTone::WarmGold | SkinHighlightTone::Auto => 0.88_f32,
        SkinHighlightTone::Neutral => match undertone {
            SkinTanUndertone::Warm => 0.82_f32,
            SkinTanUndertone::Neutral => 0.74_f32,
            SkinTanUndertone::Cool => 0.62_f32,
        },
        SkinHighlightTone::CrispWet => 0.68_f32,
    };

    let raw = img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let row_offset = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let weight = match mask {
                    Some(m) => m[row_offset + x_idx] as f32 / 255.0,
                    None => 1.0,
                };
                if weight <= 0.0 {
                    continue;
                }
                let p = x_idx * 4;
                let (l, c, h) = srgb_to_oklch(row[p], row[p + 1], row[p + 2]);
                let is_blush = is_blush_pixel(preserve_blush, c, h);
                let lo = (mean_l - 0.04).max(0.16);
                let hi = (mean_l + 0.14).min(0.95);
                let t = ((l - lo) / (hi - lo).max(0.05)).clamp(0.0, 1.0);
                let peak = t * t * (3.0 - 2.0 * t);
                // Keep a soft satin baseline (0.28) plus curvature peak (0.72) so even smooth
                // EFMI or flat-shaded diffuse sheets visibly catch skin highlight.
                let sheen_w = (0.28 + 0.72 * peak) * strength * weight;
                let blush_damp = if is_blush { 0.45 } else { 1.0 };

                let (l_lift, c_new, h_new) = match resolved_tone {
                    SkinHighlightTone::WarmGold | SkinHighlightTone::Auto => {
                        let lift = (0.125 * sheen_w * blush_damp).min(0.96 - l).max(0.0);
                        // Preserve & slightly warm bronze chroma instead of washing out to grey.
                        let cn =
                            (c + 0.014 * peak * strength * weight * blush_damp).clamp(0.0, 0.16);
                        let hn = h + wrap_hue_delta(anchor_hue, h) * (0.32 * sheen_w * blush_damp);
                        (lift, cn, hn)
                    }
                    SkinHighlightTone::Neutral => {
                        let lift = (0.095 * sheen_w * blush_damp).min(0.96 - l).max(0.0);
                        let cn = (c * (1.0 - 0.10 * sheen_w * blush_damp)).clamp(0.0, 0.16);
                        let hn = h + wrap_hue_delta(anchor_hue, h) * (0.15 * sheen_w * blush_damp);
                        (lift, cn, hn)
                    }
                    SkinHighlightTone::CrispWet => {
                        let lift = (0.135 * sheen_w * blush_damp).min(0.97 - l).max(0.0);
                        let cn = (c * (1.0 - 0.24 * sheen_w * blush_damp)).clamp(0.0, 0.16);
                        let hn = h + wrap_hue_delta(anchor_hue, h) * (0.12 * sheen_w * blush_damp);
                        (lift, cn, hn)
                    }
                };
                let (nr, ng, nb) = oklch_to_srgb((l + l_lift).clamp(0.0, 0.97), c_new, h_new);
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
            }
        });
}

/// Applies all configured Diffuse skin adjustments (Tan, Brightening/Porcelain, Contour AO,
/// and profile-calibrated Skin Highlight).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_diffuse_skin_fx_with_profile(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    resolved: &ResolvedGlossyParams,
    body_ref_l: Option<f32>,
    skin_baseline: Option<SkinBaselineProfile>,
    is_face: bool,
    is_diffuse_only: bool,
) {
    if resolved.skin_tan_amount > 0 {
        transform_diffuse_tan_with_ref_and_baseline(
            img,
            mask,
            resolved.skin_tan_amount,
            resolved.skin_tan_undertone,
            body_ref_l,
            resolved.preserve_blush,
            skin_baseline,
        );
    }
    if resolved.skin_brighten_amount > 0 || resolved.skin_contour_amount > 0 {
        apply_skin_brighten_and_contour(
            img,
            mask,
            resolved.skin_brighten_amount,
            resolved.skin_contour_amount,
            resolved.skin_tan_undertone,
            resolved.preserve_blush,
        );
    }
    let is_dark_or_tanned =
        resolved.skin_tan_amount >= 25 || skin_baseline.is_some_and(|b| b.is_naturally_dark_skin);
    let hl_pct = if is_face {
        if resolved.subtle_face_gloss {
            resolved.effective_skin_highlight_intensity(is_dark_or_tanned)
        } else {
            resolved.skin_highlight_intensity.unwrap_or(0)
        }
    } else {
        resolved.effective_skin_highlight_intensity(is_dark_or_tanned || is_diffuse_only)
    };
    if hl_pct > 0 {
        apply_skin_highlight_diffuse(
            img,
            mask,
            hl_pct,
            resolved.skin_highlight_tone,
            resolved.skin_tan_undertone,
            resolved.preserve_blush,
            is_face,
            is_dark_or_tanned,
        );
    }
}

/// Applies a perceptually uniform OKLCH melanin tanning curve (`0..=100%`)
/// reaching rich ebony at `100%` without muddy grey or toxic orange shifts.
pub fn transform_diffuse_tan(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    tan_pct: u8,
    undertone: SkinTanUndertone,
) {
    transform_diffuse_tan_with_ref_and_baseline(img, mask, tan_pct, undertone, None, true, None);
}

#[cfg(test)]
pub(super) fn transform_diffuse_tan_with_ref(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    tan_pct: u8,
    undertone: SkinTanUndertone,
    body_ref_l: Option<f32>,
    preserve_blush: bool,
) {
    transform_diffuse_tan_with_ref_and_baseline(
        img,
        mask,
        tan_pct,
        undertone,
        body_ref_l,
        preserve_blush,
        None,
    );
}

/// Extended OKLCH melanin tanning supporting optional body-skin exposure matching
/// (`body_ref_l`) for seamless neck transitions, blush preservation, and dark-skin baseline
/// calibration (preventing Candace/Dehya/Xilonen/Iansan from double-darkening to crushed mud).
#[allow(clippy::too_many_arguments)]
pub(super) fn transform_diffuse_tan_with_ref_and_baseline(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    tan_pct: u8,
    undertone: SkinTanUndertone,
    body_ref_l: Option<f32>,
    preserve_blush: bool,
    skin_baseline: Option<SkinBaselineProfile>,
) {
    if tan_pct == 0 {
        return;
    }
    let (width, _) = img.dimensions();
    let w_usize = width as usize;
    let strength = (tan_pct.min(100) as f32) / 100.0;

    let exposure_bias = match (body_ref_l, compute_skin_mean_oklch_l(img, mask)) {
        // Asymmetric exposure sync: brighten dark faces (`Nekomata` up to +0.16) to match body skin,
        // and when body skin is normal/bright (`ref_l >= 0.70`), allow downward sync up to -0.14 so
        // ultra-bright porcelain SRMI faces (`Robin`, `Ruan Mei` local_l=0.95) match their tanned
        // necks (`ref_l=0.81`) seamlessly while shadowed dark body sheets (`<0.70`) stay capped at -0.03.
        (Some(ref_l), Some(local_l)) => {
            let min_bias = if ref_l >= 0.70 { -0.14 } else { -0.03 };
            ((ref_l - local_l) * 0.85).clamp(min_bias, 0.16)
        }
        _ => 0.0,
    };

    // Calibrate darkening strength when character already starts with naturally tanned/dark skin
    // (`base_skin_l < 0.745`, e.g. Candace, Dehya, Xilonen, Kaeya, Iansan, Xinyan) so moderate sliders
    // deepen gracefully into warm bronze/mahogany instead of double-crushing into charcoal.
    let dark_skin_damp = match skin_baseline {
        Some(b) if b.is_naturally_dark_skin => {
            let norm = ((b.base_skin_l - 0.44) / 0.31).clamp(0.0, 1.0);
            0.38 + 0.48 * norm
        }
        _ => 1.0_f32,
    };
    let is_naturally_dark = skin_baseline.is_some_and(|b| b.is_naturally_dark_skin);

    // Calibrated against real Genshin tanned skin tones (Candace/Dehya/Kaeya):
    // lower yellow-orange hue and moderate chroma prevent mustard/olive shifts under game lighting.
    let (target_hue, peak_c, ebony_c) = match undertone {
        SkinTanUndertone::Warm => (0.68_f32, 0.072_f32, 0.052_f32),
        SkinTanUndertone::Neutral => (0.74_f32, 0.058_f32, 0.042_f32),
        SkinTanUndertone::Cool => (0.60_f32, 0.056_f32, 0.040_f32),
    };

    // Compute median/mean non-blush skin OKLab baseline (`base_a, base_b`) for True OKLab
    // Chrominance-Delta Blush (`Kuki`, `Ayaka 2`): cheeks darken to the exact tanned luminance
    // while carrying their original rosy chrominance delta cleanly onto brown/ebony skin.
    let base_skin_ab: Option<(f32, f32)> = if preserve_blush {
        let total_px = (w_usize).saturating_mul(img.height() as usize);
        let step = (total_px / 4096).max(1);
        let raw_ro = img.as_raw();
        let mut sum_a = 0.0_f64;
        let mut sum_b = 0.0_f64;
        let mut cnt = 0_usize;
        let mut idx = 0_usize;
        while idx < total_px {
            let wt = match mask {
                Some(m) => m[idx] as f32 / 255.0,
                None => 1.0,
            };
            if wt > 0.35 {
                let p = idx * 4;
                let (ok_l, ok_a, ok_b) = srgb_to_oklab(raw_ro[p], raw_ro[p + 1], raw_ro[p + 2]);
                let c = ok_a.hypot(ok_b);
                let h = ok_b.atan2(ok_a);
                if ok_l > 0.42 && blush_blend_weight(true, c, h) < 0.08 {
                    sum_a += ok_a as f64;
                    sum_b += ok_b as f64;
                    cnt += 1;
                }
            }
            idx += step;
        }
        (cnt >= 16).then_some(((sum_a / cnt as f64) as f32, (sum_b / cnt as f64) as f32))
    } else {
        None
    };

    let raw = img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let row_offset = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let weight = match mask {
                    Some(m) => m[row_offset + x_idx] as f32 / 255.0,
                    None => 1.0,
                };
                if weight <= 0.0 {
                    continue;
                }
                let p = x_idx * 4;
                let eff = strength * weight;
                let (orig_l, orig_a, orig_b) = srgb_to_oklab(row[p], row[p + 1], row[p + 2]);
                let c = orig_a.hypot(orig_b);
                let h = orig_b.atan2(orig_a);
                let blush_w = blush_blend_weight(preserve_blush, c, h);

                // Toe-protected melanin lightness curve with optional neck-seam exposure alignment.
                // Never let dark tights/bodysuit baseline damping (`is_naturally_dark`) damp pale
                // porcelain skin pixels (`orig_l >= 0.78`, e.g. `Rosaria` pale arms/shoulders)!
                let px_is_dark_base = is_naturally_dark && orig_l < 0.78;
                let px_damp = if orig_l >= 0.78 { 1.0 } else { dark_skin_damp };
                let l_norm = (orig_l + exposure_bias * weight).clamp(0.0, 1.0);
                let l_ebony = if px_is_dark_base {
                    0.26 + 0.28 * l_norm.powf(1.20)
                } else {
                    0.18 + 0.26 * l_norm.powf(1.28)
                };
                let l_floor = if px_is_dark_base { 0.26 } else { 0.19 };
                let l_tanned =
                    (l_norm + (l_ebony - l_norm) * eff.powf(0.88) * px_damp).clamp(l_floor, 1.0);

                // Rich melanin chroma: peaks at mid-bronze and stays genuinely chromatic brown at deep ebony.
                let bell = (std::f32::consts::PI * eff).sin();
                let l_chroma_guard = if px_is_dark_base {
                    (l_tanned / 0.40).clamp(0.70, 1.18)
                } else {
                    (l_tanned / 0.42).clamp(0.55, 1.15)
                };
                let melanin_c = (ebony_c * eff.powf(0.75)
                    + (peak_c - ebony_c * 0.70) * bell * 0.65)
                    * l_chroma_guard;
                let c_tanned = (c * (1.0 - 0.15 * eff)).max(melanin_c).clamp(0.0, 0.17);
                // Low-chroma cool/porcelain skin (`Rosaria` lavender `[213,209,217]`, `Jahoda`
                // shaded thighs) carries near-achromatic violet hue noise; converge faster toward
                // the requested warm/neutral melanin hue so pale arms tan warm bronze, not dusty pink.
                let hue_blend = if c < 0.045 {
                    (eff * 1.45).min(0.98)
                } else {
                    (0.85 * eff).min(0.95)
                };
                let h_tanned = h + wrap_hue_delta(target_hue, h) * hue_blend;

                let (nr, ng, nb) = if blush_w > 0.01 {
                    if let Some((base_a, base_b)) = base_skin_ab {
                        // True OKLab Chrominance-Delta Blush: preserve the exact melanin darkness
                        // of the cheek while adding the original rosy (Δa, Δb) chrominance flush!
                        let tan_a = c_tanned * h_tanned.cos();
                        let tan_b = c_tanned * h_tanned.sin();
                        let delta_a = (orig_a - base_a).clamp(-0.02, 0.09);
                        let delta_b = (orig_b - base_b).clamp(-0.06, 0.04);
                        let final_l = (l_tanned - 0.012 * blush_w * eff).clamp(l_floor, 0.96);
                        let final_a = tan_a + delta_a * (0.72 * blush_w);
                        let final_b = tan_b + delta_b * (0.55 * blush_w);
                        oklab_to_srgb(final_l, final_a, final_b)
                    } else {
                        let c_new = c_tanned
                            .max(c * (1.0 - 0.22 * eff) * blush_w)
                            .clamp(0.0, 0.17);
                        let h_new = h + wrap_hue_delta(target_hue, h)
                            * (0.85 * (1.0 - 0.55 * blush_w))
                            * eff;
                        oklch_to_srgb(l_tanned, c_new, h_new)
                    }
                } else {
                    oklch_to_srgb(l_tanned, c_tanned, h_tanned)
                };
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
                // Preserve alpha verbatim.
            }
        });
}

/// Applies the glossy skin pixel transform in-place on `img` according to game & target kind.
pub fn transform_pixels(
    img: &mut RgbaImage,
    game_type: GameType,
    target_kind: GlossyTargetKind,
    diffuse: Option<&RgbaImage>,
    params: &ResolvedGlossyParams,
) {
    let mask = match params.scope {
        GlossyScope::AutoSkin => Some(compute_skin_mask(game_type, target_kind, img, diffuse).0),
        GlossyScope::WholeTexture => None,
    };
    let zzmi_r_cutout = if target_kind == GlossyTargetKind::ZzmiMaterialMap {
        crate::modules::library::application::mod_profile::channel_math::probe_zzmi_mat_r_is_cutout_from_rgba(img)
    } else {
        true
    };
    transform_pixels_with_mask(img, target_kind, mask.as_deref(), params, zzmi_r_cutout);
}

fn transform_pixels_with_mask(
    img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    mask: Option<&[u8]>,
    params: &ResolvedGlossyParams,
    zzmi_mat_r_is_cutout: bool,
) {
    if !params.apply_gloss || target_kind.is_diffuse_only() {
        return;
    }
    let (width, _) = img.dimensions();
    let w_usize = width as usize;

    let raw = img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let y = y_idx as u32;
            let row_offset = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let idx = row_offset + x_idx;
                let weight = match mask {
                    Some(m) => m[idx] as f32 / 255.0,
                    None => 1.0,
                };
                if weight <= 0.0 {
                    continue;
                }

                let p = x_idx * 4;
                let orig_r = row[p];
                let orig_g = row[p + 1];
                let orig_b = row[p + 2];
                let orig_a = row[p + 3];

                let x = x_idx as u32;
                let grain = if params.grainy {
                    grain_delta(x, y, params.grain_spread)
                } else {
                    0
                };
                let pore = if params.skin_texture_overlay {
                    pore_micro_detail(x, y)
                } else {
                    0
                };

                let mut eff_w = if params.suppress_black_edges && weight < 0.99 {
                    weight * weight
                } else {
                    weight
                };

                match target_kind {
                    GlossyTargetKind::GimiLightMap | GlossyTargetKind::HimiLightMap => {
                        if params.suppress_black_edges {
                            let shadow_guard = ((orig_g as f32 - 16.0) / 48.0).clamp(0.0, 1.0);
                            eff_w *= shadow_guard;
                        }
                        if eff_w <= 0.0 {
                            continue;
                        }
                        let tgt_r =
                            (params.red_intensity as i32 + grain + pore).clamp(0, 225) as u8;
                        let tgt_b =
                            (params.blue_sharpness as i32 + grain + pore / 2).clamp(0, 255) as u8;
                        let eff_r = if params.preserve_shadows {
                            orig_r.max(tgt_r)
                        } else {
                            tgt_r
                        };
                        let eff_b = if params.preserve_shadows {
                            orig_b.max(tgt_b)
                        } else {
                            tgt_b
                        };
                        row[p] = lerp_u8(orig_r, eff_r, eff_w);
                        row[p + 1] = orig_g;
                        row[p + 2] = lerp_u8(orig_b, eff_b, eff_w);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::SrmiLightMap => {
                        // HSR LightMap: R = Ambient Occlusion (preserve!), G = Specular Threshold,
                        // B = Specular Intensity.
                        if params.suppress_black_edges {
                            let shadow_guard = ((orig_r as f32 - 16.0) / 48.0).clamp(0.0, 1.0);
                            eff_w *= shadow_guard;
                        }
                        if eff_w <= 0.0 {
                            continue;
                        }
                        let tgt_b =
                            (params.blue_sharpness as i32 + grain + pore / 2).clamp(0, 235) as u8;
                        let tgt_g = (orig_g as i32 + (params.red_intensity as i32 / 4) + grain / 2)
                            .clamp(70, 210) as u8;
                        let eff_b = if params.preserve_shadows {
                            orig_b.max(tgt_b)
                        } else {
                            tgt_b
                        };
                        let eff_g = if params.preserve_shadows {
                            orig_g.max(tgt_g)
                        } else {
                            tgt_g
                        };
                        row[p] = orig_r;
                        row[p + 1] = lerp_u8(orig_g, eff_g, eff_w * 0.65);
                        row[p + 2] = lerp_u8(orig_b, eff_b, eff_w);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::ZzmiLightMap => {
                        if params.suppress_black_edges {
                            let ramp_guard = ((orig_r as f32 - 8.0) / 28.0).clamp(0.0, 1.0);
                            eff_w *= ramp_guard;
                        }
                        if eff_w <= 0.0 {
                            continue;
                        }
                        let tgt_b =
                            (params.blue_sharpness as i32 + grain + pore / 2).clamp(0, 255) as u8;
                        let eff_b = if params.preserve_shadows {
                            orig_b.max(tgt_b)
                        } else {
                            tgt_b
                        };
                        row[p] = orig_r;
                        row[p + 1] = orig_g;
                        row[p + 2] = lerp_u8(orig_b, eff_b, eff_w);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::ZzmiMaterialMap => {
                        if (zzmi_mat_r_is_cutout && orig_r > 16) || eff_w <= 0.0 {
                            continue;
                        }
                        let base_b = (params.blue_sharpness as f32 * 0.85).round() as i32;
                        let tgt_b = (base_b + grain + pore / 2).clamp(0, 255) as u8;
                        let eff_b = if params.preserve_shadows {
                            orig_b.max(tgt_b)
                        } else {
                            tgt_b
                        };
                        row[p] = orig_r;
                        row[p + 1] = orig_g;
                        row[p + 2] = lerp_u8(orig_b, eff_b, eff_w);
                        row[p + 3] = orig_a;
                    }
                    GlossyTargetKind::FaceDiffuse | GlossyTargetKind::BodyDiffuse => {}
                }
            }
        });
}

fn encode_dds_with_format(
    img: &RgbaImage,
    format: ImageFormat,
    generate_mipmaps: bool,
    label: &str,
) -> (Result<Vec<u8>, AppError>, Option<String>) {
    let (w, h) = img.dimensions();
    if w % 4 == 0 && h % 4 == 0 {
        let mipmaps = if generate_mipmaps {
            Mipmaps::GeneratedAutomatic
        } else {
            Mipmaps::Disabled
        };
        let surface = SurfaceRgba8::from_image(img);
        match surface.encode(format, Quality::Fast, mipmaps) {
            Ok(encoded) => match encoded.to_dds() {
                Ok(dds) => {
                    let mut bytes = Vec::new();
                    match dds.write(&mut bytes) {
                        Ok(()) => return (Ok(bytes), None),
                        Err(e) => {
                            let warn =
                                format!("BC7 {label} DDS write failed ({e}); fell back to RGBA8.");
                            return (encode_rgba8_dx10_dds(std::slice::from_ref(img)), Some(warn));
                        }
                    }
                }
                Err(e) => {
                    let warn =
                        format!("BC7 {label} DDS container failed ({e}); fell back to RGBA8.");
                    return (encode_rgba8_dx10_dds(std::slice::from_ref(img)), Some(warn));
                }
            },
            Err(e) => {
                let warn = format!("BC7 {label} encode failed ({e}); fell back to RGBA8.");
                return (encode_rgba8_dx10_dds(std::slice::from_ref(img)), Some(warn));
            }
        }
    }

    let warn = format!(
        "Dimensions {w}x{h} are not a multiple of 4; saved {label} as uncompressed RGBA8 DDS."
    );
    (encode_rgba8_dx10_dds(std::slice::from_ref(img)), Some(warn))
}

pub(super) fn should_generate_mipmaps(requested: bool, src_path: &Path) -> bool {
    if !requested {
        return false;
    }
    inspect_dds_file(src_path)
        .map(|h| h.mipmap_count > 1)
        .unwrap_or(false)
}

fn encode_dds_linear(
    img: &RgbaImage,
    generate_mipmaps: bool,
) -> (Result<Vec<u8>, AppError>, Option<String>) {
    encode_dds_with_format(img, ImageFormat::BC7RgbaUnorm, generate_mipmaps, "Linear")
}

pub(super) fn encode_dds_srgb(
    img: &RgbaImage,
    generate_mipmaps: bool,
) -> (Result<Vec<u8>, AppError>, Option<String>) {
    encode_dds_with_format(img, ImageFormat::BC7RgbaUnormSrgb, generate_mipmaps, "sRGB")
}

fn resolve_output_path(
    mod_root: &Path,
    rel_path: &str,
    default_path: &Path,
    is_variant_mode: bool,
) -> Result<PathBuf, AppError> {
    if is_variant_mode {
        variant_dds_path(mod_root, rel_path)
    } else {
        Ok(default_path.to_path_buf())
    }
}

/// Loads paired aux maps (`NormalMap`, `MetalMap`, `TransparencyMask`) and computes optional
/// multi-cluster override labels shared by both preview and apply pipelines.
type ClusterOverrideData = (Vec<u8>, u32, u32);

#[allow(clippy::too_many_arguments)]
fn load_aux_and_cluster(
    mod_root: &Path,
    game_type: GameType,
    entry_rel: &str,
    rel_lower: &str,
    target_kind: GlossyTargetKind,
    lm_src_path: &Path,
    rgba: &RgbaImage,
    diff_src_path: Option<&Path>,
    diffuse_rgba: Option<&RgbaImage>,
    resolved: &ResolvedGlossyParams,
) -> (
    Option<RgbaImage>,
    Option<RgbaImage>,
    Option<ClusterOverrideData>,
) {
    let profile = profile_mod(mod_root, game_type).ok();
    let prof_tex = profile.as_ref().and_then(|p| p.find_texture(entry_rel));
    let resolve_aux_src = |rel_opt: Option<String>| -> Option<PathBuf> {
        let rel = rel_opt?;
        let p = mod_root.join(rel);
        let src = source_or_backup(&p);
        src.is_file().then_some(src)
    };
    let has_clusters = !resolved.selected_cluster_ids.is_empty();
    let has_recolor = !resolved.effective_recolor_layers().is_empty();
    let aux_nm_src = has_clusters
        .then(|| {
            resolve_aux_src(
                prof_tex
                    .and_then(|t| t.paired_normal_rel.clone())
                    .or_else(|| resolve_paired_normal_map(mod_root, entry_rel)),
            )
        })
        .flatten();
    // Always load MetalMap whenever Outfit/Hair recolor OR clusters are active (401+ real GIMI mods).
    let aux_metal_src = (has_clusters || has_recolor)
        .then(|| {
            resolve_aux_src(
                prof_tex
                    .and_then(|t| t.paired_metal_rel.clone())
                    .or_else(|| resolve_paired_metal_map(mod_root, entry_rel)),
            )
        })
        .flatten();
    let aux_trans_src = resolve_aux_src(
        prof_tex
            .and_then(|t| t.paired_transparency_rel.clone())
            .or_else(|| resolve_paired_transparency_mask(mod_root, entry_rel)),
    );
    let aux_metal = aux_metal_src
        .as_deref()
        .and_then(|src| decode_source_rgba(src, Some(256)).ok());
    let aux_trans = aux_trans_src
        .as_deref()
        .and_then(|src| decode_source_rgba(src, Some(256)).ok());
    let cluster_override = has_clusters.then(|| {
        let cluster_key: ClusterCacheKey = (
            super::game_type_cache_key(game_type),
            target_kind,
            rel_lower.to_string(),
            file_stamp_key(lm_src_path),
            opt_file_stamp_key(diff_src_path),
            opt_file_stamp_key(aux_nm_src.as_deref()),
            opt_file_stamp_key(aux_metal_src.as_deref()),
            opt_file_stamp_key(aux_trans_src.as_deref()),
            resolved.cluster_k,
            rgba.width(),
            rgba.height(),
        );
        if let Ok(mut guard) = cluster_cache().lock() {
            if let Some(hit) = guard.get(&cluster_key) {
                return (**hit).clone();
            }
        }
        let aux_nm = aux_nm_src
            .as_deref()
            .and_then(|src| decode_source_rgba(src, Some(256)).ok());
        let aux = MaterialAuxMaps {
            normal_map: aux_nm.as_ref(),
            metal_map: aux_metal.as_ref(),
            transparency_mask: aux_trans.as_ref(),
        };
        let (labels, _, base) = cluster_materials_with_aux(
            game_type,
            target_kind,
            rel_lower,
            rgba,
            diffuse_rgba,
            &aux,
            resolved.cluster_k as usize,
        );
        let computed = (labels, base.width(), base.height());
        if let Ok(mut guard) = cluster_cache().lock() {
            guard.put(cluster_key, Arc::new(computed.clone()));
        }
        computed
    });
    (aux_trans, aux_metal, cluster_override)
}

/// Resolves paired NormalMap using cached `ModProfile` draw-call co-occurrence first,
/// falling back to legacy directory stem matching.
fn resolve_normal_map_with_profile(
    mod_root: &Path,
    game_type: GameType,
    entry_rel: &str,
) -> Option<String> {
    crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type)
        .ok()
        .and_then(|p| {
            p.find_texture(entry_rel)
                .and_then(|t| t.paired_normal_rel.clone())
        })
        .or_else(|| resolve_paired_normal_map(mod_root, entry_rel))
}

/// Checks whether `rel_path` is a hair sheet using `ModProfile` verified roles & 3D head/hair
/// draw anatomy first, falling back to filename conventions.
fn is_hair_entry_with_profile(
    mod_root: &Path,
    rel_path: &str,
    rel_lower: &str,
    game_type: GameType,
) -> bool {
    if let Ok(prof) =
        crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type)
    {
        if let Some(tex) = prof.find_texture(rel_path) {
            let confirmed = tex.confidence
                != crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous;
            if confirmed
                && tex.role
                    == crate::modules::library::application::mod_profile::TextureSemanticRole::HairDiffuse
            {
                return true;
            }
            if let Some(ref drel) = tex.paired_diffuse_rel {
                if let Some(dtex) = prof.find_texture(drel) {
                    if dtex.confidence
                        != crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous
                        && dtex.role
                            == crate::modules::library::application::mod_profile::TextureSemanticRole::HairDiffuse
                    {
                        return true;
                    }
                }
            }
        }
    }
    is_hair_texture_name(rel_lower, game_type)
}

/// Zeroes weapon-only, outer-cloth/sock shells (`parry3d`), and hair-only UV islands on
/// `skin_mask`, while preserving anatomical neck/ear skin (`UV_REGION_NECK_EARS`) on GIMI
/// `*HeadDiffuse.dds` (`Beidou`, `Zhongli`, `Albedo`, `Baizhu`, `Itto`, `Ayaka 2`, `Lan Yan`,
/// `Kuki`, `Sara`, `Lumine`) without ever tanning blonde/cream/pink hair strands.
fn apply_weapon_uv_exclusion(
    mod_root: &Path,
    tex_rel: &str,
    game_type: GameType,
    mask: &mut [u8],
    diffuse_rgba: Option<&RgbaImage>,
    w: u32,
    h: u32,
) {
    use crate::modules::library::application::mod_profile::{
        profile_mod, uv_projection, BodyArchetype,
    };
    let Ok(prof) = profile_mod(mod_root, game_type) else {
        return;
    };
    let is_face_tex = prof.find_texture(tex_rel).is_some_and(|t| {
        t.role == crate::modules::library::application::mod_profile::TextureSemanticRole::FaceDiffuse
    });
    if is_face_tex {
        return;
    }
    let Some(map) =
        uv_projection::project_uv_anatomy_map(mod_root, tex_rel, game_type, Some(&prof))
    else {
        return;
    };
    if prof.body_archetype == BodyArchetype::WeaponAttached {
        let keep = uv_projection::UV_REGION_TORSO
            | uv_projection::UV_REGION_LEGS
            | uv_projection::UV_REGION_HEAD_HAIR;
        if let Some(keep_mask) = map.exclude_only_mask(uv_projection::UV_REGION_WEAPON, keep, w, h)
        {
            if keep_mask.len() == mask.len() {
                for (m, &k) in mask.iter_mut().zip(keep_mask.iter()) {
                    *m = ((*m as u16 * k as u16) / 255) as u8;
                }
            }
        }
    }
    // Zero `parry3d`-detected outer cloth/sock/swimsuit shells ONLY on non-skin fabric pixels
    // (achromatic white/black socks or cool/vivid cloth) and abort if >38% of active skin would be
    // wiped (prevents multi-toggle stacked bodies like `Furina`, `Bronya`, `Citlali`, `Jahoda`,
    // `Kuki`, `Belle`, `Yanagi` from losing bare skin to overlapping toggle shells).
    if let (Some(keep_inner), Some(diff)) = (map.exclude_outer_cloth_mask(w, h), diffuse_rgba) {
        if keep_inner.len() == mask.len() && diff.dimensions() == (w, h) {
            let raw = diff.as_raw();
            let mut active_skin = 0_usize;
            let mut cloth_kills = 0_usize;
            let mut kill_flags = vec![false; mask.len()];
            for i in 0..mask.len() {
                if mask[i] <= 128 {
                    continue;
                }
                active_skin += 1;
                if keep_inner[i] < 128 {
                    let p = i * 4;
                    let (r, g, b) = (raw[p], raw[p + 1], raw[p + 2]);
                    let chroma = r.max(g).max(b).saturating_sub(r.min(g).min(b));
                    let warm_bare_skin = r >= g
                        && g >= b.saturating_sub(2)
                        && !(b > g.saturating_add(2) && r > g.saturating_add(16))
                        && r >= 110
                        && chroma >= 10
                        && (r as i16 - b as i16) >= 10;
                    if !warm_bare_skin {
                        kill_flags[i] = true;
                        cloth_kills += 1;
                    }
                }
            }
            if active_skin > 0 && cloth_kills > 0 && cloth_kills * 100 < active_skin * 38 {
                for (i, m) in mask.iter_mut().enumerate() {
                    if kill_flags[i] {
                        *m = 0;
                    }
                }
            }
        }
    }
    let tex_low = tex_rel.to_ascii_lowercase();
    let is_gimi_head_sheet = matches!(game_type, GameType::Gimi | GameType::Himi)
        && tex_low.contains("head")
        && !tex_low.contains("face");
    if is_gimi_head_sheet {
        // On GIMI `*HeadDiffuse.dds`, ears & upper necks sit strictly inside `UV_REGION_NECK_EARS`.
        // When the mod has NO separate own FaceDiffuse and `HeadDiffuse` itself embeds the built-in
        // face (`Keqing` native head), keep coherent warm face skin inside `mask` too!
        let has_embedded_face = prof.own_face_diffuse_rel.is_none() && {
            let hits = mask.iter().filter(|&&v| v > 128).count();
            hits >= 400 && hits * 100 <= mask.len() * 45
        };
        if has_embedded_face {
            return;
        }
        if let Some(neck_mask) = map.neck_ears_mask(w, h) {
            if neck_mask.len() == mask.len() {
                for (m, &nk) in mask.iter_mut().zip(neck_mask.iter()) {
                    *m = ((*m as u16 * nk as u16) / 255) as u8;
                }
            }
        } else {
            mask.fill(0);
        }
        return;
    }
    // Exclude pure HeadHair UV islands ONLY on shared body atlases that genuinely contain torso/legs
    // (`body_hits >= 32`) so head/face-only EFMI components (`Ardelia`, `Perlica`) never lose face skin.
    let body_keep = uv_projection::UV_REGION_TORSO
        | uv_projection::UV_REGION_LEGS
        | uv_projection::UV_REGION_NECK_EARS;
    let body_hits = map
        .flags
        .iter()
        .filter(|&&f| (f & (uv_projection::UV_REGION_TORSO | uv_projection::UV_REGION_LEGS)) != 0)
        .count();
    if body_hits >= 32 {
        if let Some(keep_mask) =
            map.exclude_only_mask(uv_projection::UV_REGION_HEAD_HAIR, body_keep, w, h)
        {
            if keep_mask.len() == mask.len() {
                for (m, &k) in mask.iter_mut().zip(keep_mask.iter()) {
                    *m = ((*m as u16 * k as u16) / 255) as u8;
                }
            }
        }
    }
}

/// Resolves the active leg stocking UV mask (`Auto` switches cleanly between bare leg skin on
/// swimsuit/shorts mods and leg tights/cloth on stocked mods, always excluding feet/shoes `<9.5%`
/// and sleeves/torso via `UvAnatomyMap::legs_above_shoes_mask`).
#[allow(clippy::too_many_arguments)]
fn resolve_stocking_mask(
    mod_root: &Path,
    tex_rel: &str,
    game_type: GameType,
    skin_mask: Option<&[u8]>,
    cloth_mask: &[u8],
    w: u32,
    h: u32,
    mode: StockingTargetMode,
) -> (Vec<u8>, bool) {
    let prof = profile_mod(mod_root, game_type).ok();
    let uv_map =
        uv_projection::project_uv_anatomy_map(mod_root, tex_rel, game_type, prof.as_deref());
    let leg_mask = uv_map
        .as_ref()
        .and_then(|m| m.legs_above_shoes_mask(w, h))
        .filter(|v| v.len() == cloth_mask.len());

    let Some(lm) = leg_mask else {
        // When 3D UV projection SUCCEEDED (`uv_map.is_some()`) and confirmed this texture carries
        // ZERO leg geometry (`EFMI Chen Qianyu` face/hair, `Gilberta` dress), never apply stocking!
        if uv_map.is_some() {
            return (vec![0_u8; cloth_mask.len()], false);
        }
        return match mode {
            StockingTargetMode::LegSkin => (
                skin_mask.unwrap_or(cloth_mask).to_vec(),
                skin_mask.is_some(),
            ),
            StockingTargetMode::Auto | StockingTargetMode::LegCloth => (cloth_mask.to_vec(), false),
        };
    };

    let leg_cloth: Vec<u8> = cloth_mask
        .iter()
        .zip(lm.iter())
        .map(|(&c, &l)| ((c as u16 * l as u16) / 255) as u8)
        .collect();
    let leg_skin: Option<Vec<u8>> = skin_mask.filter(|s| s.len() == lm.len()).map(|sm| {
        sm.iter()
            .zip(lm.iter())
            .map(|(&s, &l)| ((s as u16 * l as u16) / 255) as u8)
            .collect()
    });

    match mode {
        StockingTargetMode::LegCloth => (leg_cloth, false),
        StockingTargetMode::LegSkin => match leg_skin {
            Some(ls) => (ls, true),
            None => (leg_cloth, false),
        },
        StockingTargetMode::Auto => {
            if let Some(ls) = leg_skin {
                let skin_px = ls.iter().filter(|&&v| v > 128).count();
                let cloth_px = leg_cloth.iter().filter(|&&v| v > 128).count();
                let total_leg = (skin_px + cloth_px).max(1);
                // Bare-legged swimsuit/shorts/skirt mods: prefer bare leg skin inside `0.095..0.54 H`
                // whenever meaningful bare leg skin exists (`>= 22%` or `>= 96` px and `>= 15%`,
                // or `>= 10%` on EFMI where long boots/dresses share the leg atlas).
                let efmi_bare_leg =
                    game_type == GameType::Efmi && skin_px >= 16 && skin_px * 100 >= total_leg * 10;
                if (skin_px >= 24 && skin_px * 100 >= total_leg * 22)
                    || (skin_px >= 96 && skin_px * 100 >= total_leg * 15)
                    || efmi_bare_leg
                {
                    return (ls, true);
                }
            }
            // In `Auto` cloth-stocking fallback, restrict to pure leg-only cloth texels (zero
            // `UV_REGION_TORSO`) so one-piece bodysuits/swimsuits (`ZZMI Miyabi`) are never darkened.
            if let Some(pure_lm) = uv_map
                .as_ref()
                .and_then(|m| m.pure_leg_cloth_mask(w, h))
                .filter(|v| v.len() == cloth_mask.len())
            {
                let pure_cloth: Vec<u8> = cloth_mask
                    .iter()
                    .zip(pure_lm.iter())
                    .map(|(&c, &l)| ((c as u16 * l as u16) / 255) as u8)
                    .collect();
                (pure_cloth, false)
            } else if game_type == GameType::Zzmi {
                (vec![0_u8; cloth_mask.len()], false)
            } else {
                (leg_cloth, false)
            }
        }
    }
}

/// Applies Outfit Finish + 3D-projected leg-gated Stocking on Diffuse (supports both bare legs
/// above shoes and existing tights/leggings, with zero bleed onto sleeves/boots).
#[allow(clippy::too_many_arguments)]
fn apply_outfit_and_stocking_diffuse(
    mod_root: &Path,
    tex_rel: &str,
    game_type: GameType,
    img: &mut RgbaImage,
    skin_mask: Option<&[u8]>,
    cloth_mask: &[u8],
    resolved: &ResolvedGlossyParams,
) {
    let has_stocking =
        resolved.stocking_sheer > 0 || resolved.outfit_finish == OutfitFinishPreset::StockingSheen;
    if !has_stocking {
        apply_outfit_finish_diffuse(img, cloth_mask, resolved.outfit_finish, None, 0);
        return;
    }
    let (w, h) = img.dimensions();
    let (mut stocking_mask, is_bare_leg_skin) = resolve_stocking_mask(
        mod_root,
        tex_rel,
        game_type,
        skin_mask,
        cloth_mask,
        w,
        h,
        resolved.stocking_target,
    );
    // In `Auto` cloth-stocking mode, never grey/stain crisp opaque white socks or white skirts/dresses
    // (`Xingqiu2TS`, `Kokomi`, `Gilberta`). NEVER run this cutout when `is_bare_leg_skin == true`,
    // because fair anime bare legs (`RGB ~ 238,224,220`) otherwise get zeroed or zebra-striped!
    if resolved.stocking_target == StockingTargetMode::Auto && !is_bare_leg_skin {
        let raw = img.as_raw();
        for (i, m) in stocking_mask.iter_mut().enumerate() {
            if *m == 0 {
                continue;
            }
            let p = i * 4;
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            let min_c = r.min(g).min(b);
            let chroma = r.max(g).max(b).saturating_sub(min_c);
            if min_c >= 195 && chroma <= 24 {
                *m = 0;
            }
        }
    }
    // Smooth 128x128 UV-grid stocking boundaries on EFMI (`Chen Qianyu`, `Ardelia`, `Perlica`)
    // so horizontal thigh banding never appears.
    if game_type == GameType::Efmi {
        stocking_mask = feather_mask_3x3(&stocking_mask, w as usize, h as usize);
        stocking_mask = feather_mask_3x3(&stocking_mask, w as usize, h as usize);
    }
    // Gently attenuate stocking sheer darkening when stacked on heavily tanned/dark skin
    // so dark-skinned characters (`Candace`, `Xinyan`, `Iansan`, `Nicole-ebony`) never crush to black.
    let effective_sheer = if resolved.skin_tan_amount >= 40 {
        ((resolved.stocking_sheer as f32) * 0.72).round() as u8
    } else {
        resolved.stocking_sheer
    };

    if resolved.outfit_finish == OutfitFinishPreset::Off
        || resolved.outfit_finish == OutfitFinishPreset::StockingSheen
    {
        apply_outfit_finish_diffuse(
            img,
            &stocking_mask,
            resolved.outfit_finish,
            resolved.stocking_tint_hex.as_deref(),
            effective_sheer,
        );
    } else {
        apply_outfit_finish_diffuse(img, cloth_mask, resolved.outfit_finish, None, 0);
        apply_outfit_finish_diffuse(
            img,
            &stocking_mask,
            OutfitFinishPreset::Off,
            resolved.stocking_tint_hex.as_deref(),
            effective_sheer,
        );
    }
}

/// Applies Outfit Finish + 3D-projected leg-gated Stocking on LightMap/MaterialMap.
#[allow(clippy::too_many_arguments)]
fn apply_outfit_and_stocking_lightmap(
    mod_root: &Path,
    tex_rel: &str,
    game_type: GameType,
    rgba: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    skin_mask: Option<&[u8]>,
    cloth_mask: &[u8],
    resolved: &ResolvedGlossyParams,
    zzmi_mat_r_is_cutout: bool,
) {
    let has_stocking =
        resolved.stocking_sheer > 0 || resolved.outfit_finish == OutfitFinishPreset::StockingSheen;
    if !has_stocking {
        apply_outfit_finish_lightmap_with_cutout(
            rgba,
            target_kind,
            cloth_mask,
            resolved.outfit_finish,
            0,
            zzmi_mat_r_is_cutout,
        );
        return;
    }
    let (w, h) = rgba.dimensions();
    let (stocking_mask, _) = resolve_stocking_mask(
        mod_root,
        tex_rel,
        game_type,
        skin_mask,
        cloth_mask,
        w,
        h,
        resolved.stocking_target,
    );

    if resolved.outfit_finish == OutfitFinishPreset::Off
        || resolved.outfit_finish == OutfitFinishPreset::StockingSheen
    {
        apply_outfit_finish_lightmap_with_cutout(
            rgba,
            target_kind,
            &stocking_mask,
            resolved.outfit_finish,
            resolved.stocking_sheer,
            zzmi_mat_r_is_cutout,
        );
    } else {
        apply_outfit_finish_lightmap_with_cutout(
            rgba,
            target_kind,
            cloth_mask,
            resolved.outfit_finish,
            0,
            zzmi_mat_r_is_cutout,
        );
        apply_outfit_finish_lightmap_with_cutout(
            rgba,
            target_kind,
            &stocking_mask,
            OutfitFinishPreset::Off,
            resolved.stocking_sheer,
            zzmi_mat_r_is_cutout,
        );
    }
}

fn build_inverted_cloth_mask(
    skin_mask: Option<&[u8]>,
    total: usize,
    lm_img: &RgbaImage,
    target_kind: GlossyTargetKind,
    zzmi_mat_r_is_cutout: bool,
) -> Vec<u8> {
    let raw = lm_img.as_raw();
    let use_mat_r_cutout = target_kind == GlossyTargetKind::ZzmiMaterialMap && zzmi_mat_r_is_cutout;
    (0..total)
        .map(|i| {
            let p = i * 4;
            if use_mat_r_cutout && raw[p] > 16 {
                return 0;
            }
            match skin_mask {
                Some(sm) => 255_u8.saturating_sub(sm[i]),
                None => 255,
            }
        })
        .collect()
}

fn is_eye_or_iris_texture_name(rel_path_lower: &str) -> bool {
    let file_name = rel_path_lower
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(rel_path_lower);
    const EYE_TOKENS: &[&str] = &[
        "eye",
        "iris",
        "pupil",
        "eyeball",
        "cornea",
        "lash",
        "brow",
        "sclera",
        "expression",
    ];
    EYE_TOKENS.iter().any(|tok| file_name.contains(tok))
}

pub(crate) fn is_hair_texture_name(rel_path_lower: &str, game_type: GameType) -> bool {
    let file_name = rel_path_lower
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(rel_path_lower);
    if file_name.contains("face")
        || file_name.contains("headless")
        || is_eye_or_iris_texture_name(file_name)
    {
        return false;
    }
    const WEAPON_PROP_TOKENS: &[&str] = &[
        "weapon", "axe", "guitar", "sword", "claymore", "polearm", "lance", "spear", "catalyst",
        "gun", "saw", "blade", "scythe", "staff", "shield", "wing", "glider", "halo", "prop",
    ];
    if WEAPON_PROP_TOKENS.iter().any(|tok| file_name.contains(tok)) {
        return false;
    }
    const HAIR_TOKENS: &[&str] = &["hair", "bangs", "ponytail", "twintail", "braid", "ahoge"];
    if HAIR_TOKENS.iter().any(|tok| file_name.contains(tok)) {
        return true;
    }
    // In GIMI/HIMI, `*HeadDiffuse.dds` is the hair+accessories sheet (`*FaceHeadDiffuse` is face).
    // In SRMI/ZZMI, `*HeadADiffuse.dds` is the character's FACE, while hair uses `*HairADiffuse.dds`.
    !matches!(game_type, GameType::Srmi | GameType::Zzmi) && file_name.contains("head")
}

/// Fast 1-pass separable 3x3 tent feather blur (`[1, 2, 1] / 4`) to soften BC7 UV pick edges.
fn feather_mask_3x3(mask: &[u8], w: usize, h: usize) -> Vec<u8> {
    if w < 3 || h < 3 || mask.len() != w * h {
        return mask.to_vec();
    }
    let mut horiz = vec![0_u8; w * h];
    for y in 0..h {
        let row = y * w;
        horiz[row] = mask[row];
        horiz[row + w - 1] = mask[row + w - 1];
        for x in 1..(w - 1) {
            let v =
                mask[row + x - 1] as u16 + (mask[row + x] as u16) * 2 + mask[row + x + 1] as u16;
            horiz[row + x] = (v >> 2) as u8;
        }
    }
    let mut out = vec![0_u8; w * h];
    for y in 0..h {
        let row = y * w;
        if y == 0 || y == h - 1 {
            out[row..row + w].copy_from_slice(&horiz[row..row + w]);
            continue;
        }
        let up = (y - 1) * w;
        let dn = (y + 1) * w;
        for x in 0..w {
            let v = horiz[up + x] as u16 + (horiz[row + x] as u16) * 2 + horiz[dn + x] as u16;
            out[row + x] = (v >> 2) as u8;
        }
    }
    out
}

/// Protects gold/silver metallic trim (`LightMap.R >= 160`) on Hoyo LightMaps so Outfit/Hair
/// recolor preserves ornaments, buttons, and jewelry naturally. Skips suppression when `LightMap.R`
/// is actually Genshin's hair anisotropic specular channel (`>= 25%` of hair) or a glossy-baked
/// white-R cloth LightMap (`>= 72%` of outfit).
fn apply_metallic_protection(
    mask: &mut [u8],
    lm_ref: &RgbaImage,
    target_kind: GlossyTargetKind,
    is_hair: bool,
    is_shared_body_hair: bool,
    dw: u32,
    dh: u32,
) {
    let is_hoyo_lm = matches!(
        target_kind,
        GlossyTargetKind::GimiLightMap
            | GlossyTargetKind::SrmiLightMap
            | GlossyTargetKind::HimiLightMap
    );
    if !is_hoyo_lm {
        return;
    }
    let (lw, lh) = lm_ref.dimensions();
    if lw == 0 || lh == 0 || dw == 0 || dh == 0 {
        return;
    }
    let is_srmi_lm = target_kind == GlossyTargetKind::SrmiLightMap;
    let lm_raw = lm_ref.as_raw();

    if is_hair && !is_srmi_lm {
        // V6 GIMI/HIMI Hair vs Metallic Accessory Discrimination (`Jahoda` `BodyB` goggles vs
        // `BodyA` dark-brown hair):
        // - True opaque metal / goggle glass encodes `LM.R >= 220` with low Material-ID alpha
        //   (`LM.A <= 24`, metallic shader) -> ALWAYS protect even at 96%+ coverage!
        // - Anisotropic Genshin hair specular encodes `LM.R ∈ 160..241` with high Material-ID
        //   alpha (`LM.A >= 96`, hair shader) -> keep 100% recolorable!
        // - Mid-alpha hardware (`24 < LM.A < 96`) keeps a conservative `25%` full-sheet guard
        //   so pure-hair legacy sheets never get hollowed out.
        let mut mid_alpha_masked = 0_usize;
        let mut mid_alpha_high_metal = 0_usize;
        let step_y = (dh as usize / 96).max(1);
        let step_x = (dw as usize / 96).max(1);
        for y in (0..dh as usize).step_by(step_y) {
            let ly = (y * lh as usize) / dh as usize;
            let row = y * dw as usize;
            for x in (0..dw as usize).step_by(step_x) {
                if mask[row + x] <= 128 {
                    continue;
                }
                let lx = (x * lw as usize) / dw as usize;
                let p = (ly * lw as usize + lx) * 4;
                let lm_a = lm_raw[p + 3];
                if lm_a > 24 && lm_a < 96 {
                    mid_alpha_masked += 1;
                    if lm_raw[p] > 160 {
                        mid_alpha_high_metal += 1;
                    }
                }
            }
        }
        let protect_mid_alpha = mid_alpha_masked > 0
            && (is_shared_body_hair || mid_alpha_high_metal * 100 < mid_alpha_masked * 25);

        for y in 0..dh as usize {
            let ly = (y * lh as usize) / dh as usize;
            let row = y * dw as usize;
            for x in 0..dw as usize {
                let idx = row + x;
                if mask[idx] == 0 {
                    continue;
                }
                let lx = (x * lw as usize) / dw as usize;
                let p = (ly * lw as usize + lx) * 4;
                let metal = lm_raw[p];
                let lm_a = lm_raw[p + 3];
                if lm_a <= 24 {
                    if metal >= 220 {
                        mask[idx] = 0;
                    } else if metal > 160 {
                        let keep = (220 - metal) as u32 * 255 / 60;
                        mask[idx] = ((mask[idx] as u32 * keep) / 255) as u8;
                    }
                } else if lm_a >= 96 {
                    // Anisotropic hair shader band: protect only extreme pure-chrome pins (`>= 242`).
                    if metal >= 242 {
                        mask[idx] = 0;
                    }
                } else if protect_mid_alpha {
                    if metal >= 225 {
                        mask[idx] = 0;
                    } else if metal > 160 {
                        let keep = (225 - metal) as u32 * 255 / 65;
                        mask[idx] = ((mask[idx] as u32 * keep) / 255) as u8;
                    }
                }
            }
        }
        return;
    }

    let mut masked_samples = 0_usize;
    let mut high_metal_samples = 0_usize;
    let step_y = (dh as usize / 96).max(1);
    let step_x = (dw as usize / 96).max(1);
    for y in (0..dh as usize).step_by(step_y) {
        let ly = (y * lh as usize) / dh as usize;
        let row = y * dw as usize;
        for x in (0..dw as usize).step_by(step_x) {
            if mask[row + x] <= 128 {
                continue;
            }
            masked_samples += 1;
            let lx = (x * lw as usize) / dw as usize;
            let p = (ly * lw as usize + lx) * 4;
            let metal = if is_srmi_lm { lm_raw[p + 2] } else { lm_raw[p] };
            if metal > 160 {
                high_metal_samples += 1;
            }
        }
    }
    let max_pct = 72;
    if masked_samples > 0 && high_metal_samples * 100 >= masked_samples * max_pct {
        return;
    }

    for y in 0..dh as usize {
        let ly = (y * lh as usize) / dh as usize;
        for x in 0..dw as usize {
            let lx = (x * lw as usize) / dw as usize;
            let p = (ly * lw as usize + lx) * 4;
            // GIMI/HIMI encode metallic trim in LightMap.R; HSR (SRMI) stores Ambient Occlusion
            // (~255 on lit hair/cloth) in LightMap.R and Metallic/Specular Intensity in LightMap.B.
            let metal = if is_srmi_lm { lm_raw[p + 2] } else { lm_raw[p] };
            if metal >= 225 {
                mask[y * dw as usize + x] = 0;
            } else if metal > 160 {
                let keep = (225 - metal) as u32 * 255 / 65;
                let idx = y * dw as usize + x;
                mask[idx] = ((mask[idx] as u32 * keep) / 255) as u8;
            }
        }
    }
}

/// Detects Genshin/HoYo view-space spherical environment matcap `MetalMap.dds` textures
/// (square `<= 512px`, dark outer corners, bright metallic orb in center) so they are never
/// misapplied as UV-space masks punching circular holes in hair (`Ayaka`) or outfits.
fn looks_like_sphere_matcap(metal_img: &RgbaImage) -> bool {
    let (mw, mh) = metal_img.dimensions();
    if mw != mh || !(32..=512).contains(&mw) {
        return false;
    }
    let raw = metal_img.as_raw();
    let sample_luma = |x: u32, y: u32| -> f32 {
        let p = ((y.min(mh - 1) * mw + x.min(mw - 1)) as usize) * 4;
        (raw[p] as f32 + raw[p + 1] as f32 + raw[p + 2] as f32) / 3.0
    };
    let m = (mw / 16).max(2);
    let corners = [
        sample_luma(m, m),
        sample_luma(mw - 1 - m, m),
        sample_luma(m, mh - 1 - m),
        sample_luma(mw - 1 - m, mh - 1 - m),
    ];
    let corner_max = corners.into_iter().fold(0.0_f32, f32::max);
    let corner_avg = corners.iter().sum::<f32>() / 4.0;
    let cx = mw / 2;
    let cy = mh / 2;
    let r = (mw / 6).max(2);
    let center_avg = (sample_luma(cx, cy)
        + sample_luma(cx - r, cy)
        + sample_luma(cx + r, cy)
        + sample_luma(cx, cy - r)
        + sample_luma(cx, cy + r))
        / 5.0;
    corner_max <= 72.0 && center_avg >= (corner_avg * 2.0 + 45.0)
}

/// Protects metallic hardware/ornaments marked inside a dedicated paired UV-space `MetalMap.dds`
/// during Outfit/Hair Recolor while skipping view-space sphere matcaps and full-sheet overrides.
fn apply_metal_map_protection(
    mask: &mut [u8],
    metal_img: &RgbaImage,
    is_hair: bool,
    dw: u32,
    dh: u32,
) {
    let (mw, mh) = metal_img.dimensions();
    if mw == 0 || mh == 0 || dw == 0 || dh == 0 || mask.len() != (dw as usize) * (dh as usize) {
        return;
    }
    if looks_like_sphere_matcap(metal_img) {
        return;
    }
    let mraw = metal_img.as_raw();
    let mut masked_samples = 0_usize;
    let mut high_metal_samples = 0_usize;
    let step_y = (dh as usize / 96).max(1);
    let step_x = (dw as usize / 96).max(1);
    for y in (0..dh as usize).step_by(step_y) {
        let my = (y * mh as usize) / dh as usize;
        let row = y * dw as usize;
        for x in (0..dw as usize).step_by(step_x) {
            if mask[row + x] <= 128 {
                continue;
            }
            masked_samples += 1;
            let mx = (x * mw as usize) / dw as usize;
            let p = (my * mw as usize + mx) * 4;
            if mraw[p].max(mraw[p + 1]) > 165 {
                high_metal_samples += 1;
            }
        }
    }
    let max_pct = if is_hair { 30 } else { 72 };
    if masked_samples > 0 && high_metal_samples * 100 >= masked_samples * max_pct {
        return;
    }
    for y in 0..dh as usize {
        let my = (y * mh as usize) / dh as usize;
        let row = y * dw as usize;
        for x in 0..dw as usize {
            let mx = (x * mw as usize) / dw as usize;
            let p = (my * mw as usize + mx) * 4;
            let metal = mraw[p].max(mraw[p + 1]);
            if metal >= 220 {
                mask[row + x] = 0;
            } else if metal > 165 {
                let keep = (220 - metal) as u32 * 255 / 55;
                mask[row + x] = ((mask[row + x] as u32 * keep) / 255) as u8;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_recolor_mask(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_path_lower: &str,
    lm_ref: &RgbaImage,
    diff_ref: Option<&RgbaImage>,
    skin_mask: Option<&[u8]>,
    target: RecolorTarget,
    custom_seed: Option<&CustomUvSeed>,
    profile: Option<&ModProfile>,
    zzmi_mat_r_is_cutout: bool,
) -> Option<Vec<u8>> {
    let (w, h) = lm_ref.dimensions();
    let total = (w as usize) * (h as usize);
    let anatomy = profile
        .map(|p| p.texture_anatomy(rel_path_lower))
        .unwrap_or(DrawAnatomyKind::Unknown);
    let profile_is_hair = profile
        .and_then(|p| p.find_texture(rel_path_lower).map(|t| (p, t)))
        .is_some_and(|(p, t)| {
            t.confidence != RoleConfidence::Ambiguous
                && (t.role == TextureSemanticRole::HairDiffuse
                    || t.paired_diffuse_rel
                        .as_deref()
                        .and_then(|d| p.find_texture(d))
                        .is_some_and(|dt| {
                            dt.confidence != RoleConfidence::Ambiguous
                                && dt.role == TextureSemanticRole::HairDiffuse
                        }))
        });

    match target {
        RecolorTarget::Off => None,
        RecolorTarget::CustomUv => {
            let is_diffuse_only = target_kind.is_diffuse_only();
            let pick_base = if is_diffuse_only {
                diff_ref.unwrap_or(lm_ref)
            } else {
                lm_ref
            };
            custom_seed.map(|seed| {
                pick_uv_island_mask(
                    pick_base,
                    diff_ref,
                    is_diffuse_only,
                    seed.u,
                    seed.v,
                    seed.tolerance,
                )
                .0
            })
        }
        RecolorTarget::Hair => {
            if anatomy == DrawAnatomyKind::Weapon || target_kind == GlossyTargetKind::FaceDiffuse {
                return None;
            }
            let file_name = rel_path_lower
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(rel_path_lower);
            if file_name.contains("face") || is_eye_or_iris_texture_name(rel_path_lower) {
                return None;
            }
            // Enforce strict Col 3 vs Col 8 parity: if `ModProfile` classifies this texture as
            // `FaceDiffuse` (even `Ambiguous`, e.g. `EFMI Ardelia` `278e343e-1-DiffuseMap.dds`),
            // NEVER let `anatomy == HeadHair` admit it into `RecolorTarget::Hair`.
            let profile_is_face = profile
                .and_then(|p| p.find_texture(rel_path_lower))
                .is_some_and(|t| t.role == TextureSemanticRole::FaceDiffuse);
            if profile_is_face {
                return None;
            }
            // On EFMI, require explicit `profile_is_hair` or `hair` filename (never admit mixed
            // `BodyDiffuse` sheets like `Chen Qianyu` just because `anatomy == HeadHair`).
            // Skip the skin-coverage block ONLY when `profile_is_hair` is confirmed (e.g. `Perlica`
            // Component-0 blonde hair whose warm gold tones mimic skin RGB).
            if game_type == GameType::Efmi {
                if !profile_is_hair && !file_name.contains("hair") {
                    return None;
                }
                if !profile_is_hair {
                    if let Some(sm) = skin_mask {
                        let dr = diff_ref.unwrap_or(lm_ref).as_raw();
                        let mut non_gutter = 0_usize;
                        let mut skin_hits = 0_usize;
                        for (idx, &m) in sm.iter().enumerate() {
                            let p = idx * 4;
                            if dr[p] as u16 + dr[p + 1] as u16 + dr[p + 2] as u16 > 12 {
                                non_gutter += 1;
                                if m > 128 {
                                    skin_hits += 1;
                                }
                            }
                        }
                        if non_gutter > 0 && skin_hits * 100 >= non_gutter * 22 {
                            return None;
                        }
                    }
                }
            }
            let is_zzmi_head_subdir = game_type == GameType::Zzmi
                && (rel_path_lower.starts_with("head/")
                    || rel_path_lower.contains("/head/")
                    || rel_path_lower.starts_with("hair/")
                    || rel_path_lower.contains("/hair/"))
                && !file_name.contains("face")
                && !file_name.contains("body")
                && !is_eye_or_iris_texture_name(rel_path_lower);
            let is_efmi_hair_sheet = game_type == GameType::Efmi
                && target_kind == GlossyTargetKind::BodyDiffuse
                && !file_name.contains("face")
                && !is_eye_or_iris_texture_name(rel_path_lower)
                && (profile_is_hair || file_name.contains("hair"));
            // Dedicated `*Body*` sheets (e.g. ZZMI Miyabi) only pass when 3D draw anatomy proves
            // dedicated hair/head geometry lives on this sheet (e.g. Genshin 5.x Natlan `Citlali`,
            // `Jahoda`), where `apply_recolor_layers_to_diffuse` strictly intersects with
            // `head_hair_only_mask` so body/legs/outfits stay 100% untouched.
            if file_name.contains("body")
                && !file_name.contains("hair")
                && !profile_is_hair
                && anatomy != DrawAnatomyKind::HeadHair
            {
                return None;
            }
            if !profile_is_hair
                && anatomy != DrawAnatomyKind::HeadHair
                && !is_hair_texture_name(rel_path_lower, game_type)
                && !is_zzmi_head_subdir
                && !is_efmi_hair_sheet
            {
                return None;
            }
            let head_is_hair = !matches!(game_type, GameType::Srmi | GameType::Zzmi);
            // On ZZMI, if 3D draw anatomy proves a `*Hair*` sheet is actually shared with body/legs
            // (`Miyabi` binds `LegsA -> MiyabiHairADiffuse.dds`!), keep `skin_mask` subtracted so
            // bare legs/arms/face stay 100% untouched while pure hair sheets recolor freely.
            let zzmi_shared_with_body = game_type == GameType::Zzmi
                && matches!(anatomy, DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs);
            // On EFMI, confirmed `profile_is_hair` (`Perlica Components-0` blonde hair) stays
            // full-sheet so blonde hair isn't subtracted by skin heuristics; unconfirmed sheets subtract skin.
            let pure_hair_sheet = (game_type == GameType::Efmi && profile_is_hair)
                || (game_type != GameType::Efmi
                    && !zzmi_shared_with_body
                    && ((profile_is_hair && !file_name.contains("body"))
                        || (file_name.contains("hair") && !file_name.contains("body"))
                        || (anatomy == DrawAnatomyKind::HeadHair && !file_name.contains("body"))
                        || (head_is_hair
                            && file_name.contains("head")
                            && !file_name.contains("face")
                            && !file_name.contains("body")
                            && skin_mask
                                .map(|sm| {
                                    let mut non_gutter = 0_usize;
                                    let mut skin_hits = 0_usize;
                                    let dr = diff_ref.unwrap_or(lm_ref).as_raw();
                                    for (idx, &m) in sm.iter().enumerate() {
                                        let p = idx * 4;
                                        if dr[p] as u16 + dr[p + 1] as u16 + dr[p + 2] as u16 > 12 {
                                            non_gutter += 1;
                                            if m > 128 {
                                                skin_hits += 1;
                                            }
                                        }
                                    }
                                    non_gutter > 0 && skin_hits * 100 > non_gutter * 30
                                })
                                .unwrap_or(false))));
            Some(build_inverted_cloth_mask(
                if pure_hair_sheet { None } else { skin_mask },
                total,
                lm_ref,
                target_kind,
                zzmi_mat_r_is_cutout,
            ))
        }
        RecolorTarget::Outfit => {
            let file_name = rel_path_lower
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(rel_path_lower);
            // Strictly exclude face, eye, weapon, and hair sheets so Outfit recolor never tints skin, eyes, weapons, or hair.
            if target_kind == GlossyTargetKind::FaceDiffuse
                || anatomy == DrawAnatomyKind::Weapon
                || anatomy == DrawAnatomyKind::HeadHair
                || profile_is_hair
                || (game_type == GameType::Efmi
                    && anatomy == DrawAnatomyKind::Accessory
                    && w <= 512
                    && h <= 512)
                || file_name.contains("face")
                || is_eye_or_iris_texture_name(rel_path_lower)
                || is_hair_texture_name(rel_path_lower, game_type)
            {
                return None;
            }
            Some(build_inverted_cloth_mask(
                skin_mask,
                total,
                lm_ref,
                target_kind,
                zzmi_mat_r_is_cutout,
            ))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_recolor_layers_to_diffuse(
    mod_root: Option<&Path>,
    target_diffuse_rel: Option<&str>,
    game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_lower: &str,
    diff_img: &mut RgbaImage,
    lm_ref: &RgbaImage,
    skin_mask_lm: Option<&[u8]>,
    cluster_override: Option<&[u8]>,
    aux_trans: Option<&RgbaImage>,
    aux_metal: Option<&RgbaImage>,
    resolved: &ResolvedGlossyParams,
    app_data_dir: Option<&Path>,
) {
    let layers = resolved.effective_recolor_layers();
    if layers.is_empty() {
        return;
    }
    let (dw, dh) = diff_img.dimensions();
    let (lw, lh) = lm_ref.dimensions();
    let profile = mod_root.and_then(|r| profile_mod(r, game_type).ok());
    let zzmi_r_cutout = profile
        .as_ref()
        .map(|p| p.channel_map.zzmi_mat_r_is_cutout)
        .unwrap_or(true);

    // Pre-build combined exclusion shield from any `CustomUv` layers marked `exclude_mode = true`.
    let mut exclude_shield = vec![0_u8; (dw as usize) * (dh as usize)];
    let mut has_exclude = false;
    for layer in &layers {
        if layer.target == RecolorTarget::CustomUv && layer.exclude_mode {
            if let Some(raw_ex) = resolve_recolor_mask(
                game_type,
                target_kind,
                rel_lower,
                lm_ref,
                Some(diff_img),
                skin_mask_lm,
                RecolorTarget::CustomUv,
                layer
                    .custom_uv_seed
                    .as_ref()
                    .or(resolved.custom_uv_seed.as_ref()),
                profile.as_deref(),
                zzmi_r_cutout,
            ) {
                let feathered = feather_mask_3x3(&raw_ex, dw as usize, dh as usize);
                for (dst, src) in exclude_shield.iter_mut().zip(feathered.iter()) {
                    *dst = (*dst).max(*src);
                }
                has_exclude = true;
            }
        }
    }

    // Lazily project 3D UV anatomy / hair root-to-tip height map once if needed.
    let mut cached_uv_map: Option<Option<uv_projection::UvAnatomyMap>> = None;
    let mut cached_hair_height: Option<Option<uv_projection::HairHeightProjection>> = None;

    for layer in layers {
        if layer.target == RecolorTarget::CustomUv && layer.exclude_mode {
            continue;
        }
        let mut skip_efmi_hash_eye_guard = false;
        let rc_opt = match layer.target {
            RecolorTarget::Off => None,
            RecolorTarget::Hair => {
                let direct = resolve_recolor_mask(
                    game_type,
                    target_kind,
                    rel_lower,
                    lm_ref,
                    Some(diff_img),
                    skin_mask_lm,
                    RecolorTarget::Hair,
                    resolved.custom_uv_seed.as_ref(),
                    profile.as_deref(),
                    zzmi_r_cutout,
                );
                let gimi_natlan_shared = game_type == GameType::Gimi
                    && target_kind != GlossyTargetKind::FaceDiffuse
                    && !rel_lower.contains("face")
                    && !rel_lower.contains("dress")
                    && rel_lower.contains("body")
                    && !profile.as_ref().is_some_and(|p| {
                        p.textures.iter().any(|t| {
                            let l = t.rel_path.to_ascii_lowercase();
                            let f = l.rsplit(['/', '\\']).next().unwrap_or(&l);
                            t.role.is_diffuse()
                                && !f.contains("face")
                                && !f.contains("body")
                                && (f.contains("head") || f.contains("hair"))
                        })
                    });
                // GIMI shared `*Body*` back-hair sheets (`Citlali` packing `hair 1` / `hair 1 braids`
                // on `CitlaliBodyDiffuse.dds` even when `CitlaliHeadDiffuse.dds` exists): isolate pure
                // 3D `UV_REGION_HEAD_HAIR` cells with non-skin cloth mask so torso/legs stay untouched.
                let gimi_body_with_3d_hair = game_type == GameType::Gimi
                    && !gimi_natlan_shared
                    && target_kind != GlossyTargetKind::FaceDiffuse
                    && !rel_lower.contains("face")
                    && !rel_lower.contains("dress")
                    && rel_lower.contains("body");
                // EFMI hash-named hair+upper-body atlases (`Ardelia` `278e343e-1-DiffuseMap.dds`)
                // when the mod has no confirmed dedicated `HairDiffuse`: isolate hair strictly via
                // 3D `head_hair_only_mask` (rejects literal `*face*` textures).
                let efmi_hash_uv_hair = game_type == GameType::Efmi
                    && target_kind.is_diffuse_only()
                    && dw.max(dh) > 512
                    && !rel_lower.contains("face")
                    && !is_eye_or_iris_texture_name(rel_lower)
                    && !profile.as_ref().is_some_and(|p| {
                        p.textures.iter().any(|t| {
                            t.role == TextureSemanticRole::HairDiffuse
                                && t.confidence != RoleConfidence::Ambiguous
                        })
                    });
                // ZZMI shared-body (`Belle` `BelleBodyADiffuse`) & hash-named (`Ellen` `7f89a2b3`)
                // hair sheets: when the mod has no dedicated `*Hair*Diffuse` texture, isolate the
                // hair region strictly via 3D `head_hair_only_mask` with `skin_mask` subtracted.
                let zzmi_shared_or_hash_hair = game_type == GameType::Zzmi
                    && target_kind != GlossyTargetKind::FaceDiffuse
                    && !rel_lower.contains("face")
                    && !is_eye_or_iris_texture_name(rel_lower)
                    && !profile.as_ref().is_some_and(|p| {
                        p.textures.iter().any(|t| {
                            let l = t.rel_path.to_ascii_lowercase();
                            let f = l.rsplit(['/', '\\']).next().unwrap_or(&l);
                            (t.role == TextureSemanticRole::HairDiffuse
                                && t.confidence != RoleConfidence::Ambiguous)
                                || (t.role.is_diffuse()
                                    && !f.contains("face")
                                    && f.contains("hair"))
                        })
                    });
                let build_shared_uv_hair = |cached_uv_map: &mut Option<
                    Option<uv_projection::UvAnatomyMap>,
                >|
                 -> Option<Vec<u8>> {
                    let (Some(root), Some(diff_rel)) = (mod_root, target_diffuse_rel) else {
                        return None;
                    };
                    let map_opt = cached_uv_map.get_or_insert_with(|| {
                        uv_projection::project_uv_anatomy_map(
                            root,
                            diff_rel,
                            game_type,
                            profile.as_deref(),
                        )
                    });
                    map_opt.as_ref().and_then(|m| {
                        let hair_only = m.head_hair_only_mask(lw, lh)?;
                        if gimi_natlan_shared {
                            // On GIMI Natlan shared `*Body*` atlases (`Jahoda`), `head_hair_only_mask`
                            // ALREADY isolates 3D hair geometry (excluding body/legs/face socket/forehead
                            // accessory bones). Do NOT subtract `skin_mask_lm` inside pure `HEAD_HAIR` —
                            // warm brown/blonde `LM.A=0` hair (`Jahoda` `b0` RGB=144,136,123) otherwise
                            // gets falsely classified as skin and 74% erased!
                            // Also reject predominantly metallic accessory sub-sheets (`BodyB` goggles/strap)
                            // where >= 30% of hair-region pixels are opaque metal (`LM.R >= 180 && LM.A <= 24`).
                            let lm_raw = lm_ref.as_raw();
                            let mut hair_px = 0_usize;
                            let mut metal_acc_px = 0_usize;
                            for (idx, &hv) in hair_only.iter().enumerate() {
                                if hv <= 128 {
                                    continue;
                                }
                                hair_px += 1;
                                let p = idx * 4;
                                if lm_raw[p] >= 180 && lm_raw[p + 3] <= 24 {
                                    metal_acc_px += 1;
                                }
                            }
                            if hair_px > 0 && metal_acc_px * 100 >= hair_px * 30 {
                                return None;
                            }
                            let neck_ears_keep = m.exclude_only_mask(
                                uv_projection::UV_REGION_NECK_EARS,
                                uv_projection::UV_REGION_HEAD_HAIR,
                                lw,
                                lh,
                            );
                            return Some(match neck_ears_keep {
                                Some(nk) if nk.len() == hair_only.len() => hair_only
                                    .into_iter()
                                    .zip(nk)
                                    .map(|(h_v, k_v)| ((h_v as u16 * k_v as u16) / 255) as u8)
                                    .collect(),
                                _ => hair_only,
                            });
                        }
                        if efmi_hash_uv_hair {
                            // On EFMI hash-named hair+body mega-atlases (`Ardelia`
                            // `278e343e-1-DiffuseMap.dds`), `head_hair_only_mask` ALREADY isolates
                            // pure 3D hair geometry (excluding body/legs/face socket). Do NOT
                            // subtract `skin_mask_lm` inside pure `HEAD_HAIR` — pale peach-blonde
                            // hair tiles share skin RGB and would otherwise be 100% erased!
                            let neck_ears_keep = m.exclude_only_mask(
                                uv_projection::UV_REGION_NECK_EARS,
                                uv_projection::UV_REGION_HEAD_HAIR,
                                lw,
                                lh,
                            );
                            return Some(match neck_ears_keep {
                                Some(nk) if nk.len() == hair_only.len() => hair_only
                                    .into_iter()
                                    .zip(nk)
                                    .map(|(h_v, k_v)| ((h_v as u16 * k_v as u16) / 255) as u8)
                                    .collect(),
                                _ => hair_only,
                            });
                        }
                        let cloth = build_inverted_cloth_mask(
                            skin_mask_lm,
                            (lw as usize) * (lh as usize),
                            lm_ref,
                            target_kind,
                            zzmi_r_cutout,
                        );
                        Some(
                            hair_only
                                .into_iter()
                                .zip(cloth)
                                .map(|(h_v, c_v)| ((h_v as u16 * c_v as u16) / 255) as u8)
                                .collect(),
                        )
                    })
                };

                // GIMI Natlan shared `*Body*` sheets (`Jahoda` `BodyA`/`BodyB`) MUST use 3D
                // `head_hair_only_mask` FIRST (before `direct`), so `BodyA` keeps warm-brown
                // `LM.A=0` hair strands intact while metallic `BodyB` accessory sheets return `None`.
                if gimi_natlan_shared {
                    build_shared_uv_hair(&mut cached_uv_map)
                } else if direct.is_some() {
                    direct
                } else if gimi_body_with_3d_hair {
                    // When a GIMI mod ALREADY has a dedicated `*HeadDiffuse.dds`, only admit
                    // 3D-projected hair on `*BodyDiffuse.dds` (`Citlali` lower back hair) if the
                    // candidate pixels match the character's `*HeadDiffuse` hair color — rejects
                    // white hoods (`Zhongli`), red dresses (`Klee`), and veils (`Rosaria`)!
                    let cand = build_shared_uv_hair(&mut cached_uv_map);
                    cand.and_then(|mask_lm| {
                        let (Some(root), Some(prof_ref)) = (mod_root, profile.as_deref()) else {
                            return None;
                        };
                        let (hl, ha, hb) = sample_gimi_head_hair_oklab(root, prof_ref)?;
                        let resized = resize_mask_if_needed(&mask_lm, lw, lh, dw, dh);
                        let dr = diff_img.as_raw();
                        let step = ((dw as usize * dh as usize) / 4096).max(1);
                        let (mut sl, mut sa, mut sb, mut n) = (0.0_f64, 0.0_f64, 0.0_f64, 0_usize);
                        let mut i = 0_usize;
                        while i < resized.len() {
                            if resized[i] > 128 {
                                let p = i * 4;
                                if dr[p] > 8 || dr[p + 1] > 8 || dr[p + 2] > 8 {
                                    let (ol, oa, ob) = srgb_to_oklab(dr[p], dr[p + 1], dr[p + 2]);
                                    sl += ol as f64;
                                    sa += oa as f64;
                                    sb += ob as f64;
                                    n += 1;
                                }
                            }
                            i += step;
                        }
                        if n < 24 {
                            return None;
                        }
                        let (ml, ma, mb) = (
                            (sl / n as f64) as f32,
                            (sa / n as f64) as f32,
                            (sb / n as f64) as f32,
                        );
                        let is_white_hood = ma.hypot(mb) < 0.025 && ml > 0.72;
                        if !is_white_hood
                            && (ml - hl).abs() <= 0.24
                            && (ma - ha).hypot(mb - hb) <= 0.095
                        {
                            Some(mask_lm)
                        } else {
                            None
                        }
                    })
                } else if zzmi_shared_or_hash_hair || efmi_hash_uv_hair {
                    if efmi_hash_uv_hair {
                        skip_efmi_hash_eye_guard = true;
                    }
                    build_shared_uv_hair(&mut cached_uv_map)
                } else {
                    None
                }
            }
            RecolorTarget::Outfit => {
                // Always intersect optional cluster selection with the non-skin cloth mask so
                // selecting a skin cluster can never paint skin pixels as outfit.
                let mut base_cloth = resolve_recolor_mask(
                    game_type,
                    target_kind,
                    rel_lower,
                    lm_ref,
                    Some(diff_img),
                    skin_mask_lm,
                    RecolorTarget::Outfit,
                    resolved.custom_uv_seed.as_ref(),
                    profile.as_deref(),
                    zzmi_r_cutout,
                );
                // On GIMI `*Head*` sheets that pack a front-chest garment (`Kuki` bikini packed on
                // `ShinobuHead.ib` / `ShinobuHeadDiffuse.dds`), allow Outfit Recolor strictly on
                // pure `UV_REGION_TORSO` (zero `UV_REGION_HEAD_HAIR`) so hair stays 100% untouched.
                if base_cloth.is_none()
                    && matches!(game_type, GameType::Gimi | GameType::Himi)
                    && rel_lower.contains("head")
                    && !rel_lower.contains("face")
                {
                    if let (Some(root), Some(diff_rel)) = (mod_root, target_diffuse_rel) {
                        let map_opt = cached_uv_map.get_or_insert_with(|| {
                            uv_projection::project_uv_anatomy_map(
                                root,
                                diff_rel,
                                game_type,
                                profile.as_deref(),
                            )
                        });
                        if let Some(ref map) = *map_opt {
                            let torso_only_hits = map
                                .flags
                                .iter()
                                .filter(|&&f| {
                                    (f & uv_projection::UV_REGION_TORSO) != 0
                                        && (f & uv_projection::UV_REGION_HEAD_HAIR) == 0
                                })
                                .count();
                            if torso_only_hits >= 24 {
                                if let Some(torso_keep) = map.exclude_only_mask(
                                    uv_projection::UV_REGION_HEAD_HAIR,
                                    uv_projection::UV_REGION_TORSO,
                                    lw,
                                    lh,
                                ) {
                                    let cloth = build_inverted_cloth_mask(
                                        skin_mask_lm,
                                        (lw as usize) * (lh as usize),
                                        lm_ref,
                                        target_kind,
                                        zzmi_r_cutout,
                                    );
                                    base_cloth = Some(
                                        cloth
                                            .into_iter()
                                            .zip(torso_keep)
                                            .map(|(c, t)| ((c as u16 * t as u16) / 255) as u8)
                                            .collect(),
                                    );
                                }
                            }
                        }
                    }
                }
                base_cloth.map(|cloth| match cluster_override {
                    Some(cluster) if cluster.len() == cloth.len() => cloth
                        .iter()
                        .zip(cluster.iter())
                        .map(|(&c, &cl)| c.min(cl))
                        .collect(),
                    _ => cloth,
                })
            }
            RecolorTarget::CustomUv => resolve_recolor_mask(
                game_type,
                target_kind,
                rel_lower,
                lm_ref,
                Some(diff_img),
                skin_mask_lm,
                RecolorTarget::CustomUv,
                layer
                    .custom_uv_seed
                    .as_ref()
                    .or(resolved.custom_uv_seed.as_ref()),
                profile.as_deref(),
                zzmi_r_cutout,
            ),
        };
        let Some(raw_mask) = rc_opt else {
            continue;
        };
        let mut rc_mask = if layer.target == RecolorTarget::CustomUv {
            feather_mask_3x3(&raw_mask, dw as usize, dh as usize)
        } else {
            resize_mask_if_needed(&raw_mask, lw, lh, dw, dh)
        };
        if layer.preserve_metallic && layer.target != RecolorTarget::CustomUv {
            let is_hair_layer = layer.target == RecolorTarget::Hair;
            let is_shared_body_hair = is_hair_layer && rel_lower.contains("body");
            apply_metallic_protection(
                &mut rc_mask,
                lm_ref,
                target_kind,
                is_hair_layer,
                is_shared_body_hair,
                dw,
                dh,
            );
            if let Some(mm) = aux_metal {
                apply_metal_map_protection(&mut rc_mask, mm, is_hair_layer, dw, dh);
            }
            // On shared Natlan `*Body*` hair slices (`Jahoda`), exclude dark charcoal goggle frames
            // while metallic lenses/trim are guarded by `apply_metallic_protection(max_pct=88)`.
            if is_shared_body_hair && game_type == GameType::Gimi {
                let d_raw = diff_img.as_raw();
                for (idx, m) in rc_mask.iter_mut().enumerate() {
                    if *m == 0 {
                        continue;
                    }
                    let p = idx * 4;
                    let (r, g, b) = (d_raw[p], d_raw[p + 1], d_raw[p + 2]);
                    let chroma = r.max(g).max(b).saturating_sub(r.min(g).min(b));
                    let luma = (r as u16 * 30 + g as u16 * 59 + b as u16 * 11) / 100;
                    // Exclude pitch-black goggle rims (`luma <= 26, chroma <= 6`) while keeping
                    // dark ash-brown bob hair (`Jahoda` `[67, 61, 58]`) fully recolorable.
                    if chroma <= 6 && luma <= 26 {
                        *m = 0;
                    }
                }
            }
        }
        // Exclude weapon and head/hair UV regions from Outfit recolor on shared atlases.
        if layer.target == RecolorTarget::Outfit {
            if let (Some(root), Some(diff_rel)) = (mod_root, target_diffuse_rel) {
                let map_opt = cached_uv_map.get_or_insert_with(|| {
                    uv_projection::project_uv_anatomy_map(
                        root,
                        diff_rel,
                        game_type,
                        profile.as_deref(),
                    )
                });
                if let Some(ref map) = *map_opt {
                    let keep = uv_projection::UV_REGION_TORSO
                        | uv_projection::UV_REGION_LEGS
                        | uv_projection::UV_REGION_FEET_SHOES;
                    for excl in [
                        uv_projection::UV_REGION_WEAPON,
                        uv_projection::UV_REGION_HEAD_HAIR,
                    ] {
                        if let Some(keep_mask) = map.exclude_only_mask(excl, keep, dw, dh) {
                            if keep_mask.len() == rc_mask.len() {
                                for (m, &k) in rc_mask.iter_mut().zip(keep_mask.iter()) {
                                    *m = ((*m as u16 * k as u16) / 255) as u8;
                                }
                            }
                        }
                    }
                }
            }
        }
        if layer.target == RecolorTarget::Hair {
            if let (Some(root), Some(diff_rel)) = (mod_root, target_diffuse_rel) {
                let map_opt = cached_uv_map.get_or_insert_with(|| {
                    uv_projection::project_uv_anatomy_map(
                        root,
                        diff_rel,
                        game_type,
                        profile.as_deref(),
                    )
                });
                if let Some(ref map) = *map_opt {
                    let keep_hair = uv_projection::UV_REGION_HEAD_HAIR;
                    let map_has_body_or_legs = map
                        .flags
                        .iter()
                        .filter(|&&f| {
                            (f & (uv_projection::UV_REGION_LEGS | uv_projection::UV_REGION_TORSO))
                                != 0
                        })
                        .count()
                        >= 32;
                    let shared_zzmi_hair_body = game_type == GameType::Zzmi && map_has_body_or_legs;
                    // On ZZMI shared Hair+Body/Legs sheets (`Miyabi` `LegsA -> HairADiffuse`), also
                    // subtract `skin_mask_lm` directly so bare legs/arms/face never turn magenta!
                    if shared_zzmi_hair_body {
                        if let Some(sm) = skin_mask_lm {
                            let sm_resized = resize_mask_if_needed(sm, lw, lh, dw, dh);
                            for (m, &s) in rc_mask.iter_mut().zip(sm_resized.iter()) {
                                let keep = 255_u8.saturating_sub(s);
                                *m = ((*m as u16 * keep as u16) / 255) as u8;
                            }
                        }
                    }
                    // Exclude pure `UV_REGION_TORSO` (zero `UV_REGION_HEAD_HAIR`) on ALL hair sheets:
                    // `uv_projection` stamps rear braids/ponytails as `HEAD_HAIR` and ONLY front
                    // chest garments (`Kuki` bikini packed on `Head` IB) as pure `TORSO`.
                    let excl_bits: &[u8] = &[
                        uv_projection::UV_REGION_TORSO,
                        uv_projection::UV_REGION_LEGS,
                        uv_projection::UV_REGION_FEET_SHOES,
                        uv_projection::UV_REGION_WEAPON,
                    ];
                    for &excl in excl_bits {
                        if let Some(keep_mask) = map.exclude_only_mask(excl, keep_hair, dw, dh) {
                            if keep_mask.len() == rc_mask.len() {
                                for (m, &k) in rc_mask.iter_mut().zip(keep_mask.iter()) {
                                    *m = ((*m as u16 * k as u16) / 255) as u8;
                                }
                            }
                        }
                    }
                }
            }
            // On EFMI hash-named non-face mega-atlases (`Ardelia` `278e343e-1-DiffuseMap.dds`)
            // isolated strictly via 3D `head_hair_only_mask`, white feathery hair strands bordered
            // by dark ink otherwise trigger false sclera detection in the eye guards (no eyes live
            // on this sheet; `Chen Qianyu` uses dedicated `Components-1` and keeps full eye guard).
            if !skip_efmi_hash_eye_guard {
                apply_eye_material_guard(
                    &mut rc_mask,
                    diff_img,
                    lm_ref,
                    rel_lower,
                    game_type,
                    target_kind,
                    mod_root,
                    target_diffuse_rel,
                );
                // Run spatial UV-island eye guard on EFMI shared component sheets (fixes Chen Qianyu eye bleed).
                if game_type == GameType::Efmi {
                    super::eye_guard::exclude_face_eye_islands(&mut rc_mask, diff_img);
                }
            }
            if layer.exclude_hair_accessories {
                apply_hair_accessory_guard(&mut rc_mask, diff_img, lm_ref, target_kind, dw, dh);
            }
        }
        if has_exclude {
            for (m, &ex) in rc_mask.iter_mut().zip(exclude_shield.iter()) {
                let keep = 255_u8.saturating_sub(ex);
                *m = ((*m as u16 * keep as u16) / 255) as u8;
            }
        }
        if let Some(tm) = aux_trans {
            apply_transparency_protection(&mut rc_mask, tm, dw, dh);
        }
        let hair_proj_ref = if layer.target == RecolorTarget::Hair
            && (layer.gradient_mix > 0 || layer.tip_hex.is_some())
        {
            if let (Some(root), Some(diff_rel)) = (mod_root, target_diffuse_rel) {
                cached_hair_height
                    .get_or_insert_with(|| {
                        uv_projection::project_hair_root_to_tip_with_coverage(
                            root,
                            diff_rel,
                            game_type,
                            dw,
                            dh,
                            app_data_dir,
                        )
                    })
                    .as_ref()
            } else {
                None
            }
        } else {
            None
        };
        apply_oklch_recolor_with_projected_height(
            diff_img,
            &rc_mask,
            layer,
            hair_proj_ref.map(|p| p.heights.as_slice()),
            hair_proj_ref.map(|p| p.coverage.as_slice()),
        );
    }
}

/// Excludes minority non-hair accessories (cloth ribbons, hats, bows, headbands) on shared
/// `Head` / `Hair` sheets using LightMap Alpha Material-ID buckets (GIMI/SRMI/HIMI) or
/// smooth chromatic outlier suppression on diffuse-only/ZZMI hair sheets.
fn apply_hair_accessory_guard(
    mask: &mut [u8],
    diff_img: &RgbaImage,
    lm_ref: &RgbaImage,
    target_kind: GlossyTargetKind,
    dw: u32,
    dh: u32,
) {
    let w_usize = dw as usize;
    let h_usize = dh as usize;
    let total = w_usize * h_usize;
    if total == 0 || mask.len() != total {
        return;
    }
    let diff_raw = diff_img.as_raw();
    let is_hoyo_lm = matches!(
        target_kind,
        GlossyTargetKind::GimiLightMap
            | GlossyTargetKind::SrmiLightMap
            | GlossyTargetKind::HimiLightMap
    );

    if is_hoyo_lm {
        let (lw, lh) = lm_ref.dimensions();
        if lw == 0 || lh == 0 {
            return;
        }
        let lm_raw = lm_ref.as_raw();
        let mut counts = [0_usize; 8];
        let mut grad_sums = [0_u64; 8];
        let mut ok_a_sums = [0.0_f64; 8];
        let mut ok_b_sums = [0.0_f64; 8];
        let mut masked_total = 0_usize;
        let step_y = (h_usize / 128).max(1);
        let step_x = (w_usize / 128).max(1);
        for y in (0..h_usize).step_by(step_y) {
            let ly = (y * lh as usize) / h_usize;
            for x in (0..w_usize).step_by(step_x) {
                let idx = y * w_usize + x;
                if mask[idx] <= 128 {
                    continue;
                }
                let p = idx * 4;
                if diff_raw[p] <= 6 && diff_raw[p + 1] <= 6 && diff_raw[p + 2] <= 6 {
                    continue;
                }
                let grad = diffuse_gradient_at(diff_raw, w_usize, h_usize, x, y);
                // Ignore pure-white flat UV canvas gutters (e.g. mod author credit margins)
                // so they never outvote actual hair strands in Material-ID alpha bucket scoring.
                if diff_raw[p] >= 250
                    && diff_raw[p + 1] >= 250
                    && diff_raw[p + 2] >= 250
                    && grad <= 2
                {
                    continue;
                }
                let lx = (x * lw as usize) / w_usize;
                let a = lm_raw[(ly * lw as usize + lx) * 4 + 3];
                let bucket = (a / 32) as usize;
                let (_, ok_a, ok_b) = srgb_to_oklab(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2]);
                counts[bucket] += 1;
                grad_sums[bucket] += grad as u64;
                ok_a_sums[bucket] += ok_a as f64;
                ok_b_sums[bucket] += ok_b as f64;
                masked_total += 1;
            }
        }
        if masked_total < 32 {
            return;
        }
        let min_bucket = (masked_total / 50).max(4);
        let active_buckets: Vec<(usize, f32)> = (0..8)
            .filter_map(|b| {
                if counts[b] < min_bucket {
                    return None;
                }
                let avg_grad = grad_sums[b] as f32 / counts[b] as f32;
                let score = counts[b] as f32 * (1.0 + (avg_grad / 48.0).min(2.0));
                Some((b, score))
            })
            .collect();
        if active_buckets.len() < 2 {
            return;
        }
        let &(top_b, top_score) = active_buckets
            .iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        let top_cnt = counts[top_b].max(1) as f64;
        let top_oa = (ok_a_sums[top_b] / top_cnt) as f32;
        let top_ob = (ok_b_sums[top_b] / top_cnt) as f32;
        let top_c = top_oa.hypot(top_ob);
        let top_h = top_ob.atan2(top_oa);

        let mut suppress = [false; 8];
        let mut any_suppressed = false;
        let is_gimi_himi = matches!(
            target_kind,
            GlossyTargetKind::GimiLightMap | GlossyTargetKind::HimiLightMap
        );
        for &(b, score) in &active_buckets {
            if b == top_b {
                continue;
            }
            let b_cnt = counts[b].max(1) as f64;
            let b_oa = (ok_a_sums[b] / b_cnt) as f32;
            let b_ob = (ok_b_sums[b] / b_cnt) as f32;
            let b_c = b_oa.hypot(b_ob);
            let b_h = b_ob.atan2(b_oa);
            let mut dh = (b_h - top_h).abs().to_degrees();
            if dh > 180.0 {
                dh = 360.0 - dh;
            }
            // Vivid chromatic hat/beret separation (`GIMI Klee` red beret `H~25°, C~0.17` on a
            // separate cloth alpha bucket vs pale blonde hair `H~80°, C~0.03`): suppress minority
            // `< 48%` buckets with strong hue divergence (`>= 48°`) & chroma (`>= 0.08`) while
            // preserving same-hue hair highlight strands (`Jahoda` `b5`, `ΔH < 20°`).
            let vivid_hat_divergence = is_gimi_himi
                && counts[b] * 100 < masked_total * 48
                && b_c >= 0.08
                && (top_c >= 0.015 || b_c >= 0.12)
                && (dh >= 48.0 || (top_c < 0.035 && b_c >= 0.12));
            if vivid_hat_divergence {
                suppress[b] = true;
                any_suppressed = true;
                continue;
            }
            // Preserve textured Genshin anisotropic hair-specular buckets (`b >= 5`, `LM.A >= 160`,
            // strand gradient >= 5.0) so secondary highlight strands (`Jahoda` `BodyA` `b5`) are
            // not falsely stripped as flat cloth ribbons/accessories.
            let avg_grad = grad_sums[b] as f32 / counts[b].max(1) as f32;
            if is_gimi_himi && b >= 5 && avg_grad >= 5.0 {
                continue;
            }
            if b.abs_diff(top_b) >= 2 && score < top_score * 0.35 {
                suppress[b] = true;
                any_suppressed = true;
            }
        }
        // Per-pixel vivid chromatic hat/clothing guard on GIMI/HIMI `*Head*` sheets whose
        // primary hair is pale/blonde/silver/brown (`top_c <= 0.085`, e.g. `Klee` blonde hair
        // sharing an alpha bucket with her vivid crimson red beret `C >= 0.12`, `dist >= 0.11`).
        let run_vivid_hat_pixel_guard = is_gimi_himi && top_c <= 0.085;
        if !any_suppressed && !run_vivid_hat_pixel_guard {
            return;
        }
        for y in 0..h_usize {
            let ly = (y * lh as usize) / h_usize;
            let row_off = y * w_usize;
            for x in 0..w_usize {
                let idx = row_off + x;
                if mask[idx] == 0 {
                    continue;
                }
                if any_suppressed {
                    let lx = (x * lw as usize) / w_usize;
                    let bucket = (lm_raw[(ly * lw as usize + lx) * 4 + 3] / 32) as usize;
                    if suppress[bucket] {
                        mask[idx] = 0;
                        continue;
                    }
                }
                if run_vivid_hat_pixel_guard {
                    let p = idx * 4;
                    let (_, ok_a, ok_b) =
                        srgb_to_oklab(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2]);
                    let px_c = ok_a.hypot(ok_b);
                    if px_c >= 0.11 && (ok_a - top_oa).hypot(ok_b - top_ob) >= 0.11 {
                        let px_h = ok_b.atan2(ok_a);
                        let mut pdh = (px_h - top_h).abs().to_degrees();
                        if pdh > 180.0 {
                            pdh = 360.0 - pdh;
                        }
                        if top_c < 0.04 || pdh >= 45.0 {
                            mask[idx] = 0;
                        }
                    }
                }
            }
        }
        return;
    }

    // Diffuse-only / ZZMI hair sheets: guard minority smooth chromatic accessories (bows/pins)
    // without touching hair strands or ombre tips.
    if w_usize < 32 || h_usize < 32 {
        return;
    }
    let step = (total / 4096).max(1);
    let mut sum_a = 0.0_f64;
    let mut sum_b = 0.0_f64;
    let mut n = 0_usize;
    let mut i = 0_usize;
    while i < total {
        if mask[i] > 128 {
            let p = i * 4;
            if diff_raw[p] > 8 || diff_raw[p + 1] > 8 || diff_raw[p + 2] > 8 {
                let (_, ok_a, ok_b) = srgb_to_oklab(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2]);
                sum_a += ok_a as f64;
                sum_b += ok_b as f64;
                n += 1;
            }
        }
        i += step;
    }
    if n < 64 {
        return;
    }
    let dom_a = (sum_a / n as f64) as f32;
    let dom_b = (sum_b / n as f64) as f32;

    let mut outlier_hits = 0_usize;
    let mut sample_hits = 0_usize;
    let step_y = (h_usize / 96).max(1);
    let step_x = (w_usize / 96).max(1);
    for y in (0..h_usize).step_by(step_y) {
        for x in (0..w_usize).step_by(step_x) {
            let idx = y * w_usize + x;
            if mask[idx] <= 128 {
                continue;
            }
            sample_hits += 1;
            let p = idx * 4;
            let (_, ok_a, ok_b) = srgb_to_oklab(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2]);
            let cd = (ok_a - dom_a).hypot(ok_b - dom_b);
            if cd > 0.16 && diffuse_gradient_at(diff_raw, w_usize, h_usize, x, y) < 22 {
                outlier_hits += 1;
            }
        }
    }
    if sample_hits == 0 || outlier_hits == 0 || outlier_hits * 100 > sample_hits * 18 {
        return;
    }
    for y in 0..h_usize {
        let row_off = y * w_usize;
        for x in 0..w_usize {
            let idx = row_off + x;
            if mask[idx] == 0 {
                continue;
            }
            let p = idx * 4;
            let (_, ok_a, ok_b) = srgb_to_oklab(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2]);
            if (ok_a - dom_a).hypot(ok_b - dom_b) > 0.16
                && diffuse_gradient_at(diff_raw, w_usize, h_usize, x, y) < 22
            {
                mask[idx] = 0;
            }
        }
    }
}

/// Samples the dominant hair OKLab `(L, a, b)` from a GIMI mod's primary `*HeadDiffuse*`
/// texture so `gimi_body_with_3d_hair` (`Citlali` back hair packed on `*BodyDiffuse.dds`) only
/// admits body regions whose color matches the character's hair (rejecting hoods/dresses/veils).
fn sample_gimi_head_hair_oklab(
    mod_root: &Path,
    profile: &crate::modules::library::application::mod_profile::ModProfile,
) -> Option<(f32, f32, f32)> {
    let head_rel = profile.textures.iter().find_map(|t| {
        let l = t.rel_path.to_ascii_lowercase();
        let f = l.rsplit(['/', '\\']).next().unwrap_or(&l);
        (t.role.is_diffuse()
            && !f.contains("face")
            && !f.contains("body")
            && (f.contains("head") || f.contains("hair")))
        .then_some(t.rel_path.as_str())
    })?;
    let src = source_or_backup(&mod_root.join(head_rel));
    let img = decode_source_rgba(&src, Some(256)).ok()?;
    let raw = img.as_raw();
    let (w, h) = (img.width() as usize, img.height() as usize);
    // On 2:1 GIMI `*HeadDiffuse.dds` atlases (`KleeHeadDiffuse.dds`), hair occupies the left
    // half while hats/berets/accessories live on the right half — sample only the left half so
    // vivid red hats never skew the hair baseline OKLab.
    let sample_w = if w >= h * 2 { w / 2 } else { w };
    let total = sample_w * h;
    let step = (total / 4096).max(1);
    let (mut sl, mut sa, mut sb, mut n) = (0.0_f64, 0.0_f64, 0.0_f64, 0_usize);
    let mut i = 0_usize;
    while i < total {
        let x = i % sample_w;
        let y = i / sample_w;
        let p = (y * w + x) * 4;
        let (r, g, b) = (raw[p], raw[p + 1], raw[p + 2]);
        if (r > 10 || g > 10 || b > 10) && !(r >= 250 && g >= 250 && b >= 250) {
            let (ol, oa, ob) = srgb_to_oklab(r, g, b);
            sl += ol as f64;
            sa += oa as f64;
            sb += ob as f64;
            n += 1;
        }
        i += step;
    }
    (n >= 32).then_some((
        (sl / n as f64) as f32,
        (sa / n as f64) as f32,
        (sb / n as f64) as f32,
    ))
}

fn should_apply_wet_clothes_on_entry(
    rel_lower: &str,
    is_hair_entry: bool,
    has_skin_mask: bool,
) -> bool {
    if is_hair_entry {
        return false;
    }
    if has_skin_mask {
        return true;
    }
    rel_lower.contains("dress")
        || rel_lower.contains("cloth")
        || rel_lower.contains("outfit")
        || rel_lower.contains("skirt")
        || rel_lower.contains("jacket")
        || rel_lower.contains("coat")
}

fn params_for_entry(base: &ResolvedGlossyParams, rel_path: &str) -> ResolvedGlossyParams {
    if !base.subtle_face_gloss {
        return base.clone();
    }
    let lower = rel_path.to_ascii_lowercase();
    if lower.contains("face") || lower.contains("head") {
        let mut p = base.clone();
        // Soften gloss on face/head lightmaps (~65%) so cheeks/forehead match glossy shoulders subtly.
        p.red_intensity = (base.red_intensity as f32 * 0.65).round() as u8;
        p.blue_sharpness = (base.blue_sharpness as f32 * 0.65).round() as u8;
        p.grain_spread = (base.grain_spread as f32 * 0.5).round() as u8;
        p
    } else {
        base.clone()
    }
}

fn is_hair_recolor_only_mode(resolved: &ResolvedGlossyParams, has_hair_recolor_fx: bool) -> bool {
    has_hair_recolor_fx
        && !resolved.has_lightmap_fx()
        && !resolved.has_skin_tone_fx()
        && resolved.outfit_finish == OutfitFinishPreset::Off
        && resolved.stocking_sheer == 0
        && resolved.wet_fx.preset == WetPreset::Off
        && resolved
            .effective_recolor_layers()
            .iter()
            .all(|l| l.target == RecolorTarget::Hair || l.target == RecolorTarget::Off)
}

fn find_body_skin_reference_l(
    mod_root: &Path,
    game_type: GameType,
    entries: &[LightTargetEntry],
    selected: &BTreeSet<&str>,
    scope: GlossyScope,
    bounded_dim: Option<u32>,
) -> Option<f32> {
    for entry in entries {
        if !selected.contains(entry.rel_path.as_str()) || entry.target_kind.is_diffuse_only() {
            continue;
        }
        let lower = entry.rel_path.to_ascii_lowercase();
        if lower.contains("face")
            || lower.contains("head")
            || lower.contains("hair")
            || lower.contains("sheath")
            || lower.contains("weapon")
            || lower.contains("sword")
            || lower.contains("prop")
            || lower.contains("bag")
            || lower.contains("ring")
        {
            continue;
        }
        let Some(diff_rel) = entry.paired_diffuse_rel_path.as_ref() else {
            continue;
        };
        let lm_src = source_or_backup(&mod_root.join(&entry.rel_path));
        let diff_src = source_or_backup(&mod_root.join(diff_rel));
        let ref_key: BodyRefLCacheKey = (
            super::game_type_cache_key(game_type),
            entry.target_kind,
            scope,
            file_stamp_key(&lm_src),
            file_stamp_key(&diff_src),
            bounded_dim,
        );
        if let Ok(mut guard) = body_ref_l_cache().lock() {
            if let Some(&hit) = guard.get(&ref_key) {
                if hit.is_some() {
                    return hit;
                }
                continue;
            }
        }
        let (Ok(lm_rgba), Ok(diff_rgba)) = (
            decode_source_rgba(&lm_src, bounded_dim),
            decode_source_rgba(&diff_src, bounded_dim),
        ) else {
            continue;
        };
        let mask = match scope {
            GlossyScope::AutoSkin => Some(compute_skin_mask_cached(
                game_type,
                entry.target_kind,
                &lm_src,
                &lm_rgba,
                Some(&diff_src),
                Some(&diff_rgba),
            )),
            GlossyScope::WholeTexture => None,
        };
        let computed =
            compute_skin_mean_oklch_l(&diff_rgba, mask.as_deref()).filter(|&l| l >= 0.56);
        if let Ok(mut guard) = body_ref_l_cache().lock() {
            guard.put(ref_key, computed);
        }
        if computed.is_some() {
            return computed;
        }
    }
    None
}

/// Unified Diffuse-only (FaceDiffuse / BodyDiffuse) FX pipeline shared by Preview and Apply
/// so both paths guarantee identical stage ordering and hair/cloth guards:
/// Skin FX -> Recolor Layers -> Outfit Finish / Stocking -> Wet Clothes -> Wet Skin Glints.
#[allow(clippy::too_many_arguments)]
fn apply_diffuse_only_fx(
    mod_root: &Path,
    rel_path: &str,
    src_path: &Path,
    game_type: GameType,
    target_kind: GlossyTargetKind,
    img: &mut RgbaImage,
    resolved: &ResolvedGlossyParams,
    body_ref_l: Option<f32>,
    app_data_dir: Option<&Path>,
) {
    let rel_lower_owned = rel_path.to_ascii_lowercase();
    let rel_lower = rel_lower_owned.as_str();
    let (w, h) = img.dimensions();
    let prof = profile_mod(mod_root, game_type).ok();
    let skin_baseline = prof.as_ref().and_then(|p| p.skin_baseline);
    let prof_tex = prof.as_ref().and_then(|p| p.find_texture(rel_path));
    // Hash-named EFMI hair+upper-body mega-atlases (`Ardelia` `278e343e-1-DiffuseMap.dds`)
    // are NOT standalone faces — treat as `BodyDiffuse` when Ambiguous OR carrying 3D hair UV
    // geometry so pale hair isn't swallowed by permissive `FaceDiffuse` skin heuristics and 3D
    // UV Hair Ombre applies cleanly (pure hash-named faces with zero 3D hair stay `FaceDiffuse`).
    let target_kind = if game_type == GameType::Efmi
        && target_kind == GlossyTargetKind::FaceDiffuse
        && !rel_lower.contains("face")
        && (prof_tex.is_some_and(|t| t.confidence == RoleConfidence::Ambiguous)
            || uv_projection::project_uv_anatomy_map(
                mod_root,
                rel_path,
                game_type,
                prof.as_deref(),
            )
            .and_then(|m| m.head_hair_only_mask(64, 64))
            .is_some())
    {
        GlossyTargetKind::BodyDiffuse
    } else {
        target_kind
    };
    let load_aux = |rel_opt: Option<String>| -> Option<RgbaImage> {
        let rel = rel_opt?;
        let src = source_or_backup(&mod_root.join(rel));
        decode_source_rgba(&src, Some(256)).ok()
    };
    let has_recolor = !resolved.effective_recolor_layers().is_empty();
    let aux_metal = has_recolor
        .then(|| {
            load_aux(
                prof_tex
                    .and_then(|t| t.paired_metal_rel.clone())
                    .or_else(|| resolve_paired_metal_map(mod_root, rel_path)),
            )
        })
        .flatten();
    let aux_trans = load_aux(
        prof_tex
            .and_then(|t| t.paired_transparency_rel.clone())
            .or_else(|| resolve_paired_transparency_mask(mod_root, rel_path)),
    );

    let mut mask = match resolved.scope {
        GlossyScope::AutoSkin => Some(compute_skin_mask_cached(
            game_type,
            target_kind,
            src_path,
            img,
            None,
            None,
        )),
        GlossyScope::WholeTexture => None,
    };
    if let Some(ref mut m) = mask {
        apply_weapon_uv_exclusion(mod_root, rel_path, game_type, m, Some(img), w, h);
        // Protect baked eye islands on shared EFMI/Head body atlases (e.g. `Kirara Phantom`, EFMI)
        // in addition to standalone `FaceDiffuse`.
        if target_kind == GlossyTargetKind::BodyDiffuse
            && (game_type == GameType::Efmi || rel_lower.contains("head"))
        {
            super::eye_guard::exclude_face_eye_islands(m, img);
        }
    }
    let total = (w as usize) * (h as usize);
    let mut cloth_mask = build_inverted_cloth_mask(mask.as_deref(), total, img, target_kind, true);
    if let Some(ref tm) = aux_trans {
        apply_transparency_protection(&mut cloth_mask, tm, w, h);
    }
    let is_face = target_kind == GlossyTargetKind::FaceDiffuse;
    let is_pure_hair = target_kind == GlossyTargetKind::BodyDiffuse
        && is_hair_entry_with_profile(mod_root, rel_path, rel_lower, game_type);
    if !is_pure_hair {
        apply_diffuse_skin_fx_with_profile(
            img,
            mask.as_deref(),
            resolved,
            body_ref_l,
            skin_baseline,
            is_face,
            true,
        );
    }
    let ref_img = img.clone();
    apply_recolor_layers_to_diffuse(
        Some(mod_root),
        Some(rel_path),
        game_type,
        target_kind,
        rel_lower,
        img,
        &ref_img,
        mask.as_deref(),
        None,
        aux_trans.as_ref(),
        aux_metal.as_ref(),
        resolved,
        app_data_dir,
    );
    if target_kind == GlossyTargetKind::BodyDiffuse {
        let is_hair_entry = is_hair_entry_with_profile(mod_root, rel_path, rel_lower, game_type);
        let efmi_head_sheet = game_type == GameType::Efmi
            && prof.as_ref().is_some_and(|p| {
                let anat = p.texture_anatomy(rel_path);
                matches!(
                    anat,
                    crate::modules::library::application::mod_profile::DrawAnatomyKind::HeadHair
                        | crate::modules::library::application::mod_profile::DrawAnatomyKind::Face
                ) || (anat
                    == crate::modules::library::application::mod_profile::DrawAnatomyKind::Accessory
                    && w <= 512 && h <= 512)
            });
        if !is_hair_entry && !efmi_head_sheet {
            apply_outfit_and_stocking_diffuse(
                mod_root,
                rel_path,
                game_type,
                img,
                mask.as_deref(),
                &cloth_mask,
                resolved,
            );
        }
        if !efmi_head_sheet
            && should_apply_wet_clothes_on_entry(rel_lower, is_hair_entry, mask.is_some())
        {
            apply_wet_clothes_diffuse(img, &cloth_mask, &resolved.wet_fx);
        }
        if resolved.wet_fx.preset != WetPreset::Off && !is_hair_entry && !efmi_head_sheet {
            let owned_full;
            let skin_ref = match mask.as_deref() {
                Some(m) => m,
                None => {
                    owned_full = vec![255_u8; total];
                    owned_full.as_slice()
                }
            };
            apply_wet_skin_diffuse_glints(img, skin_ref, &resolved.wet_fx);
        }
    }
}

/// Unified LightMap FX pipeline shared by Preview and Apply (Glossy + Cloth Finish + Wet).
#[allow(clippy::too_many_arguments)]
fn apply_lightmap_fx_stage(
    mod_root: &Path,
    game_type: GameType,
    rgba: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    rel_path: &str,
    is_hair_entry: bool,
    mask: Option<&[u8]>,
    cloth_mask: &[u8],
    resolved: &ResolvedGlossyParams,
    zzmi_mat_r_is_cutout: bool,
) {
    let entry_params = params_for_entry(resolved, rel_path);
    transform_pixels_with_mask(rgba, target_kind, mask, &entry_params, zzmi_mat_r_is_cutout);
    if is_hair_entry {
        let active_hair_sheen = resolved
            .effective_recolor_layers()
            .into_iter()
            .find(|l| l.target == RecolorTarget::Hair && l.hair_sheen != HairSheenPreset::Off)
            .map(|l| l.hair_sheen)
            .unwrap_or(HairSheenPreset::Off);
        if active_hair_sheen != HairSheenPreset::Off {
            apply_hair_sheen_lightmap_with_cutout(
                rgba,
                target_kind,
                cloth_mask,
                active_hair_sheen,
                zzmi_mat_r_is_cutout,
            );
        }
    } else {
        apply_outfit_and_stocking_lightmap(
            mod_root,
            rel_path,
            game_type,
            rgba,
            target_kind,
            mask,
            cloth_mask,
            resolved,
            zzmi_mat_r_is_cutout,
        );
    }
    if resolved.wet_fx.preset != WetPreset::Off && !is_hair_entry {
        let (tw, th) = rgba.dimensions();
        let owned_full;
        let s_mask_ref = match mask {
            Some(m) => m,
            None => {
                owned_full = vec![255_u8; (tw as usize) * (th as usize)];
                owned_full.as_slice()
            }
        };
        let rel_lower = rel_path.to_ascii_lowercase();
        let wet_cloth_mask =
            if should_apply_wet_clothes_on_entry(&rel_lower, is_hair_entry, mask.is_some()) {
                Some(cloth_mask)
            } else {
                None
            };
        apply_wet_lightmap_with_cutout(
            rgba,
            target_kind,
            s_mask_ref,
            wet_cloth_mask,
            &resolved.wet_fx,
            zzmi_mat_r_is_cutout,
        );
    }
}

/// Generates fast in-memory PNG data URLs of masked glossy LightMap and/or OKLCH-tanned Diffuse
/// textures (bounded to 512px) for live 3D preview without writing any DDS file.
fn source_or_backup(path: &Path) -> PathBuf {
    let bak = backup_path_for(path);
    if bak.is_file() {
        bak
    } else {
        path.to_path_buf()
    }
}

pub(super) fn encode_png_data_url(img: &RgbaImage) -> Option<String> {
    use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
    use image::ImageEncoder;

    let mut png_bytes =
        Vec::with_capacity((img.width() as usize * img.height() as usize).max(1024));
    let encoder = PngEncoder::new_with_quality(
        &mut png_bytes,
        CompressionType::Fast,
        PngFilterType::NoFilter,
    );
    encoder
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{encoded}"))
}

/// Encodes a Diffuse preview PNG for Three.js / WebView2, flattening `alpha = 255` whenever
/// the diffuse stores glow/emissive in alpha (`>= 50%` pixels with `alpha < 16`, standard on
/// GIMI `*HeadDiffuse.dds` / `*BodyDiffuse.dds` like `Layla`, `Klee`, `Charlotte`, `Ganyu`)
/// so browser PNG premultiplication never wipes RGB to blank transparent!
fn encode_diffuse_preview_png_data_url(img: &RgbaImage) -> Option<String> {
    let raw = img.as_raw();
    let total = raw.len() / 4;
    if total == 0 {
        return encode_png_data_url(img);
    }
    let step = (total / 1024).max(1);
    let mut sampled = 0_usize;
    let mut zero_alpha = 0_usize;
    for i in (0..total).step_by(step) {
        sampled += 1;
        if raw[i * 4 + 3] < 16 {
            zero_alpha += 1;
        }
    }
    if sampled > 0 && zero_alpha * 2 >= sampled {
        let mut opaque = img.clone();
        for a in opaque.as_mut().iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
        return encode_png_data_url(&opaque);
    }
    encode_png_data_url(img)
}

type FileStampKey = (PathBuf, u64, u128);
type DecodedPreviewKey = (PathBuf, u64, u128, u32, bool);
type SkinMaskCacheKey = (
    u8,
    GlossyTargetKind,
    FileStampKey,
    Option<FileStampKey>,
    u32,
    u32,
);
type ClusterCacheKey = (
    u8,
    GlossyTargetKind,
    String,
    FileStampKey,
    Option<FileStampKey>,
    Option<FileStampKey>,
    Option<FileStampKey>,
    Option<FileStampKey>,
    u8,
    u32,
    u32,
);
type BodyRefLCacheKey = (
    u8,
    GlossyTargetKind,
    GlossyScope,
    FileStampKey,
    FileStampKey,
    Option<u32>,
);

const DECODED_PREVIEW_CACHE_CAP: usize = 32;
const SKIN_MASK_CACHE_CAP: usize = 32;
const CLUSTER_CACHE_CAP: usize = 24;
const BODY_REF_L_CACHE_CAP: usize = 24;

fn file_stamp_key(src: &Path) -> FileStampKey {
    let (len, mtime_ns) = fs::metadata(src)
        .map(|m| {
            let ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            (m.len(), ns)
        })
        .unwrap_or((0, 0));
    (src.to_path_buf(), len, mtime_ns)
}

fn opt_file_stamp_key(src: Option<&Path>) -> Option<FileStampKey> {
    src.map(file_stamp_key)
}

fn decoded_preview_cache() -> &'static Mutex<LruCache<DecodedPreviewKey, RgbaImage>> {
    static CACHE: OnceLock<Mutex<LruCache<DecodedPreviewKey, RgbaImage>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(DECODED_PREVIEW_CACHE_CAP).expect("nonzero decoded cache cap"),
        ))
    })
}

fn skin_mask_cache() -> &'static Mutex<LruCache<SkinMaskCacheKey, Arc<Vec<u8>>>> {
    static CACHE: OnceLock<Mutex<LruCache<SkinMaskCacheKey, Arc<Vec<u8>>>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(SKIN_MASK_CACHE_CAP).expect("nonzero skin mask cache cap"),
        ))
    })
}

fn cluster_cache() -> &'static Mutex<LruCache<ClusterCacheKey, Arc<ClusterOverrideData>>> {
    static CACHE: OnceLock<Mutex<LruCache<ClusterCacheKey, Arc<ClusterOverrideData>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(CLUSTER_CACHE_CAP).expect("nonzero cluster cache cap"),
        ))
    })
}

fn body_ref_l_cache() -> &'static Mutex<LruCache<BodyRefLCacheKey, Option<f32>>> {
    static CACHE: OnceLock<Mutex<LruCache<BodyRefLCacheKey, Option<f32>>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(BODY_REF_L_CACHE_CAP).expect("nonzero body_ref_l cache cap"),
        ))
    })
}

pub(crate) fn invalidate_glossy_preview_caches(mod_root: Option<&Path>) {
    invalidate_scan_targets_light_cache(mod_root);
    if let Ok(mut g) = decoded_preview_cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = skin_mask_cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = cluster_cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = body_ref_l_cache().lock() {
        g.clear();
    }
}

pub(super) fn compute_skin_mask_cached(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    primary_src: &Path,
    primary_rgba: &RgbaImage,
    diff_src: Option<&Path>,
    diff_rgba: Option<&RgbaImage>,
) -> Vec<u8> {
    let key: SkinMaskCacheKey = (
        super::game_type_cache_key(game_type),
        target_kind,
        file_stamp_key(primary_src),
        opt_file_stamp_key(diff_src),
        primary_rgba.width(),
        primary_rgba.height(),
    );
    if let Ok(mut guard) = skin_mask_cache().lock() {
        if let Some(hit) = guard.get(&key) {
            return (**hit).clone();
        }
    }
    let computed = compute_skin_mask(game_type, target_kind, primary_rgba, diff_rgba).0;
    if let Ok(mut guard) = skin_mask_cache().lock() {
        guard.put(key, Arc::new(computed.clone()));
    }
    computed
}

pub(crate) fn decode_source_rgba(
    src: &Path,
    preview_max_dim: Option<u32>,
) -> Result<RgbaImage, AppError> {
    if let Some(max_dim) = preview_max_dim {
        let (path_buf, len, mtime_ns) = file_stamp_key(src);
        let key = (path_buf, len, mtime_ns, max_dim, false);
        if let Ok(mut guard) = decoded_preview_cache().lock() {
            if let Some(hit) = guard.get(&key) {
                return Ok(hit.clone());
            }
        }
        let (_, decoded) = decode_dds_to_image_bounded(src, max_dim)?;
        let rgba = decoded.to_rgba8();
        if let Ok(mut guard) = decoded_preview_cache().lock() {
            guard.put(key, rgba.clone());
        }
        return Ok(rgba);
    }
    let (_, decoded) = decode_dds_to_image(src)?;
    Ok(decoded.to_rgba8())
}

/// Cached face preview decoder supporting both `.dds` and `.png`/`.jpg` base assets.
/// Flattens alpha to 255 BEFORE resizing so premultiplied-alpha resampling never zeroes
/// out `A=0` eyebrows/lashes/mouth or creates halos around cheek blush ovals.
pub(super) fn decode_face_preview_rgba(src: &Path, max_dim: u32) -> Result<RgbaImage, AppError> {
    let (path_buf, len, mtime_ns) = file_stamp_key(src);
    let key = (path_buf, len, mtime_ns, max_dim, true);
    if let Ok(mut guard) = decoded_preview_cache().lock() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit.clone());
        }
    }
    let mut face_img = super::face_sync::decode_any_face_image(src)?;
    for alpha in face_img.as_mut().iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    let (w, h) = face_img.dimensions();
    if w > max_dim || h > max_dim {
        face_img = DynamicImage::ImageRgba8(face_img)
            .resize(max_dim, max_dim, FilterType::CatmullRom)
            .to_rgba8();
    }
    if let Ok(mut guard) = decoded_preview_cache().lock() {
        guard.put(key, face_img.clone());
    }
    Ok(face_img)
}

#[allow(clippy::too_many_arguments)]
fn build_cloth_mask_for_dims(
    mask: Option<&[u8]>,
    cluster_raw: Option<&(Vec<u8>, u32, u32)>,
    aux_trans: Option<&RgbaImage>,
    w: u32,
    h: u32,
    ref_img: &RgbaImage,
    target_kind: GlossyTargetKind,
    selected_cluster_ids: &[u8],
    zzmi_mat_r_is_cutout: bool,
) -> Vec<u8> {
    let mut cloth_mask = match cluster_raw {
        Some((labels, cw, ch)) => {
            build_multi_cluster_mask(labels, *cw, *ch, w, h, selected_cluster_ids)
        }
        None => build_inverted_cloth_mask(
            mask,
            (w as usize) * (h as usize),
            ref_img,
            target_kind,
            zzmi_mat_r_is_cutout,
        ),
    };
    if let Some(tm) = aux_trans {
        apply_transparency_protection(&mut cloth_mask, tm, w, h);
    }
    cloth_mask
}

#[allow(clippy::too_many_arguments)]
fn apply_paired_diffuse_stage(
    mod_root: &Path,
    diff_rel: &str,
    game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_lower: &str,
    is_hair_entry: bool,
    diff_img: &mut RgbaImage,
    orig_lm: &RgbaImage,
    lm_mask: Option<&[u8]>,
    diff_mask: Option<&[u8]>,
    diff_cloth_mask: &[u8],
    lm_cluster_mask: Option<&[u8]>,
    aux_trans: Option<&RgbaImage>,
    aux_metal: Option<&RgbaImage>,
    skin_baseline: Option<SkinBaselineProfile>,
    body_ref_l: Option<f32>,
    resolved: &ResolvedGlossyParams,
    app_data_dir: Option<&Path>,
) {
    // Pure ZZMI & SRMI hair sheets (`Nicole`, `Anby`, `Ellen`, `Yanagi`, `SRMI Bronya` silver
    // bangs) carry NO body skin — skip Skin Tan unless 3D UV projection proves legs share this
    // sheet (`ZZMI Miyabi`).
    let zzmi_hair_has_legs = if game_type == GameType::Zzmi && is_hair_entry {
        let prof = profile_mod(mod_root, game_type).ok();
        uv_projection::project_uv_anatomy_map(mod_root, diff_rel, game_type, prof.as_deref())
            .and_then(|m| m.legs_above_shoes_mask(64, 64))
            .is_some()
    } else {
        false
    };
    let skip_pure_hair_skin = (game_type == GameType::Zzmi && is_hair_entry && !zzmi_hair_has_legs)
        || (game_type == GameType::Srmi && is_hair_entry);
    if !skip_pure_hair_skin {
        let ref_l_for_entry = if is_hair_entry { body_ref_l } else { None };
        apply_diffuse_skin_fx_with_profile(
            diff_img,
            diff_mask,
            resolved,
            ref_l_for_entry,
            skin_baseline,
            false,
            false,
        );
    }
    apply_recolor_layers_to_diffuse(
        Some(mod_root),
        Some(diff_rel),
        game_type,
        target_kind,
        rel_lower,
        diff_img,
        orig_lm,
        lm_mask,
        lm_cluster_mask,
        aux_trans,
        aux_metal,
        resolved,
        app_data_dir,
    );
    if !is_hair_entry {
        apply_outfit_and_stocking_diffuse(
            mod_root,
            diff_rel,
            game_type,
            diff_img,
            diff_mask,
            diff_cloth_mask,
            resolved,
        );
    } else if zzmi_hair_has_legs
        && (resolved.stocking_sheer > 0
            || resolved.outfit_finish == OutfitFinishPreset::StockingSheen)
    {
        // ZZMI shared `LegsA -> HairADiffuse` (`Miyabi`): apply stocking strictly on bare leg skin
        // (`LegSkin`) when 3D UV projection proves legs live on this hair sheet (never touches hair).
        let mut leg_skin_params = resolved.clone();
        leg_skin_params.stocking_target = StockingTargetMode::LegSkin;
        apply_outfit_and_stocking_diffuse(
            mod_root,
            diff_rel,
            game_type,
            diff_img,
            diff_mask,
            diff_cloth_mask,
            &leg_skin_params,
        );
    }
    if should_apply_wet_clothes_on_entry(rel_lower, is_hair_entry, diff_mask.is_some()) {
        apply_wet_clothes_diffuse(diff_img, diff_cloth_mask, &resolved.wet_fx);
    }
}

struct StagedDdsWrite {
    rel_path: String,
    target_path: PathBuf,
    bak_path: PathBuf,
    out_path: PathBuf,
    bytes: Vec<u8>,
}

enum StagedTargetOp {
    Write(StagedDdsWrite),
    Restore {
        rel_path: String,
        target_path: PathBuf,
        bak_path: PathBuf,
    },
}

enum CommittedTargetOp {
    Write {
        target_path: PathBuf,
        bak_path: PathBuf,
        out_path: PathBuf,
        created_bak: bool,
        prev_out_bytes: Option<Vec<u8>>,
    },
    Restore {
        target_path: PathBuf,
        bak_path: PathBuf,
        prev_live_bytes: Option<Vec<u8>>,
        prev_bak_bytes: Option<Vec<u8>>,
    },
}

#[allow(clippy::too_many_arguments)]
fn stage_encode_dds(
    mod_root: &Path,
    rel_path: &str,
    target_path: &Path,
    bak_path: &Path,
    src_path: &Path,
    img: &RgbaImage,
    srgb: bool,
    is_variant_mode: bool,
    generate_mipmaps: bool,
    warnings: &mut Vec<String>,
    label: &str,
) -> Result<StagedDdsWrite, String> {
    let gen_mips = should_generate_mipmaps(generate_mipmaps, src_path);
    let (enc, warn) = if srgb {
        encode_dds_srgb(img, gen_mips)
    } else {
        encode_dds_linear(img, gen_mips)
    };
    if let Some(w) = warn {
        warnings.push(format!("{rel_path}: {w}"));
    }
    let bytes = enc.map_err(|e| format!("{label}encode failed for {rel_path}: {e}"))?;
    let out_path = resolve_output_path(mod_root, rel_path, target_path, is_variant_mode)
        .map_err(|e| format!("{label}variant path failed for {rel_path}: {e}"))?;
    Ok(StagedDdsWrite {
        rel_path: rel_path.to_string(),
        target_path: target_path.to_path_buf(),
        bak_path: bak_path.to_path_buf(),
        out_path,
        bytes,
    })
}

fn rollback_committed_target_ops(committed: Vec<CommittedTargetOp>) {
    for op in committed.into_iter().rev() {
        match op {
            CommittedTargetOp::Write {
                target_path,
                bak_path,
                out_path,
                created_bak,
                prev_out_bytes,
            } => {
                if created_bak {
                    if fs::rename(&bak_path, &target_path).is_err() {
                        if let Ok(bytes) = fs::read(&bak_path) {
                            let _ = write_atomic(&target_path, &bytes);
                        }
                        let _ = fs::remove_file(&bak_path);
                    }
                } else if let Some(prev) = prev_out_bytes {
                    let _ = write_atomic(&out_path, &prev);
                } else {
                    let _ = fs::remove_file(&out_path);
                }
            }
            CommittedTargetOp::Restore {
                target_path,
                bak_path,
                prev_live_bytes,
                prev_bak_bytes,
            } => {
                if let Some(bak) = prev_bak_bytes {
                    let _ = write_atomic(&bak_path, &bak);
                }
                if let Some(live) = prev_live_bytes {
                    let _ = write_atomic(&target_path, &live);
                }
            }
        }
    }
}

fn commit_target_ops(
    ops: Vec<StagedTargetOp>,
    is_variant_mode: bool,
    variant_styled_map: &mut std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let mut committed: Vec<CommittedTargetOp> = Vec::with_capacity(ops.len());
    let mut staged_variant_rels: Vec<String> = Vec::new();
    for op in ops {
        match op {
            StagedTargetOp::Write(w) => {
                let mut created_bak = false;
                let prev_out_bytes = if !is_variant_mode {
                    if !w.bak_path.is_file() {
                        if let Err(e) = fs::copy(&w.target_path, &w.bak_path) {
                            rollback_committed_target_ops(committed);
                            return Err(format!("Backup failed for {}: {e}", w.rel_path));
                        }
                        created_bak = true;
                        None
                    } else {
                        fs::read(&w.out_path).ok()
                    }
                } else {
                    fs::read(&w.out_path).ok()
                };
                if let Err(e) = write_atomic(&w.out_path, &w.bytes) {
                    if created_bak {
                        let _ = fs::remove_file(&w.bak_path);
                    }
                    rollback_committed_target_ops(committed);
                    return Err(format!("Write failed for {}: {e}", w.rel_path));
                }
                if is_variant_mode {
                    staged_variant_rels.push(w.rel_path);
                }
                committed.push(CommittedTargetOp::Write {
                    target_path: w.target_path,
                    bak_path: w.bak_path,
                    out_path: w.out_path,
                    created_bak,
                    prev_out_bytes,
                });
            }
            StagedTargetOp::Restore {
                rel_path,
                target_path,
                bak_path,
            } => {
                let prev_live_bytes = fs::read(&target_path).ok();
                let prev_bak_bytes = fs::read(&bak_path).ok();
                if let Err(e) = fs::rename(&bak_path, &target_path) {
                    rollback_committed_target_ops(committed);
                    return Err(format!("Restore failed for {rel_path}: {e}"));
                }
                committed.push(CommittedTargetOp::Restore {
                    target_path,
                    bak_path,
                    prev_live_bytes,
                    prev_bak_bytes,
                });
            }
        }
    }
    for rel in staged_variant_rels {
        variant_styled_map.insert(rel.clone(), variant_dds_filename(&rel));
    }
    Ok(())
}

fn is_supported_studio_game(game_type: GameType) -> bool {
    matches!(
        game_type,
        GameType::Gimi | GameType::Srmi | GameType::Zzmi | GameType::Himi | GameType::Efmi
    )
}

fn resolve_body_ref_l(
    mod_root: &Path,
    game_type: GameType,
    entries: &[LightTargetEntry],
    selected: &BTreeSet<&str>,
    resolved: &ResolvedGlossyParams,
) -> Option<f32> {
    resolved
        .has_diffuse_fx()
        .then(|| {
            find_body_skin_reference_l(
                mod_root,
                game_type,
                entries,
                selected,
                resolved.scope,
                Some(256),
            )
        })
        .flatten()
}

fn compute_nm_mask(mask: Option<&[u8]>, tw: u32, th: u32, nw: u32, nh: u32) -> Vec<u8> {
    match mask {
        Some(m) => resize_mask_if_needed(m, tw, th, nw, nh),
        None => vec![255_u8; (nw as usize) * (nh as usize)],
    }
}

pub fn preview_transformed_lightmaps(
    mod_root: &Path,
    game_type: GameType,
    target_rel_paths: &[String],
    params: &GlossySkinParams,
    face_ctx: &FaceSyncContext,
) -> Result<HashMap<String, String>, AppError> {
    if !is_supported_studio_game(game_type) {
        return Ok(HashMap::new());
    }

    let plan = scan_targets_light(mod_root, game_type);
    let mod_prof = profile_mod(mod_root, game_type).ok();
    // Entity-kind guard: skip skin-tan transforms on non-humanoid weapons, props, and 3D partners.
    let entity_allows_skin_tan = mod_prof
        .as_ref()
        .map(|p| p.entity_kind.allows_skin_tan())
        .unwrap_or(true);
    let zzmi_mat_r_is_cutout = mod_prof
        .as_ref()
        .map(|p| p.channel_map.zzmi_mat_r_is_cutout)
        .unwrap_or(true);
    let skin_baseline = mod_prof.as_ref().and_then(|p| p.skin_baseline);
    let is_naturally_dark_skin = skin_baseline.is_some_and(|s| s.is_naturally_dark_skin);
    let mut selected: BTreeSet<String> = target_rel_paths.iter().cloned().collect();
    let mut resolved = params.resolved(game_type);
    if !entity_allows_skin_tan {
        resolved.skin_tan_amount = 0;
        resolved.skin_brighten_amount = 0;
        resolved.skin_contour_amount = 0;
        resolved.auto_sync_face = false;
    }
    // Always include primary own `FaceDiffuse` (including SRMI `*HeadADiffuse*`) when Auto Sync Face
    // + skin tone FX are active so mega-pack target capping never drops face sync silently!
    if resolved.auto_sync_face && resolved.has_skin_tone_fx() {
        if let Some(primary_face) = plan
            .entries
            .iter()
            .filter(|e| e.target_kind == GlossyTargetKind::FaceDiffuse)
            .min_by_key(|e| super::expression_face_penalty(&e.rel_path.to_ascii_lowercase()))
        {
            selected.insert(primary_face.rel_path.clone());
        }
    }
    // Always include Hair entries (`HairDiffuse` / `*Head*LightMap` / `*Hair*LightMap`) when Hair
    // Recolor is active, even when callers pass only skin-recommended body targets!
    let has_hair_recolor_fx = resolved
        .effective_recolor_layers()
        .iter()
        .any(|l| l.target == RecolorTarget::Hair && l.strength > 0);
    let hair_recolor_only_mode = is_hair_recolor_only_mode(&resolved, has_hair_recolor_fx);
    if has_hair_recolor_fx {
        let mut added_dedicated_hair = false;
        for entry in &plan.entries {
            let rl = entry.rel_path.to_ascii_lowercase();
            let is_zzmi_head = game_type == GameType::Zzmi
                && (rl.starts_with("head/")
                    || rl.contains("/head/")
                    || rl.starts_with("hair/")
                    || rl.contains("/hair/"))
                && !rl.contains("face")
                && !rl.contains("body");
            if is_hair_entry_with_profile(mod_root, &entry.rel_path, &rl, game_type) || is_zzmi_head
            {
                selected.insert(entry.rel_path.clone());
                added_dedicated_hair = true;
            }
        }
        // On ZZMI & EFMI mods without a dedicated `*Hair*` file (`Belle` shared body, `Ellen`
        // hash-named `7f89a2b3`, `EFMI Ardelia` `278e343e-1-DiffuseMap.dds`), select any non-face
        // entry whose 3D UV projection contains `UV_REGION_HEAD_HAIR`.
        if matches!(game_type, GameType::Zzmi | GameType::Efmi) && !added_dedicated_hair {
            for entry in &plan.entries {
                let rl = entry.rel_path.to_ascii_lowercase();
                let is_confirmed_face = entry.target_kind == GlossyTargetKind::FaceDiffuse
                    && (game_type != GameType::Efmi || rl.contains("face"));
                if rl.contains("face") || is_confirmed_face {
                    continue;
                }
                let diff_check = entry
                    .paired_diffuse_rel_path
                    .as_deref()
                    .unwrap_or(&entry.rel_path);
                let has_3d_hair = uv_projection::project_uv_anatomy_map(
                    mod_root,
                    diff_check,
                    game_type,
                    mod_prof.as_deref(),
                )
                .and_then(|m| m.head_hair_only_mask(64, 64))
                .is_some();
                if has_3d_hair {
                    selected.insert(entry.rel_path.clone());
                }
            }
        }
    }
    let selected_refs: BTreeSet<&str> = selected.iter().map(String::as_str).collect();
    let body_ref_l = resolve_body_ref_l(
        mod_root,
        game_type,
        &plan.entries,
        &selected_refs,
        &resolved,
    );
    let has_custom_uv = resolved
        .effective_recolor_layers()
        .iter()
        .any(|l| l.target == RecolorTarget::CustomUv);
    let mut processed_diffuses = BTreeSet::new();
    let mut out = HashMap::new();

    for entry in plan.entries {
        if !selected.contains(&entry.rel_path) {
            continue;
        }
        let rel_lower = entry.rel_path.to_ascii_lowercase();
        let file_name_entry = rel_lower.rsplit(['/', '\\']).next().unwrap_or(&rel_lower);
        // On shared Natlan `*Body*` atlases (`Citlali`, `Jahoda`), hair lives on `*Body*Diffuse.dds`;
        // only skip pure body entries in hair-only mode when they carry zero `UV_REGION_HEAD_HAIR`.
        if hair_recolor_only_mode
            && file_name_entry.contains("body")
            && !file_name_entry.contains("hair")
        {
            let diff_check = entry
                .paired_diffuse_rel_path
                .as_deref()
                .unwrap_or(&entry.rel_path);
            let has_3d_hair = uv_projection::project_uv_anatomy_map(
                mod_root,
                diff_check,
                game_type,
                mod_prof.as_deref(),
            )
            .and_then(|m| m.head_hair_only_mask(64, 64))
            .is_some();
            if !has_3d_hair {
                continue;
            }
        }
        let source_path = source_or_backup(&mod_root.join(&entry.rel_path));
        if !source_path.is_file() {
            continue;
        }

        if entry.target_kind.is_diffuse_only() {
            // Never touch, flatten, or return confirmed FaceDiffuse textures unless skin tone FX or
            // CustomUv is active. Allow hash-named EFMI hair+body atlases (`Ardelia`
            // `278e343e-1-DiffuseMap.dds`) through when Hair Recolor is active!
            let is_efmi_ambiguous_hair_atlas = game_type == GameType::Efmi
                && has_hair_recolor_fx
                && !file_name_entry.contains("face");
            if entry.target_kind == GlossyTargetKind::FaceDiffuse
                && !resolved.has_skin_tone_fx()
                && !has_custom_uv
                && !is_efmi_ambiguous_hair_atlas
            {
                continue;
            }
            let allow_diffuse_gloss =
                entry.target_kind == GlossyTargetKind::BodyDiffuse && resolved.apply_gloss;
            if !resolved.has_diffuse_fx()
                && resolved.wet_fx.preset == WetPreset::Off
                && !allow_diffuse_gloss
            {
                continue;
            }
            let preview_dim = live_preview_max_dim_for_path(&source_path);
            let face_img_res = if entry.target_kind == GlossyTargetKind::FaceDiffuse {
                // Flatten zero-alpha FaceDiffuse (`SRMI Robin` A=0) BEFORE resizing so premultiplied
                // resampling never zeroes out RGB channels.
                decode_face_preview_rgba(&source_path, preview_dim)
            } else {
                decode_source_rgba(&source_path, Some(preview_dim))
            };
            let Ok(mut face_img) = face_img_res else {
                continue;
            };
            let before_raw = face_img.as_raw().to_vec();
            apply_diffuse_only_fx(
                mod_root,
                &entry.rel_path,
                &source_path,
                game_type,
                entry.target_kind,
                &mut face_img,
                &resolved,
                body_ref_l,
                face_ctx.app_data_dir.as_deref(),
            );
            if face_img.as_raw() == before_raw.as_slice() {
                continue;
            }
            if entry.target_kind == GlossyTargetKind::FaceDiffuse {
                for alpha in face_img.as_mut().iter_mut().skip(3).step_by(4) {
                    *alpha = 255;
                }
            }
            if let Some(url) = encode_diffuse_preview_png_data_url(&face_img) {
                out.insert(entry.rel_path.clone(), url);
            }
            continue;
        }

        let lm_preview_dim = live_preview_max_dim_for_path(&source_path);
        let Ok(mut rgba) = decode_source_rgba(&source_path, Some(lm_preview_dim)) else {
            continue;
        };
        let (tw, th) = rgba.dimensions();
        let diff_src_path = entry
            .paired_diffuse_rel_path
            .as_ref()
            .map(|rel| source_or_backup(&mod_root.join(rel)));
        let mut diff_full_rgba = diff_src_path.as_deref().and_then(|src| {
            let diff_dim = live_preview_max_dim_for_path(src);
            decode_source_rgba(src, Some(diff_dim)).ok()
        });
        let diffuse_for_lm = diff_full_rgba.as_ref().map(|d_rgba| {
            if d_rgba.dimensions() == (tw, th) {
                d_rgba.clone()
            } else {
                image::imageops::resize(d_rgba, tw, th, FilterType::CatmullRom)
            }
        });
        let mut mask = match resolved.scope {
            GlossyScope::AutoSkin => Some(compute_skin_mask_cached(
                game_type,
                entry.target_kind,
                &source_path,
                &rgba,
                diff_src_path.as_deref(),
                diffuse_for_lm.as_ref(),
            )),
            GlossyScope::WholeTexture => None,
        };
        if let Some(ref mut m) = mask {
            let tex_for_uv = entry
                .paired_diffuse_rel_path
                .as_deref()
                .unwrap_or(&entry.rel_path);
            apply_weapon_uv_exclusion(
                mod_root,
                tex_for_uv,
                game_type,
                m,
                diffuse_for_lm.as_ref(),
                tw,
                th,
            );
            // Protect baked eyes on shared `Head` atlases (e.g. `Kirara Phantom`) from skin tan.
            if rel_lower.contains("head") && !rel_lower.contains("face") {
                if let Some(ref dr) = diffuse_for_lm {
                    super::eye_guard::exclude_face_eye_islands(m, dr);
                }
            }
        }
        let (aux_trans, aux_metal, cluster_raw) = load_aux_and_cluster(
            mod_root,
            game_type,
            &entry.rel_path,
            &rel_lower,
            entry.target_kind,
            &source_path,
            &rgba,
            diff_src_path.as_deref(),
            diffuse_for_lm.as_ref(),
            &resolved,
        );
        let cluster_override = cluster_raw.as_ref().map(|(labels, cw, ch)| {
            build_multi_cluster_mask(labels, *cw, *ch, tw, th, &resolved.selected_cluster_ids)
        });
        let cloth_mask = build_cloth_mask_for_dims(
            mask.as_deref(),
            cluster_raw.as_ref(),
            aux_trans.as_ref(),
            tw,
            th,
            &rgba,
            entry.target_kind,
            &resolved.selected_cluster_ids,
            zzmi_mat_r_is_cutout,
        );
        let orig_lm_for_recolor = rgba.clone();
        let is_hair_entry =
            is_hair_entry_with_profile(mod_root, &entry.rel_path, &rel_lower, game_type);

        if resolved.has_lightmap_fx() {
            apply_lightmap_fx_stage(
                mod_root,
                game_type,
                &mut rgba,
                entry.target_kind,
                &entry.rel_path,
                is_hair_entry,
                mask.as_deref(),
                &cloth_mask,
                &resolved,
                zzmi_mat_r_is_cutout,
            );
            if let Some(url) = encode_png_data_url(&rgba) {
                out.insert(entry.rel_path.clone(), url);
            }
        }

        let needs_paired_diffuse =
            resolved.has_diffuse_fx() || (resolved.apply_gloss && is_naturally_dark_skin);
        if needs_paired_diffuse {
            if let (Some(diff_rel), Some(mut diff_img)) =
                (entry.paired_diffuse_rel_path, diff_full_rgba.take())
            {
                if processed_diffuses.insert(diff_rel.clone()) {
                    let (dw, dh) = diff_img.dimensions();
                    let diff_mask_resized = if (dw, dh) != (tw, th) {
                        mask.as_ref()
                            .map(|m| resize_mask_if_needed(m, tw, th, dw, dh))
                    } else {
                        None
                    };
                    let diff_mask_ref = diff_mask_resized.as_deref().or(mask.as_deref());
                    let diff_cloth_resized = if (dw, dh) != (tw, th) {
                        Some(build_cloth_mask_for_dims(
                            diff_mask_ref,
                            cluster_raw.as_ref(),
                            aux_trans.as_ref(),
                            dw,
                            dh,
                            &diff_img,
                            entry.target_kind,
                            &resolved.selected_cluster_ids,
                            zzmi_mat_r_is_cutout,
                        ))
                    } else {
                        None
                    };
                    let diff_cloth_ref = diff_cloth_resized.as_deref().unwrap_or(&cloth_mask);
                    let before_diff_raw = diff_img.as_raw().to_vec();
                    apply_paired_diffuse_stage(
                        mod_root,
                        &diff_rel,
                        game_type,
                        entry.target_kind,
                        &rel_lower,
                        is_hair_entry,
                        &mut diff_img,
                        &orig_lm_for_recolor,
                        mask.as_deref(),
                        diff_mask_ref,
                        diff_cloth_ref,
                        cluster_override.as_deref(),
                        aux_trans.as_ref(),
                        aux_metal.as_ref(),
                        skin_baseline,
                        body_ref_l,
                        &resolved,
                        face_ctx.app_data_dir.as_deref(),
                    );
                    if diff_img.as_raw() != before_diff_raw.as_slice() {
                        if let Some(url) = encode_diffuse_preview_png_data_url(&diff_img) {
                            out.insert(diff_rel, url);
                        }
                    }
                }
            }
        }

        if resolved.wet_fx.preset != WetPreset::Off && !is_hair_entry {
            if let Some(nm_rel) =
                resolve_normal_map_with_profile(mod_root, game_type, &entry.rel_path)
            {
                let nm_src = source_or_backup(&mod_root.join(&nm_rel));
                let nm_dim = live_preview_max_dim_for_path(&nm_src);
                if let Ok(mut nm_img) = decode_source_rgba(&nm_src, Some(nm_dim)) {
                    let (nw, nh) = nm_img.dimensions();
                    let nm_mask = compute_nm_mask(mask.as_deref(), tw, th, nw, nh);
                    apply_wet_normal_map(&mut nm_img, &nm_mask, &resolved.wet_fx);
                    if let Some(url) = encode_png_data_url(&nm_img) {
                        out.insert(nm_rel, url);
                    }
                }
            }
        }
    }

    // Also populate `__emmm_auto_face__` whenever Auto Sync Face + skin tone FX are active so
    // fallback cached/base-asset FBX faces in 3D live preview always stay synced with body tan,
    // even if a mod has an unreferenced/swapped-slot face file on disk.
    if resolved.auto_sync_face && resolved.has_skin_tone_fx() {
        if let Some(auto_face) = resolve_auto_face(mod_root, game_type, face_ctx) {
            if let Ok(data_url) =
                preview_auto_face_data_url(game_type, &auto_face, &resolved, body_ref_l)
            {
                out.insert(AUTO_FACE_PREVIEW_KEY.to_string(), data_url);
            }
        }
    }

    // SRMI body-only mods (`YukongTransparent`) rely on cached/base-asset vanilla hair
    // (`cachedbaseasset::srmi/Yukong/YukongHairADiffuse.dds`): preview Hair Recolor/Ombre on the
    // injected base-asset hair diffuse so 3D live preview matches in-game recolor cleanly.
    if game_type == GameType::Srmi && has_hair_recolor_fx {
        let has_local_hair = processed_diffuses
            .iter()
            .any(|p| p.to_ascii_lowercase().contains("hair"));
        if !has_local_hair {
            if let Some(app_dir) = face_ctx.app_data_dir.as_deref() {
                if let Ok(mut man) =
                    crate::modules::library::application::mod3d::resolve_mod_3d_manifest(
                        mod_root, game_type,
                    )
                {
                    crate::modules::library::application::mod3d::base_assets::augment_manifest_with_base_assets(
                        &mut man,
                        mod_root,
                        None,
                        game_type,
                        app_dir,
                        face_ctx.local_base_assets_dir.as_deref(),
                        false,
                    );
                    let cache_root =
                        crate::modules::library::application::mod3d::base_assets::base_assets_cache_root(
                            app_dir,
                        );
                    let mut seen_base_hair = BTreeSet::new();
                    for draw in &man.draws {
                        let Some(diff) = draw.textures.iter().find(|t| {
                            t.role == crate::modules::library::application::mod3d::Mod3dTextureRole::Diffuse
                                && t.rel_path.to_ascii_lowercase().contains("hair")
                                && (t.rel_path.starts_with(
                                    crate::modules::library::application::mod3d::base_assets::CACHED_BASE_ASSET_PREFIX,
                                ) || t.rel_path.starts_with(
                                    crate::modules::library::application::mod3d::base_assets::BASE_ASSET_PREFIX,
                                ))
                        }) else {
                            continue;
                        };
                        if !seen_base_hair.insert(diff.rel_path.clone()) {
                            continue;
                        }
                        let abs_diff = if let Some(rest) = diff.rel_path.strip_prefix(
                            crate::modules::library::application::mod3d::base_assets::CACHED_BASE_ASSET_PREFIX,
                        ) {
                            cache_root.join(rest)
                        } else if let (Some(local_root), Some(rest)) = (
                            face_ctx.local_base_assets_dir.as_deref(),
                            diff.rel_path.strip_prefix(
                                crate::modules::library::application::mod3d::base_assets::BASE_ASSET_PREFIX,
                            ),
                        ) {
                            local_root.join(rest)
                        } else {
                            continue;
                        };
                        if !abs_diff.is_file() {
                            continue;
                        }
                        let hair_dim = live_preview_max_dim_for_path(&abs_diff);
                        let Ok(mut hair_img) = decode_source_rgba(&abs_diff, Some(hair_dim)) else {
                            continue;
                        };
                        let before_raw = hair_img.as_raw().to_vec();
                        let ref_img = hair_img.clone();
                        let rel_low = diff.rel_path.to_ascii_lowercase();
                        apply_recolor_layers_to_diffuse(
                            Some(mod_root),
                            Some(&diff.rel_path),
                            game_type,
                            GlossyTargetKind::BodyDiffuse,
                            &rel_low,
                            &mut hair_img,
                            &ref_img,
                            None,
                            None,
                            None,
                            None,
                            &resolved,
                            face_ctx.app_data_dir.as_deref(),
                        );
                        if hair_img.as_raw() != before_raw.as_slice() {
                            if let Some(url) = encode_diffuse_preview_png_data_url(&hair_img) {
                                out.insert(diff.rel_path.clone(), url);
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(out)
}

/// Applies Glossy-Only, Tan-Only, or Glossy+Tan to the selected target paths inside `mod_root`.
pub fn apply_glossy_skin(
    mod_root: &Path,
    game_type: GameType,
    target_rel_paths: &[String],
    params: &GlossySkinParams,
    face_ctx: &FaceSyncContext,
) -> Result<GlossyApplyResult, AppError> {
    if !is_supported_studio_game(game_type) {
        return Err(AppError::Validation(
            "Skin & Material Studio currently supports GIMI, SRMI, ZZMI, HIMI, and EFMI only."
                .into(),
        ));
    }

    let plan = scan_targets_light(mod_root, game_type);
    let mod_prof = profile_mod(mod_root, game_type).ok();
    // Enforce the exact same entity-kind skin-tan guard as `preview_transformed_lightmaps`
    // so 3D preview and on-disk apply cannot drift on non-humanoid/partner mods.
    let entity_allows_skin_tan = mod_prof
        .as_ref()
        .map(|p| p.entity_kind.allows_skin_tan())
        .unwrap_or(true);
    let zzmi_mat_r_is_cutout = mod_prof
        .as_ref()
        .map(|p| p.channel_map.zzmi_mat_r_is_cutout)
        .unwrap_or(true);
    let skin_baseline = mod_prof.as_ref().and_then(|p| p.skin_baseline);
    let is_naturally_dark_skin = skin_baseline.is_some_and(|s| s.is_naturally_dark_skin);
    let has_own_face_diffuse = plan.has_own_face_diffuse;
    let mut resolved = params.resolved(game_type);
    if !entity_allows_skin_tan {
        resolved.skin_tan_amount = 0;
        resolved.skin_brighten_amount = 0;
        resolved.skin_contour_amount = 0;
        resolved.auto_sync_face = false;
    }
    let mut selected_owned: BTreeSet<String> = target_rel_paths.iter().cloned().collect();
    if resolved.auto_sync_face && resolved.has_skin_tone_fx() {
        if let Some(primary_face) = plan
            .entries
            .iter()
            .filter(|e| e.target_kind == GlossyTargetKind::FaceDiffuse)
            .min_by_key(|e| super::expression_face_penalty(&e.rel_path.to_ascii_lowercase()))
        {
            selected_owned.insert(primary_face.rel_path.clone());
        }
    }
    let has_hair_recolor_fx = resolved
        .effective_recolor_layers()
        .iter()
        .any(|l| l.target == RecolorTarget::Hair && l.strength > 0);
    if has_hair_recolor_fx {
        let mut added_dedicated_hair = false;
        for entry in &plan.entries {
            let rl = entry.rel_path.to_ascii_lowercase();
            let is_zzmi_head = game_type == GameType::Zzmi
                && (rl.starts_with("head/")
                    || rl.contains("/head/")
                    || rl.starts_with("hair/")
                    || rl.contains("/hair/"))
                && !rl.contains("face")
                && !rl.contains("body");
            if is_hair_entry_with_profile(mod_root, &entry.rel_path, &rl, game_type) || is_zzmi_head
            {
                selected_owned.insert(entry.rel_path.clone());
                added_dedicated_hair = true;
            }
        }
        if matches!(game_type, GameType::Zzmi | GameType::Efmi) && !added_dedicated_hair {
            for entry in &plan.entries {
                let rl = entry.rel_path.to_ascii_lowercase();
                let is_confirmed_face = entry.target_kind == GlossyTargetKind::FaceDiffuse
                    && (game_type != GameType::Efmi || rl.contains("face"));
                if rl.contains("face") || is_confirmed_face {
                    continue;
                }
                let diff_check = entry
                    .paired_diffuse_rel_path
                    .as_deref()
                    .unwrap_or(&entry.rel_path);
                let has_3d_hair = uv_projection::project_uv_anatomy_map(
                    mod_root,
                    diff_check,
                    game_type,
                    mod_prof.as_deref(),
                )
                .and_then(|m| m.head_hair_only_mask(64, 64))
                .is_some();
                if has_3d_hair {
                    selected_owned.insert(entry.rel_path.clone());
                }
            }
        }
    }
    let selected: BTreeSet<&str> = selected_owned.iter().map(String::as_str).collect();
    let preferred_own_face_rel = plan
        .entries
        .iter()
        .filter(|e| {
            e.target_kind == super::GlossyTargetKind::FaceDiffuse
                && selected.contains(e.rel_path.as_str())
        })
        .min_by_key(|e| super::expression_face_penalty(&e.rel_path.to_ascii_lowercase()))
        .map(|e| e.rel_path.clone());
    let has_custom_uv = resolved
        .effective_recolor_layers()
        .iter()
        .any(|l| l.target == RecolorTarget::CustomUv);
    let hair_recolor_only_mode = is_hair_recolor_only_mode(&resolved, has_hair_recolor_fx);
    let body_ref_l = resolve_body_ref_l(mod_root, game_type, &plan.entries, &selected, &resolved);
    let mut result = GlossyApplyResult::default();
    let mut processed_diffuses = BTreeSet::new();
    let mut variant_styled_map = std::collections::BTreeMap::new();
    let is_variant_mode = resolved.variant_mode;

    for entry in plan.entries {
        if !selected.contains(entry.rel_path.as_str()) {
            result.skipped += 1;
            continue;
        }

        let target_path = mod_root.join(&entry.rel_path);
        if !target_path.is_file() {
            result.failed += 1;
            result
                .errors
                .push(format!("Missing file: {}", entry.rel_path));
            continue;
        }
        let bak_path = backup_path_for(&target_path);
        let src_path = source_or_backup(&target_path);
        let rel_lower = entry.rel_path.to_ascii_lowercase();
        let file_name_entry = rel_lower.rsplit(['/', '\\']).next().unwrap_or(&rel_lower);
        if hair_recolor_only_mode
            && file_name_entry.contains("body")
            && !file_name_entry.contains("hair")
        {
            let diff_check = entry
                .paired_diffuse_rel_path
                .as_deref()
                .unwrap_or(&entry.rel_path);
            let has_3d_hair = uv_projection::project_uv_anatomy_map(
                mod_root,
                diff_check,
                game_type,
                mod_prof.as_deref(),
            )
            .and_then(|m| m.head_hair_only_mask(64, 64))
            .is_some();
            if !has_3d_hair {
                result.skipped += 1;
                continue;
            }
        }

        if entry.target_kind.is_diffuse_only() {
            let is_efmi_ambiguous_hair_atlas = game_type == GameType::Efmi
                && has_hair_recolor_fx
                && !file_name_entry.contains("face");
            let needs_face_fx = entry.target_kind != GlossyTargetKind::FaceDiffuse
                || resolved.has_skin_tone_fx()
                || has_custom_uv
                || is_efmi_ambiguous_hair_atlas;
            let allow_diffuse_gloss =
                entry.target_kind == GlossyTargetKind::BodyDiffuse && resolved.apply_gloss;
            if needs_face_fx
                && (resolved.has_diffuse_fx()
                    || resolved.wet_fx.preset != WetPreset::Off
                    || allow_diffuse_gloss)
            {
                let mut face_img = match decode_source_rgba(&src_path, None) {
                    Ok(v) => v,
                    Err(e) => {
                        result.failed += 1;
                        result
                            .errors
                            .push(format!("Decode failed for {}: {e}", entry.rel_path));
                        continue;
                    }
                };
                apply_diffuse_only_fx(
                    mod_root,
                    &entry.rel_path,
                    &src_path,
                    game_type,
                    entry.target_kind,
                    &mut face_img,
                    &resolved,
                    body_ref_l,
                    face_ctx.app_data_dir.as_deref(),
                );
                let mut staged_warnings = Vec::new();
                let staged = match stage_encode_dds(
                    mod_root,
                    &entry.rel_path,
                    &target_path,
                    &bak_path,
                    &src_path,
                    &face_img,
                    true,
                    is_variant_mode,
                    resolved.generate_mipmaps,
                    &mut staged_warnings,
                    "",
                ) {
                    Ok(s) => s,
                    Err(e) => {
                        result.failed += 1;
                        result.errors.push(e);
                        continue;
                    }
                };
                if let Err(e) = commit_target_ops(
                    vec![StagedTargetOp::Write(staged)],
                    is_variant_mode,
                    &mut variant_styled_map,
                ) {
                    result.failed += 1;
                    result.errors.push(e);
                    continue;
                }
                result.warnings.extend(staged_warnings);
                result.applied += 1;
            } else if !is_variant_mode && bak_path.is_file() {
                match fs::rename(&bak_path, &target_path) {
                    Ok(()) => result.applied += 1,
                    Err(e) => {
                        result.failed += 1;
                        result
                            .errors
                            .push(format!("Restore failed for {}: {e}", entry.rel_path));
                    }
                }
            } else {
                result.skipped += 1;
            }
            continue;
        }

        let mut rgba = match decode_source_rgba(&src_path, None) {
            Ok(v) => v,
            Err(e) => {
                result.failed += 1;
                result
                    .errors
                    .push(format!("Decode failed for {}: {e}", entry.rel_path));
                continue;
            }
        };
        let needs_paired_diffuse =
            resolved.has_diffuse_fx() || (resolved.apply_gloss && is_naturally_dark_skin);
        let diff_paths = entry.paired_diffuse_rel_path.as_ref().map(|rel| {
            let p = mod_root.join(rel);
            let bak = backup_path_for(&p);
            let src = source_or_backup(&p);
            (rel.as_str(), p, bak, src)
        });
        let mut decoded_paired_diff = diff_paths
            .as_ref()
            .and_then(|(_, p, _, src)| p.is_file().then(|| decode_source_rgba(src, None)));
        let (lw, lh) = rgba.dimensions();
        let diffuse_rgba_ref = decoded_paired_diff.as_ref().and_then(|r| r.as_ref().ok());
        let resized_diffuse_for_lm = diffuse_rgba_ref.and_then(|d_rgba| {
            if d_rgba.dimensions() == (lw, lh) {
                None
            } else {
                Some(image::imageops::resize(
                    d_rgba,
                    lw,
                    lh,
                    FilterType::CatmullRom,
                ))
            }
        });
        let diffuse_for_lm_ref = resized_diffuse_for_lm.as_ref().or(diffuse_rgba_ref);
        let diff_src_opt = diff_paths.as_ref().map(|(_, _, _, src)| src.as_path());
        let mut mask = match resolved.scope {
            GlossyScope::AutoSkin => Some(compute_skin_mask_cached(
                game_type,
                entry.target_kind,
                &src_path,
                &rgba,
                diff_src_opt,
                diffuse_for_lm_ref,
            )),
            GlossyScope::WholeTexture => None,
        };
        if let Some(ref mut m) = mask {
            let tex_for_uv = entry
                .paired_diffuse_rel_path
                .as_deref()
                .unwrap_or(&entry.rel_path);
            apply_weapon_uv_exclusion(
                mod_root,
                tex_for_uv,
                game_type,
                m,
                diffuse_for_lm_ref,
                lw,
                lh,
            );
            // Protect baked eyes on shared `Head` atlases from skin tan (parity with preview).
            if rel_lower.contains("head") && !rel_lower.contains("face") {
                if let Some(dr) = diffuse_for_lm_ref {
                    super::eye_guard::exclude_face_eye_islands(m, dr);
                }
            }
        }
        let (aux_trans, aux_metal, cluster_override) = load_aux_and_cluster(
            mod_root,
            game_type,
            &entry.rel_path,
            &rel_lower,
            entry.target_kind,
            &src_path,
            &rgba,
            diff_src_opt,
            diffuse_for_lm_ref,
            &resolved,
        );
        let cloth_mask = build_cloth_mask_for_dims(
            mask.as_deref(),
            cluster_override.as_ref(),
            aux_trans.as_ref(),
            lw,
            lh,
            &rgba,
            entry.target_kind,
            &resolved.selected_cluster_ids,
            zzmi_mat_r_is_cutout,
        );
        let orig_lm_for_recolor = rgba.clone();
        let is_hair_entry =
            is_hair_entry_with_profile(mod_root, &entry.rel_path, &rel_lower, game_type);

        // Stage ALL sub-stages (LightMap + paired Diffuse + paired NormalMap) in memory BEFORE
        // creating any `.glossy.bak` or modifying live files so any failure leaves zero orphans.
        let mut target_ops: Vec<StagedTargetOp> = Vec::new();
        let mut staged_warnings: Vec<String> = Vec::new();
        let mut stage_error: Option<String> = None;
        let mut pending_diff_rel: Option<String> = None;

        // 1. LightMap / MaterialMap
        if resolved.has_lightmap_fx() {
            apply_lightmap_fx_stage(
                mod_root,
                game_type,
                &mut rgba,
                entry.target_kind,
                &entry.rel_path,
                is_hair_entry,
                mask.as_deref(),
                &cloth_mask,
                &resolved,
                zzmi_mat_r_is_cutout,
            );
            match stage_encode_dds(
                mod_root,
                &entry.rel_path,
                &target_path,
                &bak_path,
                &src_path,
                &rgba,
                false,
                is_variant_mode,
                resolved.generate_mipmaps,
                &mut staged_warnings,
                "",
            ) {
                Ok(staged) => target_ops.push(StagedTargetOp::Write(staged)),
                Err(e) => stage_error = Some(e),
            }
        } else if !is_variant_mode && bak_path.is_file() {
            target_ops.push(StagedTargetOp::Restore {
                rel_path: entry.rel_path.clone(),
                target_path: target_path.clone(),
                bak_path: bak_path.clone(),
            });
        }

        // 2. Paired Diffuse (deduplicated so ZZMI MaterialMap never clobbers LightMap's Diffuse!)
        if stage_error.is_none() {
            if let Some((diff_rel, diff_path, diff_bak, diff_src)) = diff_paths {
                if needs_paired_diffuse
                    && diff_path.is_file()
                    && !processed_diffuses.contains(diff_rel)
                {
                    let diff_decoded = match decoded_paired_diff.take() {
                        Some(res) => res,
                        None => decode_source_rgba(&diff_src, None),
                    };
                    match diff_decoded {
                        Ok(mut diff_img) => {
                            let (dw, dh) = diff_img.dimensions();
                            let diff_mask = mask
                                .as_ref()
                                .map(|m| resize_mask_if_needed(m, lw, lh, dw, dh));
                            let diff_cloth_mask = build_cloth_mask_for_dims(
                                diff_mask.as_deref(),
                                cluster_override.as_ref(),
                                aux_trans.as_ref(),
                                dw,
                                dh,
                                &diff_img,
                                entry.target_kind,
                                &resolved.selected_cluster_ids,
                                zzmi_mat_r_is_cutout,
                            );
                            let lm_cluster_mask =
                                cluster_override.as_ref().map(|(labels, cw, ch)| {
                                    build_multi_cluster_mask(
                                        labels,
                                        *cw,
                                        *ch,
                                        lw,
                                        lh,
                                        &resolved.selected_cluster_ids,
                                    )
                                });
                            apply_paired_diffuse_stage(
                                mod_root,
                                diff_rel,
                                game_type,
                                entry.target_kind,
                                &rel_lower,
                                is_hair_entry,
                                &mut diff_img,
                                &orig_lm_for_recolor,
                                mask.as_deref(),
                                diff_mask.as_deref(),
                                &diff_cloth_mask,
                                lm_cluster_mask.as_deref(),
                                aux_trans.as_ref(),
                                aux_metal.as_ref(),
                                skin_baseline,
                                body_ref_l,
                                &resolved,
                                face_ctx.app_data_dir.as_deref(),
                            );
                            match stage_encode_dds(
                                mod_root,
                                diff_rel,
                                &diff_path,
                                &diff_bak,
                                &diff_src,
                                &diff_img,
                                true,
                                is_variant_mode,
                                resolved.generate_mipmaps,
                                &mut staged_warnings,
                                "Diffuse ",
                            ) {
                                Ok(staged) => {
                                    target_ops.push(StagedTargetOp::Write(staged));
                                    pending_diff_rel = Some(diff_rel.to_string());
                                }
                                Err(e) => stage_error = Some(e),
                            }
                        }
                        Err(e) => {
                            stage_error = Some(format!("Diffuse decode failed for {diff_rel}: {e}"))
                        }
                    }
                } else if !is_variant_mode && !needs_paired_diffuse && diff_bak.is_file() {
                    target_ops.push(StagedTargetOp::Restore {
                        rel_path: diff_rel.to_string(),
                        target_path: diff_path,
                        bak_path: diff_bak,
                    });
                }
            }
        }

        // 3. Paired NormalMap (wet droplets)
        if stage_error.is_none() {
            if let Some(nm_rel) =
                resolve_normal_map_with_profile(mod_root, game_type, &entry.rel_path)
            {
                let nm_path = mod_root.join(&nm_rel);
                let nm_bak = backup_path_for(&nm_path);
                let nm_src = source_or_backup(&nm_path);
                if resolved.wet_fx.preset != WetPreset::Off && !is_hair_entry && nm_path.is_file() {
                    match decode_source_rgba(&nm_src, None) {
                        Ok(mut nm_img) => {
                            let (nw, nh) = nm_img.dimensions();
                            let nm_mask = compute_nm_mask(mask.as_deref(), lw, lh, nw, nh);
                            apply_wet_normal_map(&mut nm_img, &nm_mask, &resolved.wet_fx);
                            match stage_encode_dds(
                                mod_root,
                                &nm_rel,
                                &nm_path,
                                &nm_bak,
                                &nm_src,
                                &nm_img,
                                false,
                                is_variant_mode,
                                resolved.generate_mipmaps,
                                &mut staged_warnings,
                                "NormalMap ",
                            ) {
                                Ok(staged) => target_ops.push(StagedTargetOp::Write(staged)),
                                Err(e) => stage_error = Some(e),
                            }
                        }
                        Err(e) => {
                            stage_error = Some(format!("NormalMap decode failed for {nm_rel}: {e}"))
                        }
                    }
                } else if !is_variant_mode
                    && resolved.wet_fx.preset == WetPreset::Off
                    && nm_bak.is_file()
                {
                    target_ops.push(StagedTargetOp::Restore {
                        rel_path: nm_rel,
                        target_path: nm_path,
                        bak_path: nm_bak,
                    });
                }
            }
        }

        if let Some(err) = stage_error {
            result.failed += 1;
            result.errors.push(err);
            continue;
        }

        if target_ops.is_empty() {
            result.skipped += 1;
            continue;
        }

        if let Err(e) = commit_target_ops(target_ops, is_variant_mode, &mut variant_styled_map) {
            result.failed += 1;
            result.errors.push(e);
            continue;
        }
        if let Some(diff_rel) = pending_diff_rel {
            processed_diffuses.insert(diff_rel);
        }
        result.warnings.extend(staged_warnings);
        result.applied += 1;
    }

    if !is_variant_mode && result.applied > 0 {
        remove_variant_sidecar(mod_root);
    }

    if !has_own_face_diffuse && resolved.auto_sync_face && resolved.has_skin_tone_fx() {
        // Network pre-fetching runs BEFORE acquiring `op_lock`; never block on HTTP under lock.
        match resolve_auto_face_with_mode(mod_root, game_type, face_ctx, false) {
            Some(auto_face) => {
                match apply_face_sidecar(mod_root, game_type, &auto_face, &resolved, body_ref_l) {
                    Ok(warn) => {
                        if let Some(w) = warn {
                            result.warnings.push(format!("Auto Sync Face: {w}"));
                        }
                        result.applied += 1;
                    }
                    Err(e) => {
                        result
                            .warnings
                            .push(format!("Auto Sync Face skipped ({e})."));
                    }
                }
            }
            None => {
                result.warnings.push(
                    "Auto Sync Face: no vanilla Face Diffuse texture/hash found in sibling mods or Base Assets."
                        .to_string(),
                );
            }
        }
    } else if has_own_face_diffuse && resolved.auto_sync_face && resolved.has_diffuse_fx() {
        // Mod has its own custom face DDS (e.g. custom eyes/makeup), so point a match_priority=10
        // sidecar INI to it when we know the live FaceDiffuse hash — guarantees stale mod INIs
        // still display the tanned face in-game without overwriting custom eyes.
        if let (Some(own_face_rel), Some(face_hash)) = (
            preferred_own_face_rel.as_deref(),
            extract_face_hash_from_mod_inis(mod_root).or_else(|| {
                resolve_auto_face_with_mode(mod_root, game_type, face_ctx, false)
                    .and_then(|f| f.face_hash)
            }),
        ) {
            if let Err(e) =
                write_mod_face_sidecar_ini(mod_root, game_type, own_face_rel, &face_hash)
            {
                result
                    .warnings
                    .push(format!("Face override sidecar skipped ({e})."));
            }
        }
    } else {
        remove_face_sidecar(mod_root);
    }

    if is_variant_mode && !variant_styled_map.is_empty() {
        let hotkey = sanitize_variant_hotkey(resolved.variant_hotkey.as_deref());
        match write_variant_sidecar_ini(mod_root, &hotkey, &variant_styled_map) {
            Ok(Some(w)) => result.warnings.push(w),
            Ok(None) => {}
            Err(e) => result
                .warnings
                .push(format!("Variant INI generation failed: {e}")),
        }
    }

    if result.applied > 0 {
        let clean_hotkey =
            is_variant_mode.then(|| sanitize_variant_hotkey(resolved.variant_hotkey.as_deref()));
        let state = GlossyActiveState {
            preset: params.preset,
            grainy: resolved.grainy,
            red_intensity: resolved.red_intensity,
            blue_sharpness: resolved.blue_sharpness,
            black_edge_suppression: params.black_edge_suppression,
            skin_texture_overlay: resolved.skin_texture_overlay,
            skin_tan_amount: resolved.skin_tan_amount,
            skin_tan_undertone: resolved.skin_tan_undertone,
            auto_sync_face: resolved.auto_sync_face,
            preserve_blush: resolved.preserve_blush,
            subtle_face_gloss: resolved.subtle_face_gloss,
            skin_brighten_amount: resolved.skin_brighten_amount,
            skin_contour_amount: resolved.skin_contour_amount,
            skin_highlight_intensity: resolved.skin_highlight_intensity,
            skin_highlight_tone: resolved.skin_highlight_tone,
            outfit_finish: resolved.outfit_finish,
            wet_fx: resolved.wet_fx,
            recolor: resolved.recolor,
            recolor_layers: resolved.recolor_layers,
            custom_uv_seed: resolved.custom_uv_seed,
            selected_cluster_id: resolved.selected_cluster_ids.first().copied(),
            cluster_k: Some(resolved.cluster_k),
            selected_cluster_ids: resolved.selected_cluster_ids,
            stocking_tint_hex: resolved.stocking_tint_hex,
            stocking_sheer: resolved.stocking_sheer,
            stocking_target: resolved.stocking_target,
            variant_mode: is_variant_mode,
            variant_hotkey: clean_hotkey,
        };
        match serde_json::to_vec_pretty(&state) {
            Ok(json) => {
                let meta_path = mod_root.join(GLOSSY_META_FILENAME);
                if let Err(e) = write_atomic(&meta_path, &json) {
                    result
                        .warnings
                        .push(format!("Failed to persist {GLOSSY_META_FILENAME}: {e}"));
                }
            }
            Err(e) => {
                result
                    .warnings
                    .push(format!("Failed to serialize {GLOSSY_META_FILENAME}: {e}"));
            }
        }
    }

    if result.applied > 0 {
        invalidate_glossy_preview_caches(Some(mod_root));
        crate::modules::library::application::mod_profile::invalidate_mod_caches(Some(mod_root));
    }

    Ok(result)
}

/// Restores all `*.glossy.bak` backups inside `mod_root` back to their original `.dds` files.
pub fn revert_glossy_skin(mod_root: &Path) -> Result<GlossyRevertResult, AppError> {
    let summary =
        crate::modules::library::application::mod_profile::file_transaction::revert_backed_up_files(
            mod_root,
            GLOSSY_BACKUP_SUFFIX,
            MAX_SCAN_DEPTH,
            MAX_SCAN_FILES,
            Some(GLOSSY_META_FILENAME),
        );
    let mut result = GlossyRevertResult {
        restored: summary.restored,
        failed: summary.failed,
        errors: summary.errors,
    };

    if remove_face_sidecar(mod_root) {
        result.restored += 1;
    }
    if remove_variant_sidecar(mod_root) {
        result.restored += 1;
    }

    if result.restored > 0 {
        invalidate_glossy_preview_caches(Some(mod_root));
        crate::modules::library::application::mod_profile::invalidate_mod_caches(Some(mod_root));
    }

    Ok(result)
}
