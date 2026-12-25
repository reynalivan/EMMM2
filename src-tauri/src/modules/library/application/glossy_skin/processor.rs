//! Pixel processor, OKLCH melanin tanning, BC7 Linear/sRGB DDS encoder, atomic writer, and revert.

use super::color_math::{
    grain_delta, is_blush_pixel, lerp_u8, oklch_to_srgb, pore_micro_detail, resize_mask_if_needed,
    srgb_to_oklch, wrap_hue_delta,
};
use super::detector::{
    backup_path_for, resolve_paired_metal_map, resolve_paired_normal_map,
    resolve_paired_transparency_mask, scan_targets_light, LightTargetEntry,
};
use super::face_sync::{
    apply_face_sidecar, extract_face_hash_from_mod_inis, preview_auto_face_data_url,
    remove_face_sidecar, resolve_auto_face, resolve_auto_face_with_mode,
    write_mod_face_sidecar_ini,
};
use super::material_segment::{
    apply_transparency_protection, build_multi_cluster_mask, cluster_materials_with_aux,
    pick_uv_island_mask, MaterialAuxMaps,
};
use super::outfit_finish::{apply_outfit_finish_diffuse, apply_outfit_finish_lightmap};
use super::recolor::apply_oklch_recolor;
use super::skin_mask::compute_skin_mask;
use super::variant_ini::{
    remove_variant_sidecar, sanitize_variant_hotkey, variant_dds_filename, variant_dds_path,
    write_variant_sidecar_ini,
};
use super::wet_fx::{apply_wet_clothes_diffuse, apply_wet_lightmap, apply_wet_normal_map};
use super::{
    CustomUvSeed, FaceSyncContext, GlossyActiveState, GlossyApplyResult, GlossyRevertResult,
    GlossyScope, GlossySkinParams, GlossyTargetKind, RecolorTarget, ResolvedGlossyParams,
    SkinTanUndertone, WetPreset, AUTO_FACE_PREVIEW_KEY, GLOSSY_BACKUP_SUFFIX, GLOSSY_META_FILENAME,
};
use crate::modules::games::api::domain::models::GameType;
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
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;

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

