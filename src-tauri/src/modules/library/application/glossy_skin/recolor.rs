//! Non-destructive OKLCH Hair & Outfit Accent recoloring preserving original shadows,
//! highlights, and line art (including natural non-flat Black and non-clipped White/Silver).

use super::color_math::oklch_to_srgb;
use super::color_math::srgb_to_oklab;
use image::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RecolorTarget {
    #[default]
    Off,
    Hair,
    Outfit,
    CustomUv,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RecolorPreset {
    #[default]
    Custom,
    Black,
    White,
    Blonde,
    Pink,
    Red,
    Blue,
    Purple,
    Emerald,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct RecolorParams {
    pub target: RecolorTarget,
    pub preset: RecolorPreset,
    /// Hex string `#RRGGBB` used when `preset == Custom` (or preview swatch).
    pub target_hex: String,
    /// Blend strength `0..=100`.
    pub strength: u8,
    /// Optional per-layer UV island seed allowing multiple independent `CustomUv` recolor layers.
    #[serde(default)]
    pub custom_uv_seed: Option<super::CustomUvSeed>,
    /// Keep gold/silver metallic trim (`LightMap.R`) untouched when recoloring Outfit/Hair.
    #[serde(default = "default_true")]
    pub preserve_metallic: bool,
    /// When `true` on `CustomUv`, protects the picked island from all other recolor layers
    /// instead of dyeing it (useful for eyes, white lace, or small accessories).
    #[serde(default)]
    pub exclude_mode: bool,
}

impl Default for RecolorParams {
    fn default() -> Self {
        Self {
            target: RecolorTarget::Off,
            preset: RecolorPreset::Blue,
            target_hex: "#3b82f6".to_string(),
            strength: 85,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        }
    }
}

pub fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return (r, g, b);
        }
    }
    (59, 130, 246)
}