/// Applies all configured Diffuse skin adjustments (Tan, Brightening/Porcelain, Contour AO).
pub(super) fn apply_diffuse_skin_fx(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    resolved: &ResolvedGlossyParams,
    body_ref_l: Option<f32>,
) {
    if resolved.skin_tan_amount > 0 {
        transform_diffuse_tan_with_ref(
            img,
            mask,
            resolved.skin_tan_amount,
            resolved.skin_tan_undertone,
            body_ref_l,
            resolved.preserve_blush,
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
}

/// Applies a perceptually uniform OKLCH melanin tanning curve (`0..=100%`)
/// reaching rich ebony at `100%` without muddy grey or toxic orange shifts.
pub fn transform_diffuse_tan(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    tan_pct: u8,
    undertone: SkinTanUndertone,
) {
    transform_diffuse_tan_with_ref(img, mask, tan_pct, undertone, None, true);
}

/// Extended OKLCH melanin tanning supporting optional body-skin exposure matching
/// (`body_ref_l`) for seamless neck transitions and blush/lip preservation (`preserve_blush`).
pub(super) fn transform_diffuse_tan_with_ref(
    img: &mut RgbaImage,
    mask: Option<&[u8]>,
    tan_pct: u8,
    undertone: SkinTanUndertone,
    body_ref_l: Option<f32>,
    preserve_blush: bool,
) {
    if tan_pct == 0 {
        return;
    }
    let (width, _) = img.dimensions();
    let w_usize = width as usize;
    let strength = (tan_pct.min(100) as f32) / 100.0;

    let exposure_bias = match (body_ref_l, compute_skin_mean_oklch_l(img, mask)) {
        (Some(ref_l), Some(local_l)) => ((ref_l - local_l) * 0.70).clamp(-0.10, 0.10),
        _ => 0.0,
    };

    // Calibrated against real Genshin tanned skin tones (Candace/Dehya/Kaeya):
    // lower yellow-orange hue and moderate chroma prevent mustard/olive shifts under game lighting.
    let (target_hue, peak_c, ebony_c) = match undertone {
        SkinTanUndertone::Warm => (0.68_f32, 0.072_f32, 0.052_f32),
        SkinTanUndertone::Neutral => (0.74_f32, 0.058_f32, 0.042_f32),
        SkinTanUndertone::Cool => (0.60_f32, 0.056_f32, 0.040_f32),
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
                let (l, c, h) = srgb_to_oklch(row[p], row[p + 1], row[p + 2]);

                // Detect rosy blush / lip / pink makeup pixels to preserve natural warmth & freshness.
                let is_blush = is_blush_pixel(preserve_blush, c, h);

                // Toe-protected melanin lightness curve with optional neck-seam exposure alignment.
                let l_norm = (l + exposure_bias * weight).clamp(0.0, 1.0);
                let l_ebony = 0.17 + 0.26 * l_norm.powf(1.30);
                let l_factor = if is_blush { 0.86 } else { 1.0 };
                let l_new =
                    (l_norm + (l_ebony - l_norm) * eff.powf(0.88) * l_factor).clamp(0.18, 1.0);

                // Rich melanin chroma: peaks at mid-bronze and stays genuinely chromatic brown at deep ebony.
                let bell = (std::f32::consts::PI * eff).sin();
                let l_chroma_guard = (l_new / 0.42).clamp(0.55, 1.15);
                let melanin_c = (ebony_c * eff.powf(0.75)
                    + (peak_c - ebony_c * 0.70) * bell * 0.65)
                    * l_chroma_guard;
                let blush_keep = if is_blush {
                    c * (1.0 - 0.05 * eff)
                } else {
                    0.0
                };
                let c_new = (c * (1.0 - 0.15 * eff))
                    .max(melanin_c)
                    .max(blush_keep)
                    .clamp(0.0, 0.17);

                // Shortest-angle hue pull toward melanin undertone anchor, preserving blush/lip hue.
                let hue_pull = if is_blush { 0.22 * eff } else { 0.85 * eff };
                let h_new = h + wrap_hue_delta(target_hue, h) * hue_pull;

                let (nr, ng, nb) = oklch_to_srgb(l_new, c_new, h_new);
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
    transform_pixels_with_mask(img, target_kind, mask.as_deref(), params);
}

fn transform_pixels_with_mask(
    img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    mask: Option<&[u8]>,
    params: &ResolvedGlossyParams,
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
                    GlossyTargetKind::GimiLightMap
                    | GlossyTargetKind::SrmiLightMap
                    | GlossyTargetKind::HimiLightMap => {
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
                        if orig_r > 16 || eff_w <= 0.0 {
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
    rgba: &RgbaImage,
    diffuse_rgba: Option<&RgbaImage>,
    resolved: &ResolvedGlossyParams,
) -> (Option<RgbaImage>, Option<ClusterOverrideData>) {
    let load_aux = |rel_opt: Option<String>| -> Option<RgbaImage> {
        let rel = rel_opt?;
        let p = mod_root.join(rel);
        let bak = backup_path_for(&p);
        let src = if bak.is_file() { bak } else { p };
        decode_dds_to_image_bounded(&src, 256)
            .ok()
            .map(|(_, d)| d.to_rgba8())
    };
    let has_clusters = !resolved.selected_cluster_ids.is_empty();
    let aux_nm = has_clusters
        .then(|| load_aux(resolve_paired_normal_map(mod_root, entry_rel)))
        .flatten();
    let aux_metal = has_clusters
        .then(|| load_aux(resolve_paired_metal_map(mod_root, entry_rel)))
        .flatten();
    let aux_trans = load_aux(resolve_paired_transparency_mask(mod_root, entry_rel));
    let cluster_override = has_clusters.then(|| {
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
        (labels, base.width(), base.height())
    });
    (aux_trans, cluster_override)
}

fn build_inverted_cloth_mask(
    skin_mask: Option<&[u8]>,
    total: usize,
    lm_img: &RgbaImage,
    target_kind: GlossyTargetKind,
) -> Vec<u8> {
    let raw = lm_img.as_raw();
    let is_mat = target_kind == GlossyTargetKind::ZzmiMaterialMap;
    (0..total)
        .map(|i| {
            let p = i * 4;
            if is_mat && raw[p] > 16 {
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
    const EYE_TOKENS: &[&str] = &["eye", "iris", "pupil", "eyeball", "cornea", "lash", "brow"];
    EYE_TOKENS.iter().any(|tok| rel_path_lower.contains(tok))
}

fn is_hair_texture_name(rel_path_lower: &str) -> bool {
    if rel_path_lower.contains("face") || is_eye_or_iris_texture_name(rel_path_lower) {
        return false;
    }
    const HAIR_TOKENS: &[&str] = &[
        "hair", "head", "bangs", "ponytail", "twintail", "braid", "ahoge",
    ];
    HAIR_TOKENS.iter().any(|tok| rel_path_lower.contains(tok))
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
/// recolor preserves ornaments, buttons, and jewelry naturally.
fn apply_metallic_protection(
    mask: &mut [u8],
    lm_ref: &RgbaImage,
    target_kind: GlossyTargetKind,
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
    let lm_raw = lm_ref.as_raw();
    for y in 0..dh as usize {
        let ly = (y * lh as usize) / dh as usize;
        for x in 0..dw as usize {
            let lx = (x * lw as usize) / dw as usize;
            let r = lm_raw[(ly * lw as usize + lx) * 4];
            if r >= 225 {
                mask[y * dw as usize + x] = 0;
            } else if r > 160 {
                let keep = (225 - r) as u32 * 255 / 65;
                let idx = y * dw as usize + x;
                mask[idx] = ((mask[idx] as u32 * keep) / 255) as u8;
            }
        }
    }
}

/// Excludes small dominant-brown eye/iris alpha buckets inside `Head`/`Hair` sheets so shared
/// Head atlases don't accidentally dye a character's eyes along with matching brown hair.
fn apply_eye_material_guard(
    mask: &mut [u8],
    lm_ref: &RgbaImage,
    rel_lower: &str,
    target_kind: GlossyTargetKind,
    dw: u32,
    dh: u32,
) {
    if !is_hair_texture_name(rel_lower)
        || !matches!(
            target_kind,
            GlossyTargetKind::GimiLightMap | GlossyTargetKind::SrmiLightMap
        )
    {
        return;
    }
    let (lw, lh) = lm_ref.dimensions();
    let lm_raw = lm_ref.as_raw();
    let total_lm = (lw as usize) * (lh as usize);
    if total_lm == 0 {
        return;
    }
    // Check if an explicit eye/flat-mat bucket (`G <= 24`, low `R`, low `B`) exists as a small
    // minority (<12%) on the Head sheet — typical for embedded iris/pupil/highlight islands.
    let mut flat_count = 0_usize;
    for i in 0..total_lm {
        let p = i * 4;
        if lm_raw[p] <= 32 && lm_raw[p + 1] <= 24 && lm_raw[p + 2] <= 32 && lm_raw[p + 3] > 200 {
            flat_count += 1;
        }
    }
    if flat_count == 0 || flat_count * 100 > total_lm * 12 {
        return;
    }
    for y in 0..dh as usize {
        let ly = (y * lh as usize) / dh as usize;
        for x in 0..dw as usize {
            let lx = (x * lw as usize) / dw as usize;
            let p = (ly * lw as usize + lx) * 4;
            if lm_raw[p] <= 32 && lm_raw[p + 1] <= 24 && lm_raw[p + 2] <= 32 && lm_raw[p + 3] > 200
            {
                mask[y * dw as usize + x] = 0;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_recolor_mask(
    _game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_path_lower: &str,
    lm_ref: &RgbaImage,
    diff_ref: Option<&RgbaImage>,
    skin_mask: Option<&[u8]>,
    target: RecolorTarget,
    custom_seed: Option<&CustomUvSeed>,
) -> Option<Vec<u8>> {
    let (w, h) = lm_ref.dimensions();
    let total = (w as usize) * (h as usize);
    match target {
        RecolorTarget::Off => None,
        RecolorTarget::CustomUv => {
            let pick_base = diff_ref.unwrap_or(lm_ref);
            custom_seed.map(|seed| {
                pick_uv_island_mask(
                    pick_base,
                    diff_ref,
                    target_kind.is_diffuse_only(),
                    seed.u,
                    seed.v,
                    seed.tolerance,
                )
                .0
            })
        }
        RecolorTarget::Hair => {
            if !is_hair_texture_name(rel_path_lower) {
                return None;
            }
            Some(build_inverted_cloth_mask(
                skin_mask,
                total,
                lm_ref,
                target_kind,
            ))
        }
        RecolorTarget::Outfit => {
            // Strictly exclude face, eye, and hair sheets so Outfit recolor never tints skin, eyes, or hair.
            if rel_path_lower.contains("face")
                || is_eye_or_iris_texture_name(rel_path_lower)
                || is_hair_texture_name(rel_path_lower)
            {
                return None;
            }
            Some(build_inverted_cloth_mask(
                skin_mask,
                total,
                lm_ref,
                target_kind,
            ))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_recolor_layers_to_diffuse(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_lower: &str,
    diff_img: &mut RgbaImage,
    lm_ref: &RgbaImage,
    skin_mask_lm: Option<&[u8]>,
    cluster_override: Option<&[u8]>,
    aux_trans: Option<&RgbaImage>,
    resolved: &ResolvedGlossyParams,
) {
    let layers = resolved.effective_recolor_layers();
    if layers.is_empty() {
        return;
    }
    let (dw, dh) = diff_img.dimensions();
    let (lw, lh) = lm_ref.dimensions();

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
            ) {
                let feathered = feather_mask_3x3(&raw_ex, dw as usize, dh as usize);
                for (dst, src) in exclude_shield.iter_mut().zip(feathered.iter()) {
                    *dst = (*dst).max(*src);
                }
                has_exclude = true;
            }
        }
    }

    for layer in layers {
        if layer.target == RecolorTarget::CustomUv && layer.exclude_mode {
            continue;
        }
        let rc_opt = match layer.target {
            RecolorTarget::Off => None,
            RecolorTarget::Hair => resolve_recolor_mask(
                game_type,
                target_kind,
                rel_lower,
                lm_ref,
                Some(diff_img),
                skin_mask_lm,
                RecolorTarget::Hair,
                resolved.custom_uv_seed.as_ref(),
            ),
            RecolorTarget::Outfit => {
                // Always intersect optional cluster selection with the non-skin cloth mask so
                // selecting a skin cluster can never paint skin pixels as outfit.
                let base_cloth = resolve_recolor_mask(
                    game_type,
                    target_kind,
                    rel_lower,
                    lm_ref,
                    Some(diff_img),
                    skin_mask_lm,
                    RecolorTarget::Outfit,
                    resolved.custom_uv_seed.as_ref(),
                );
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
            apply_metallic_protection(&mut rc_mask, lm_ref, target_kind, dw, dh);
        }
        if layer.target == RecolorTarget::Hair {
            apply_eye_material_guard(&mut rc_mask, lm_ref, rel_lower, target_kind, dw, dh);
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
        apply_oklch_recolor(diff_img, &rc_mask, layer);
    }
}

fn should_apply_wet_clothes_on_entry(rel_lower: &str, has_skin_mask: bool) -> bool {
    if is_hair_texture_name(rel_lower) {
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
        if lower.contains("face") || lower.contains("head") || lower.contains("hair") {
            continue;
        }
        let Some(diff_rel) = entry.paired_diffuse_rel_path.as_ref() else {
            continue;
        };
        let lm_path = mod_root.join(&entry.rel_path);
        let lm_bak = backup_path_for(&lm_path);
        let lm_src = if lm_bak.is_file() { lm_bak } else { lm_path };
        let diff_path = mod_root.join(diff_rel);
        let diff_bak = backup_path_for(&diff_path);
        let diff_src = if diff_bak.is_file() {
            diff_bak
        } else {
            diff_path
        };
        let (lm_dec, diff_dec) = match bounded_dim {
            Some(max_dim) => (
                decode_dds_to_image_bounded(&lm_src, max_dim).ok(),
                decode_dds_to_image_bounded(&diff_src, max_dim).ok(),
            ),
            None => (
                decode_dds_to_image(&lm_src).ok(),
                decode_dds_to_image(&diff_src).ok(),
            ),
        };
        let (Some((_, lm_img)), Some((_, diff_img))) = (lm_dec, diff_dec) else {
            continue;
        };
        let lm_rgba = lm_img.to_rgba8();
        let diff_rgba = diff_img.to_rgba8();
        let mask = match scope {
            GlossyScope::AutoSkin => {
                Some(compute_skin_mask(game_type, entry.target_kind, &lm_rgba, Some(&diff_rgba)).0)
            }
            GlossyScope::WholeTexture => None,
        };
        if let Some(ref_l) = compute_skin_mean_oklch_l(&diff_rgba, mask.as_deref()) {
            return Some(ref_l);
        }
    }
    None
}

/// Unified Diffuse-only (FaceDiffuse / BodyDiffuse) FX pipeline shared by Preview and Apply
/// so both paths guarantee identical stage ordering and hair/cloth guards.
fn apply_diffuse_only_fx(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_lower: &str,
    img: &mut RgbaImage,
    resolved: &ResolvedGlossyParams,
    body_ref_l: Option<f32>,
) {
    let mask = match resolved.scope {
        GlossyScope::AutoSkin => Some(compute_skin_mask(game_type, target_kind, img, None).0),
        GlossyScope::WholeTexture => None,
    };
    let (w, h) = img.dimensions();
    let cloth_mask = build_inverted_cloth_mask(
        mask.as_deref(),
        (w as usize) * (h as usize),
        img,
        target_kind,
    );
    apply_diffuse_skin_fx(img, mask.as_deref(), resolved, body_ref_l);
    let ref_img = img.clone();
    if target_kind == GlossyTargetKind::BodyDiffuse {
        if !is_hair_texture_name(rel_lower) {
            apply_outfit_finish_diffuse(
                img,
                &cloth_mask,
                resolved.outfit_finish,
                resolved.stocking_tint_hex.as_deref(),
                resolved.stocking_sheer,
            );
        }
        if should_apply_wet_clothes_on_entry(rel_lower, mask.is_some()) {
            apply_wet_clothes_diffuse(img, &cloth_mask, &resolved.wet_fx);
        }
    }
    apply_recolor_layers_to_diffuse(
        game_type,
        target_kind,
        rel_lower,
        img,
        &ref_img,
        mask.as_deref(),
        None,
        None,
        resolved,
    );
}

/// Unified LightMap FX pipeline shared by Preview and Apply (Glossy + Cloth Finish + Wet).
fn apply_lightmap_fx_stage(
    rgba: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    rel_path: &str,
    rel_lower: &str,
    mask: Option<&[u8]>,
    cloth_mask: &[u8],
    resolved: &ResolvedGlossyParams,
) {
    let is_hair_entry = is_hair_texture_name(rel_lower);
    let entry_params = params_for_entry(resolved, rel_path);
    transform_pixels_with_mask(rgba, target_kind, mask, &entry_params);
    if !is_hair_entry {
        apply_outfit_finish_lightmap(
            rgba,
            target_kind,
            cloth_mask,
            resolved.outfit_finish,
            resolved.stocking_sheer,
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
        let wet_cloth_mask = if should_apply_wet_clothes_on_entry(rel_lower, mask.is_some()) {
            Some(cloth_mask)
        } else {
            None
        };
        apply_wet_lightmap(
            rgba,
            target_kind,
            s_mask_ref,
            wet_cloth_mask,
            &resolved.wet_fx,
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

fn encode_png_data_url(img: &RgbaImage) -> Option<String> {
    let mut png_bytes = Vec::new();
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{encoded}"))
}

fn decode_source_rgba(src: &Path, preview_max_dim: Option<u32>) -> Result<RgbaImage, AppError> {
    let (_, decoded) = match preview_max_dim {
        Some(max_dim) => decode_dds_to_image_bounded(src, max_dim)?,
        None => decode_dds_to_image(src)?,
    };
    Ok(decoded.to_rgba8())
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
) -> Vec<u8> {
    let mut cloth_mask = match cluster_raw {
        Some((labels, cw, ch)) => {
            build_multi_cluster_mask(labels, *cw, *ch, w, h, selected_cluster_ids)
        }
        None => build_inverted_cloth_mask(mask, (w as usize) * (h as usize), ref_img, target_kind),
    };
    if let Some(tm) = aux_trans {
        apply_transparency_protection(&mut cloth_mask, tm, w, h);
    }
    cloth_mask
}

#[allow(clippy::too_many_arguments)]
fn apply_paired_diffuse_stage(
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
    resolved: &ResolvedGlossyParams,
) {
    apply_diffuse_skin_fx(diff_img, diff_mask, resolved, None);
    if !is_hair_entry {
        apply_outfit_finish_diffuse(
            diff_img,
            diff_cloth_mask,
            resolved.outfit_finish,
            resolved.stocking_tint_hex.as_deref(),
            resolved.stocking_sheer,
        );
    }
    if should_apply_wet_clothes_on_entry(rel_lower, diff_mask.is_some()) {
        apply_wet_clothes_diffuse(diff_img, diff_cloth_mask, &resolved.wet_fx);
    }
    apply_recolor_layers_to_diffuse(
        game_type,
        target_kind,
        rel_lower,
        diff_img,
        orig_lm,
        lm_mask,
        lm_cluster_mask,
        aux_trans,
        resolved,
    );
}

#[allow(clippy::too_many_arguments)]
fn encode_and_write_dds(
    mod_root: &Path,
    rel_path: &str,
    target_path: &Path,
    src_path: &Path,
    img: &RgbaImage,
    srgb: bool,
    is_variant_mode: bool,
    generate_mipmaps: bool,
    variant_styled_map: &mut std::collections::BTreeMap<String, String>,
    warnings: &mut Vec<String>,
    label: &str,
) -> Result<(), String> {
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
    write_atomic(&out_path, &bytes)
        .map_err(|e| format!("{label}write failed for {rel_path}: {e}"))?;
    if is_variant_mode {
        variant_styled_map.insert(rel_path.to_string(), variant_dds_filename(rel_path));
    }
    Ok(())
}

fn ensure_backup(
    target_path: &Path,
    bak_path: &Path,
    is_variant_mode: bool,
) -> Result<(), std::io::Error> {
    if !is_variant_mode && !bak_path.is_file() {
        fs::copy(target_path, bak_path)?;
    }
    Ok(())
}

fn is_supported_studio_game(game_type: GameType) -> bool {
    matches!(
        game_type,
        GameType::Gimi | GameType::Srmi | GameType::Zzmi | GameType::Himi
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
    let has_own_face_diffuse = plan.has_own_face_diffuse;
    let selected: BTreeSet<&str> = target_rel_paths.iter().map(String::as_str).collect();
    let resolved = params.resolved(game_type);
    let body_ref_l = resolve_body_ref_l(mod_root, game_type, &plan.entries, &selected, &resolved);
    let mut out = HashMap::new();

    for entry in plan.entries {
        if !selected.contains(entry.rel_path.as_str()) {
            continue;
        }
        let source_path = source_or_backup(&mod_root.join(&entry.rel_path));
        if !source_path.is_file() {
            continue;
        }
        let rel_lower = entry.rel_path.to_ascii_lowercase();

        if entry.target_kind.is_diffuse_only() {
            if !resolved.has_diffuse_fx() {
                continue;
            }
            let Ok(mut face_img) = decode_source_rgba(&source_path, Some(512)) else {
                continue;
            };
            apply_diffuse_only_fx(
                game_type,
                entry.target_kind,
                &rel_lower,
                &mut face_img,
                &resolved,
                body_ref_l,
            );
            if entry.target_kind == GlossyTargetKind::FaceDiffuse {
                for alpha in face_img.as_mut().iter_mut().skip(3).step_by(4) {
                    *alpha = 255;
                }
            }
            if let Some(url) = encode_png_data_url(&face_img) {
                out.insert(entry.rel_path.clone(), url);
            }
            continue;
        }

        let Ok(mut rgba) = decode_source_rgba(&source_path, Some(512)) else {
            continue;
        };
        let (tw, th) = rgba.dimensions();
        let diffuse_rgba = entry.paired_diffuse_rel_path.as_ref().and_then(|rel| {
            let d_rgba =
                decode_source_rgba(&source_or_backup(&mod_root.join(rel)), Some(512)).ok()?;
            Some(if d_rgba.dimensions() == (tw, th) {
                d_rgba
            } else {
                image::imageops::resize(&d_rgba, tw, th, FilterType::Triangle)
            })
        });
        let mask = match resolved.scope {
            GlossyScope::AutoSkin => Some(
                compute_skin_mask(game_type, entry.target_kind, &rgba, diffuse_rgba.as_ref()).0,
            ),
            GlossyScope::WholeTexture => None,
        };
        let (aux_trans, cluster_raw) = load_aux_and_cluster(
            mod_root,
            game_type,
            &entry.rel_path,
            &rel_lower,
            entry.target_kind,
            &rgba,
            diffuse_rgba.as_ref(),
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
        );
        let orig_lm_for_recolor = rgba.clone();
        let is_hair_entry = is_hair_texture_name(&rel_lower);

        if resolved.has_lightmap_fx() {
            apply_lightmap_fx_stage(
                &mut rgba,
                entry.target_kind,
                &entry.rel_path,
                &rel_lower,
                mask.as_deref(),
                &cloth_mask,
                &resolved,
            );
            if let Some(url) = encode_png_data_url(&rgba) {
                out.insert(entry.rel_path.clone(), url);
            }
        }

        if resolved.has_diffuse_fx() {
            if let (Some(diff_rel), Some(mut diff_img)) =
                (entry.paired_diffuse_rel_path, diffuse_rgba)
            {
                apply_paired_diffuse_stage(
                    game_type,
                    entry.target_kind,
                    &rel_lower,
                    is_hair_entry,
                    &mut diff_img,
                    &orig_lm_for_recolor,
                    mask.as_deref(),
                    mask.as_deref(),
                    &cloth_mask,
                    cluster_override.as_deref(),
                    aux_trans.as_ref(),
                    &resolved,
                );
                if let Some(url) = encode_png_data_url(&diff_img) {
                    out.insert(diff_rel, url);
                }
            }
        }

        if resolved.wet_fx.preset != WetPreset::Off && !is_hair_entry {
            if let Some(nm_rel) = resolve_paired_normal_map(mod_root, &entry.rel_path) {
                let nm_src = source_or_backup(&mod_root.join(&nm_rel));
                if let Ok(mut nm_img) = decode_source_rgba(&nm_src, Some(512)) {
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

    if !has_own_face_diffuse && resolved.auto_sync_face && resolved.has_diffuse_fx() {
        if let Some(auto_face) = resolve_auto_face(mod_root, game_type, face_ctx) {
            if let Ok(data_url) =
                preview_auto_face_data_url(game_type, &auto_face, &resolved, body_ref_l)
            {
                out.insert(AUTO_FACE_PREVIEW_KEY.to_string(), data_url);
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
            "Skin & Material Studio currently supports GIMI, SRMI, ZZMI, and HIMI only.".into(),
        ));
    }

    let plan = scan_targets_light(mod_root, game_type);
    let has_own_face_diffuse = plan.has_own_face_diffuse;
    let selected: BTreeSet<&str> = target_rel_paths.iter().map(String::as_str).collect();
    let preferred_own_face_rel = plan
        .entries
        .iter()
        .filter(|e| {
            e.target_kind == super::GlossyTargetKind::FaceDiffuse
                && selected.contains(e.rel_path.as_str())
        })
        .min_by_key(|e| super::expression_face_penalty(&e.rel_path.to_ascii_lowercase()))
        .map(|e| e.rel_path.clone());
    let resolved = params.resolved(game_type);
    let body_ref_l = resolve_body_ref_l(mod_root, game_type, &plan.entries, &selected, &resolved);
    let mut result = GlossyApplyResult::default();
    let mut variant_styled_map = std::collections::BTreeMap::new();
    let is_variant_mode = resolved.variant_mode;
    if !is_variant_mode {
        remove_variant_sidecar(mod_root);
    }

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

        if entry.target_kind.is_diffuse_only() {
            if resolved.has_diffuse_fx() {
                if let Err(e) = ensure_backup(&target_path, &bak_path, is_variant_mode) {
                    result.failed += 1;
                    result
                        .errors
                        .push(format!("Backup failed for {}: {e}", entry.rel_path));
                    continue;
                }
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
                    game_type,
                    entry.target_kind,
                    &rel_lower,
                    &mut face_img,
                    &resolved,
                    body_ref_l,
                );
                if let Err(e) = encode_and_write_dds(
                    mod_root,
                    &entry.rel_path,
                    &target_path,
                    &src_path,
                    &face_img,
                    true,
                    is_variant_mode,
                    resolved.generate_mipmaps,
                    &mut variant_styled_map,
                    &mut result.warnings,
                    "",
                ) {
                    result.failed += 1;
                    result.errors.push(e);
                    continue;
                }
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
        let diffuse_rgba = entry
            .paired_diffuse_rel_path
            .as_ref()
            .and_then(|rel| decode_source_rgba(&source_or_backup(&mod_root.join(rel)), None).ok());
        let mask = match resolved.scope {
            GlossyScope::AutoSkin => Some(
                compute_skin_mask(game_type, entry.target_kind, &rgba, diffuse_rgba.as_ref()).0,
            ),
            GlossyScope::WholeTexture => None,
        };
        let mut did_work = false;
        let (lw, lh) = rgba.dimensions();
        let (aux_trans, cluster_override) = load_aux_and_cluster(
            mod_root,
            game_type,
            &entry.rel_path,
            &rel_lower,
            entry.target_kind,
            &rgba,
            diffuse_rgba.as_ref(),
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
        );
        let orig_lm_for_recolor = rgba.clone();
        let is_hair_entry = is_hair_texture_name(&rel_lower);

        // 1. LightMap / MaterialMap
        if resolved.has_lightmap_fx() {
            if let Err(e) = ensure_backup(&target_path, &bak_path, is_variant_mode) {
                result.failed += 1;
                result
                    .errors
                    .push(format!("Backup failed for {}: {e}", entry.rel_path));
                continue;
            }
            apply_lightmap_fx_stage(
                &mut rgba,
                entry.target_kind,
                &entry.rel_path,
                &rel_lower,
                mask.as_deref(),
                &cloth_mask,
                &resolved,
            );
            if let Err(e) = encode_and_write_dds(
                mod_root,
                &entry.rel_path,
                &target_path,
                &src_path,
                &rgba,
                false,
                is_variant_mode,
                resolved.generate_mipmaps,
                &mut variant_styled_map,
                &mut result.warnings,
                "",
            ) {
                result.failed += 1;
                result.errors.push(e);
                continue;
            }
            did_work = true;
        } else if !is_variant_mode && bak_path.is_file() {
            match fs::rename(&bak_path, &target_path) {
                Ok(()) => did_work = true,
                Err(e) => {
                    result.failed += 1;
                    result
                        .errors
                        .push(format!("Restore failed for {}: {e}", entry.rel_path));
                    continue;
                }
            }
        }

        // 2. Paired Diffuse
        if let Some(diff_rel) = entry.paired_diffuse_rel_path.as_ref() {
            let diff_path = mod_root.join(diff_rel);
            let diff_bak = backup_path_for(&diff_path);
            let diff_src = source_or_backup(&diff_path);
            if resolved.has_diffuse_fx() && diff_path.is_file() {
                if let Err(e) = ensure_backup(&diff_path, &diff_bak, is_variant_mode) {
                    result.warnings.push(format!(
                        "Diffuse backup failed for {diff_rel}: {e} — skipped to protect original."
                    ));
                    if did_work {
                        result.applied += 1;
                    } else {
                        result.skipped += 1;
                    }
                    continue;
                }
                if let Ok(mut diff_img) = decode_source_rgba(&diff_src, None) {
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
                    );
                    let lm_cluster_mask = cluster_override.as_ref().map(|(labels, cw, ch)| {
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
                        &resolved,
                    );
                    match encode_and_write_dds(
                        mod_root,
                        diff_rel,
                        &diff_path,
                        &diff_src,
                        &diff_img,
                        true,
                        is_variant_mode,
                        resolved.generate_mipmaps,
                        &mut variant_styled_map,
                        &mut result.warnings,
                        "Diffuse ",
                    ) {
                        Ok(()) => did_work = true,
                        Err(e) => {
                            let fatal = e.contains("variant path failed");
                            result.warnings.push(e);
                            if fatal {
                                continue;
                            }
                        }
                    }
                }
            } else if !is_variant_mode && !resolved.has_diffuse_fx() && diff_bak.is_file() {
                match fs::rename(&diff_bak, &diff_path) {
                    Ok(()) => did_work = true,
                    Err(e) => {
                        result
                            .warnings
                            .push(format!("Diffuse restore failed for {diff_rel}: {e}"));
                    }
                }
            }
        }

        // 3. Paired NormalMap (wet droplets)
        if let Some(nm_rel) = resolve_paired_normal_map(mod_root, &entry.rel_path) {
            let nm_path = mod_root.join(&nm_rel);
            let nm_bak = backup_path_for(&nm_path);
            let nm_src = source_or_backup(&nm_path);
            if resolved.wet_fx.preset != WetPreset::Off && !is_hair_entry && nm_path.is_file() {
                if let Err(e) = ensure_backup(&nm_path, &nm_bak, is_variant_mode) {
                    result.warnings.push(format!(
                        "NormalMap backup failed for {nm_rel}: {e} — skipped to protect original."
                    ));
                }
                if is_variant_mode || nm_bak.is_file() {
                    match decode_source_rgba(&nm_src, None) {
                        Ok(mut nm_img) => {
                            let (nw, nh) = nm_img.dimensions();
                            let nm_mask = compute_nm_mask(mask.as_deref(), lw, lh, nw, nh);
                            apply_wet_normal_map(&mut nm_img, &nm_mask, &resolved.wet_fx);
                            match encode_and_write_dds(
                                mod_root,
                                &nm_rel,
                                &nm_path,
                                &nm_src,
                                &nm_img,
                                false,
                                is_variant_mode,
                                resolved.generate_mipmaps,
                                &mut variant_styled_map,
                                &mut result.warnings,
                                "NormalMap ",
                            ) {
                                Ok(()) => did_work = true,
                                Err(e) => {
                                    let fatal = e.contains("variant path failed");
                                    result.warnings.push(e);
                                    if fatal {
                                        continue;
                                    }
                                }
                            }
                        }
                        Err(e) => result
                            .warnings
                            .push(format!("NormalMap decode failed for {nm_rel}: {e}")),
                    }
                }
            } else if !is_variant_mode
                && resolved.wet_fx.preset == WetPreset::Off
                && nm_bak.is_file()
            {
                if let Err(e) = fs::rename(&nm_bak, &nm_path) {
                    result
                        .warnings
                        .push(format!("NormalMap restore failed for {nm_rel}: {e}"));
                } else {
                    did_work = true;
                }
            }
        }

        if did_work {
            result.applied += 1;
        } else {
            result.skipped += 1;
        }
    }

    if !has_own_face_diffuse && resolved.auto_sync_face && resolved.has_diffuse_fx() {
        match resolve_auto_face_with_mode(mod_root, game_type, face_ctx, true) {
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
                resolve_auto_face_with_mode(mod_root, game_type, face_ctx, true)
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

    Ok(result)
}

/// Restores all `*.glossy.bak` backups inside `mod_root` back to their original `.dds` files.
pub fn revert_glossy_skin(mod_root: &Path) -> Result<GlossyRevertResult, AppError> {
    let mut result = GlossyRevertResult::default();
    let mut backups = Vec::new();

    for entry in WalkDir::new(mod_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(GLOSSY_BACKUP_SUFFIX) {
            backups.push(path.to_path_buf());
        }
    }

    for bak_path in backups {
        let Some(name) = bak_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(orig_name) = name.strip_suffix(GLOSSY_BACKUP_SUFFIX) else {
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

    if remove_face_sidecar(mod_root) {
        result.restored += 1;
    }
    if remove_variant_sidecar(mod_root) {
        result.restored += 1;
    }

    let meta_path = mod_root.join(GLOSSY_META_FILENAME);
    if meta_path.is_file() {
        if let Err(e) = fs::remove_file(&meta_path) {
            result
                .errors
                .push(format!("Cleanup failed for {GLOSSY_META_FILENAME}: {e}"));
        }
    }

    Ok(result)
}