fn preset_target_rgb(preset: RecolorPreset, custom_hex: &str) -> (u8, u8, u8) {
    match preset {
        RecolorPreset::Black => (28, 28, 34),
        RecolorPreset::White => (235, 238, 245),
        RecolorPreset::Blonde => (234, 198, 122),
        RecolorPreset::Pink => (238, 126, 178),
        RecolorPreset::Red => (210, 56, 68),
        RecolorPreset::Blue => (64, 128, 232),
        RecolorPreset::Purple => (148, 86, 224),
        RecolorPreset::Emerald => (56, 176, 128),
        RecolorPreset::Custom => parse_hex_rgb(custom_hex),
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return 0.0;
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Strictly monotonic pivot curve mapping `l = 0 -> 0`, `l = src_p50 -> tgt_l`, `l = 1 -> 1`.
/// Uses a deeper shadow curve for bright targets so light hair (blonde/pink/silver) keeps rich
/// dark root and strand shading instead of looking flat.
#[inline]
fn pivot_lightness_map(l: f32, src_p50: f32, tgt_l: f32) -> f32 {
    let x = l.clamp(0.0, 1.0);
    let piv = src_p50.clamp(0.14, 0.88);
    let dst = tgt_l.clamp(0.16, 0.90);
    let shadow_exp = if dst >= 0.62 { 1.24 } else { 0.96 };
    if x <= piv {
        let t = (x / piv).clamp(0.0, 1.0);
        // Preserve deep roots/under-hair shading when lifting dark bases to bright targets.
        let shaped = t.powf(shadow_exp);
        dst * shaped
    } else {
        let t = ((x - piv) / (1.0 - piv).max(1e-4)).clamp(0.0, 1.0);
        // Smooth shoulder compresses bright highlights so speculars stay rich instead of clipping.
        let shaped = 1.0 - (1.0 - t).powf(1.18);
        dst + (1.0 - dst) * shaped
    }
}

/// Computes `(p10, p50, p90, p50_c)` inside `mask`, ignoring near-black ink/gutter pixels.
fn compute_mask_quantiles(img: &RgbaImage, mask: &[u8]) -> (f32, f32, f32, f32) {
    let (w, h) = img.dimensions();
    let total = (w as usize) * (h as usize);
    let raw = img.as_raw();
    let step = (total / 4096).max(1);
    let mut ls = Vec::with_capacity(4096);
    let mut cs = Vec::with_capacity(4096);
    let mut i = 0_usize;
    while i < total {
        if mask[i] > 128 {
            let p = i * 4;
            let (l, a, b) = srgb_to_oklab(raw[p], raw[p + 1], raw[p + 2]);
            if l >= 0.06 {
                ls.push(l);
                cs.push(a.hypot(b));
            }
        }
        i += step;
    }
    if ls.is_empty() {
        return (0.28, 0.50, 0.72, 0.05);
    }
    ls.sort_by(|a, b| a.total_cmp(b));
    cs.sort_by(|a, b| a.total_cmp(b));
    let n = ls.len();
    (ls[n / 10], ls[n / 2], ls[n * 9 / 10], cs[n / 2])
}

/// Applies OKLab/OKLCH recoloring strictly inside `mask` (`0..=255`), preserving original
/// shading gradients, line art, and alpha verbatim — including dark/black/achromatic bases.
pub fn apply_oklch_recolor(img: &mut RgbaImage, mask: &[u8], params: &RecolorParams) {
    if params.target == RecolorTarget::Off || params.strength == 0 {
        return;
    }
    let (width, height) = img.dimensions();
    let w_usize = width as usize;
    if mask.len() != w_usize * height as usize {
        return;
    }

    let strength = (params.strength.min(100) as f32) / 100.0;
    let (tr, tg, tb) = preset_target_rgb(params.preset, &params.target_hex);
    let (tgt_l, tgt_a, tgt_b) = srgb_to_oklab(tr, tg, tb);
    let tgt_c = tgt_a.hypot(tgt_b);
    let tgt_h = tgt_b.atan2(tgt_a);
    let (src_p10, src_p50, src_p90, src_p50_c) = compute_mask_quantiles(img, mask);

    let is_black = params.preset == RecolorPreset::Black || tgt_l < 0.24;
    let is_white = params.preset == RecolorPreset::White || (tgt_l > 0.88 && tgt_c < 0.04);
    let low_chroma_base = src_p50_c < 0.045;
    let span = (src_p90 - src_p10).max(0.08);
    // Keep narrow/flat dark hair textures (e.g. Amber) from flattening into one tone,
    // especially when lifting toward bright targets (White/Blonde/Pink).
    let micro_contrast_gain = if tgt_l >= 0.65 && src_p90 - src_p10 < 0.22 {
        1.55
    } else if src_p90 - src_p10 < 0.14 {
        1.35
    } else {
        1.0
    };

    let raw = img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let row_off = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let m = mask[row_off + x_idx];
                if m == 0 {
                    continue;
                }
                let eff = (m as f32 / 255.0) * strength;
                let p = x_idx * 4;
                let (l, a, b) = srgb_to_oklab(row[p], row[p + 1], row[p + 2]);
                let c = a.hypot(b);
                let l_norm = l.clamp(0.0, 1.0);

                let (nl, nc, nh) = if is_black {
                    // Rich natural black (retains highlights and strand separation, never flat #000).
                    let target_l = (0.14 + 0.34 * l_norm.powf(1.35)).clamp(0.12, 0.56);
                    let target_c = (c * 0.18).clamp(0.0, 0.028);
                    (
                        l + (target_l - l) * eff,
                        c + (target_c - c) * eff,
                        b.atan2(a),
                    )
                } else if is_white {
                    // Luminous anime white/silver centered at median lightness (0.82) with rich
                    // shadow depth (down to 0.42) and unclipped highlights (up to 0.94), even on
                    // narrow-contrast/flat hair bases where src_p10 ~= src_p50.
                    let rel_dev = ((l_norm - src_p50) / span).clamp(-1.4, 1.0);
                    let line_guard = smoothstep(0.12, 0.22, l_norm);
                    let mapped_l = (0.82 + rel_dev * 0.38).clamp(0.36, 0.94);
                    let target_l = l + (mapped_l - l) * line_guard;
                    let target_c = (c * 0.12).clamp(0.0, 0.02);
                    (
                        l + (target_l - l) * eff,
                        c + (target_c - c) * eff,
                        b.atan2(a),
                    )
                } else {
                    // Pivot lightness lifts dark brown/black bases to true target lightness while
                    // preserving dark line art and preventing specular highlight clipping.
                    let line_guard = smoothstep(0.14, 0.24, l_norm);
                    let pivoted = pivot_lightness_map(l_norm, src_p50, tgt_l);
                    let rel_dev = ((l_norm - src_p50) / span).clamp(-1.5, 1.5);
                    let enhanced_l =
                        (pivoted + rel_dev * 0.045 * (micro_contrast_gain - 1.0)).clamp(0.08, 0.94);
                    let target_l = l + (enhanced_l - l) * line_guard;

                    // Target chroma follows perceived lightness rather than dying on dark/black bases.
                    let hl_fade = 1.0 - smoothstep(0.86, 0.98, target_l) * 0.45;
                    let rel_c = if low_chroma_base {
                        1.0
                    } else {
                        (c / src_p50_c.max(0.03)).clamp(0.55, 1.45)
                    };
                    let l_sat = (0.55 + 0.45 * (target_l / tgt_l.max(0.25)).clamp(0.0, 1.1))
                        .clamp(0.45, 1.05);
                    let target_c = (tgt_c * rel_c * l_sat * hl_fade * line_guard).clamp(0.0, 0.24);

                    // Blend chrominance in Cartesian OKLab (avoids BC7 hue-angle noise on dark/grey hair).
                    let target_a = target_c * tgt_h.cos();
                    let target_b = target_c * tgt_h.sin();
                    let bl_l = l + (target_l - l) * eff;
                    let bl_a = a + (target_a - a) * eff;
                    let bl_b = b + (target_b - b) * eff;
                    (bl_l, bl_a.hypot(bl_b), bl_b.atan2(bl_a))
                };

                let (nr, ng, nb) = oklch_to_srgb(nl, nc, nh);
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
            }
        });
}
