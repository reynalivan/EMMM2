//! Procedural water/sweat droplets and wet-clothes darkening/sheen effects.
//! Operates cleanly on LightMap (BC7 Linear), Diffuse (BC7 sRGB), and optional NormalMap.

use super::color_math::{cell_hash_3d, oklch_to_srgb, srgb_to_oklab};
use super::GlossyTargetKind;
use image::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum WetPreset {
    #[default]
    Off,
    LightMist,
    Sweaty,
    Soaked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct WetFxParams {
    pub preset: WetPreset,
    /// Droplet density `0..=100`.
    pub density: u8,
    /// Vertical sweat streak length `0..=100`.
    pub streak: u8,
    /// Also darken & add subtle sheen to non-skin clothes.
    #[serde(default)]
    pub wet_clothes: bool,
    /// Conservative sheer damp blend on wet clothes (`0..=30`).
    #[serde(default)]
    pub sheer_damp: u8,
}

impl Default for WetFxParams {
    fn default() -> Self {
        Self {
            preset: WetPreset::Off,
            density: 0,
            streak: 0,
            wet_clothes: false,
            sheer_damp: 0,
        }
    }
}

impl WetFxParams {
    pub fn resolved(&self) -> (u8, u8, bool, u8) {
        let (d, s) = match self.preset {
            WetPreset::Off => (0, 0),
            WetPreset::LightMist => (
                if self.density > 0 { self.density } else { 30 },
                if self.streak > 0 { self.streak } else { 15 },
            ),
            WetPreset::Sweaty => (
                if self.density > 0 { self.density } else { 62 },
                if self.streak > 0 { self.streak } else { 45 },
            ),
            WetPreset::Soaked => (
                if self.density > 0 { self.density } else { 90 },
                if self.streak > 0 { self.streak } else { 75 },
            ),
        };
        (
            d.min(100),
            s.min(100),
            self.wet_clothes && self.preset != WetPreset::Off,
            self.sheer_damp.min(30),
        )
    }
}

#[inline]
fn cell_hash(cx: u32, cy: u32, salt: u32) -> u32 {
    cell_hash_3d(cx, cy, salt)
}

/// Evaluates spherical water droplet height (`0.0..=1.0`) with optional vertical sweat tail.
#[inline]
fn droplet_height(x: u32, y: u32, cell: u32, density_prob: f32, streak_len: f32) -> f32 {
    let cx = x / cell;
    let cy = y / cell;
    let mut max_h = 0.0_f32;
    let cell_f = cell as f32;

    for dy in -1_i32..=1 {
        for dx in -1_i32..=1 {
            let ncx = (cx as i32 + dx).max(0) as u32;
            let ncy = (cy as i32 + dy).max(0) as u32;
            let h0 = cell_hash(ncx, ncy, 1);
            let prob = (h0 & 0xFFFF) as f32 / 65535.0;
            if prob > density_prob {
                continue;
            }
            let ox = ((cell_hash(ncx, ncy, 2) & 0xFFFF) as f32 / 65535.0) * 0.7 + 0.15;
            let oy = ((cell_hash(ncx, ncy, 3) & 0xFFFF) as f32 / 65535.0) * 0.7 + 0.15;
            let radius =
                (((cell_hash(ncx, ncy, 4) & 0xFFFF) as f32 / 65535.0) * 0.10 + 0.09) * cell_f;

            let drop_x = (ncx as f32 + ox) * cell_f;
            let drop_y = (ncy as f32 + oy) * cell_f;
            let rx = x as f32 - drop_x;
            let ry = y as f32 - drop_y;
            let d = (rx * rx + ry * ry).sqrt();
            if d < radius {
                let norm = 1.0 - (d / radius).powi(2);
                max_h = max_h.max(norm.sqrt());
            } else if streak_len > 0.0 && ry < 0.0 && ry > -radius * (1.0 + streak_len * 3.5) {
                let t = (-ry) / (radius * (1.0 + streak_len * 3.5));
                let tail_w = radius * 0.38 * (1.0 - t * 0.8);
                if rx.abs() < tail_w {
                    let tx = 1.0 - (rx / tail_w).powi(2);
                    let tail_h = (tx.max(0.0).sqrt()) * (1.0 - t) * 0.6;
                    max_h = max_h.max(tail_h);
                }
            }
        }
    }
    max_h
}

/// Applies localized droplet specular boost on LightMap / MaterialMap (BC7 Linear)
/// and optional damp sheen on clothes.
pub fn apply_wet_lightmap(
    lm_img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    skin_mask: &[u8],
    cloth_mask: Option<&[u8]>,
    params: &WetFxParams,
) {
    apply_wet_lightmap_with_cutout(lm_img, target_kind, skin_mask, cloth_mask, params, true);
}

/// Extended wet LightMap transform respecting `ModProfile::channel_map.zzmi_mat_r_is_cutout`.
pub fn apply_wet_lightmap_with_cutout(
    lm_img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    skin_mask: &[u8],
    cloth_mask: Option<&[u8]>,
    params: &WetFxParams,
    zzmi_mat_r_is_cutout: bool,
) {
    let (density, streak, wet_clothes, _) = params.resolved();
    if density == 0 || target_kind.is_diffuse_only() {
        return;
    }
    let (w, h) = lm_img.dimensions();
    let w_usize = w as usize;
    let cell = (w.max(h) / 36).clamp(10, 64);
    let density_prob = (density as f32 / 100.0) * 0.72;
    let streak_len = streak as f32 / 100.0;

    let raw = lm_img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let y = y_idx as u32;
            let row_off = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let idx = row_off + x_idx;
                let s_w = skin_mask[idx] as f32 / 255.0;
                let c_w = if wet_clothes {
                    cloth_mask.map(|m| m[idx] as f32 / 255.0).unwrap_or(0.0)
                } else {
                    0.0
                };
                if s_w <= 0.0 && c_w <= 0.0 {
                    continue;
                }
                let p = x_idx * 4;
                let drop = droplet_height(x_idx as u32, y, cell, density_prob, streak_len);

                let skin_boost = if s_w > 0.0 && drop > 0.02 {
                    s_w * drop
                } else {
                    0.0
                };
                let cloth_damp = if c_w > 0.0 {
                    c_w * (0.42 + 0.58 * drop)
                } else {
                    0.0
                };
                if skin_boost <= 0.0 && cloth_damp <= 0.0 {
                    continue;
                }

                match target_kind {
                    GlossyTargetKind::GimiLightMap | GlossyTargetKind::HimiLightMap => {
                        let r_cur = row[p] as f32;
                        let b_cur = row[p + 2] as f32;
                        let r_skin = r_cur + (225.0 - r_cur) * skin_boost * 0.85;
                        let b_skin = b_cur + (195.0 - b_cur) * skin_boost * 0.9;
                        let r_cloth = r_cur + (165.0 - r_cur) * cloth_damp * 0.65;
                        let b_cloth = b_cur + (125.0 - b_cur) * cloth_damp * 0.65;
                        row[p] = r_skin.max(r_cloth).round().clamp(0.0, 225.0) as u8;
                        row[p + 2] = b_skin.max(b_cloth).round().clamp(0.0, 255.0) as u8;
                    }
                    GlossyTargetKind::SrmiLightMap => {
                        // Preserve HSR LightMap.R (Ambient Occlusion); boost B (specular) & subtle G.
                        let g_cur = row[p + 1] as f32;
                        let b_cur = row[p + 2] as f32;
                        let g_wet = g_cur + (180.0 - g_cur) * skin_boost.max(cloth_damp) * 0.45;
                        let b_skin = b_cur + (215.0 - b_cur) * skin_boost * 0.9;
                        let b_cloth = b_cur + (150.0 - b_cur) * cloth_damp * 0.65;
                        row[p + 1] = g_wet.round().clamp(0.0, 220.0) as u8;
                        row[p + 2] = b_skin.max(b_cloth).round().clamp(0.0, 255.0) as u8;
                    }
                    GlossyTargetKind::ZzmiLightMap | GlossyTargetKind::ZzmiMaterialMap => {
                        if target_kind == GlossyTargetKind::ZzmiMaterialMap
                            && zzmi_mat_r_is_cutout
                            && row[p] > 16
                        {
                            continue;
                        }
                        let b_cur = row[p + 2] as f32;
                        let b_skin = b_cur + (248.0 - b_cur) * skin_boost * 0.9;
                        let b_cloth = b_cur + (190.0 - b_cur) * cloth_damp * 0.6;
                        row[p + 2] = b_skin.max(b_cloth).round().clamp(0.0, 255.0) as u8;
                    }
                    _ => {}
                }
            }
        });
}

/// Applies physically inspired wet-fabric darkening & chroma boost (and optional sheer damp blend)
/// strictly on `cloth_mask` inside Diffuse (BC7 sRGB).
pub fn apply_wet_clothes_diffuse(
    diff_img: &mut RgbaImage,
    cloth_mask: &[u8],
    params: &WetFxParams,
) {
    let (density, _, wet_clothes, sheer_damp) = params.resolved();
    if !wet_clothes || density == 0 {
        return;
    }
    let (w, h) = diff_img.dimensions();
    let w_usize = w as usize;
    if cloth_mask.len() != w_usize * h as usize {
        return;
    }
    let strength = (density as f32 / 100.0).clamp(0.1, 1.0);
    let sheer = sheer_damp as f32 / 100.0;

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
                let eff = (m as f32 / 255.0) * strength;
                let p = x_idx * 4;
                let (l, mut a, mut b_ok) = srgb_to_oklab(row[p], row[p + 1], row[p + 2]);
                // Wet fabric appears ~12-22% darker and slightly more saturated.
                let mut nl = (l * (1.0 - 0.22 * eff)).clamp(0.05, 0.98);
                let chroma_boost = 1.0 + 0.14 * eff;
                a *= chroma_boost;
                b_ok *= chroma_boost;
                // Optional subtle sheer warm-skin bleed on light damp cloth in Cartesian OKLab
                // (never wraps cool blue/violet hues through neon green!).
                if sheer > 0.0 && l > 0.55 {
                    let s_eff = sheer * eff;
                    let skin_a = 0.048 * 0.72_f32.cos();
                    let skin_b = 0.048 * 0.72_f32.sin();
                    nl = nl * (1.0 - s_eff) + 0.72 * s_eff;
                    a = a * (1.0 - s_eff) + skin_a * s_eff;
                    b_ok = b_ok * (1.0 - s_eff) + skin_b * s_eff;
                }
                let nc = a.hypot(b_ok).clamp(0.0, 0.22);
                let nh = b_ok.atan2(a);
                let (nr, ng, nb) = oklch_to_srgb(nl, nc, nh);
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
            }
        });
}

/// Perturbs tangent-space NormalMap RGB channels with droplet slope derivatives while
/// keeping alpha untouched.
pub fn apply_wet_normal_map(normal_img: &mut RgbaImage, skin_mask: &[u8], params: &WetFxParams) {
    let (density, streak, _, _) = params.resolved();
    if density == 0 {
        return;
    }
    let (w, h) = normal_img.dimensions();
    let w_usize = w as usize;
    if skin_mask.len() != w_usize * h as usize {
        return;
    }
    let cell = (w.max(h) / 36).clamp(10, 64);
    let density_prob = (density as f32 / 100.0) * 0.72;
    let streak_len = streak as f32 / 100.0;

    let raw = normal_img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let y = y_idx as u32;
            let row_off = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let m = skin_mask[row_off + x_idx];
                if m == 0 {
                    continue;
                }
                let x = x_idx as u32;
                let hc = droplet_height(x, y, cell, density_prob, streak_len);
                if hc <= 0.01 {
                    continue;
                }
                let hx = droplet_height(x.saturating_add(1), y, cell, density_prob, streak_len);
                let hy = droplet_height(x, y.saturating_add(1), cell, density_prob, streak_len);
                let w_f = m as f32 / 255.0;
                let dx = (hc - hx) * 1.4 * w_f;
                let dy = (hc - hy) * 1.4 * w_f;

                let p = x_idx * 4;
                let orig_nx = (row[p] as f32 / 127.5) - 1.0;
                let orig_ny = (row[p + 1] as f32 / 127.5) - 1.0;
                // Reconstruct Z for 2-channel BC5 XY normal maps (where decoded B is 0) instead of
                // clamping to 0.05 and tilting the entire normal map sideways into black shading!
                let orig_nz = if row[p + 2] < 32 {
                    (1.0 - orig_nx * orig_nx - orig_ny * orig_ny)
                        .max(0.05)
                        .sqrt()
                } else {
                    ((row[p + 2] as f32 / 127.5) - 1.0).max(0.05)
                };
                let mut nx = orig_nx + dx;
                let mut ny = orig_ny + dy;
                let mut nz = orig_nz;
                let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-4);
                nx /= len;
                ny /= len;
                nz /= len;

                row[p] = ((nx * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                row[p + 1] = ((ny * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                row[p + 2] = ((nz * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                // Preserve alpha channel verbatim.
            }
        });
}

/// Adds subtle procedural water-droplet micro-specular glints directly on diffuse-only
/// textures (e.g. EFMI sRGB albedos without HoYoverse LightMaps) so Wet Skin is visibly
/// dewy/sweaty across every supported game.
pub fn apply_wet_skin_diffuse_glints(
    diff_img: &mut RgbaImage,
    skin_mask: &[u8],
    params: &WetFxParams,
) {
    let (density, streak, _, _) = params.resolved();
    if density == 0 {
        return;
    }
    let (w, h) = diff_img.dimensions();
    let w_usize = w as usize;
    if skin_mask.len() != w_usize * h as usize {
        return;
    }
    let cell = (w.max(h) / 36).clamp(10, 64);
    let density_prob = (density as f32 / 100.0) * 0.72;
    let streak_len = streak as f32 / 100.0;
    let strength = (density as f32 / 100.0).clamp(0.15, 1.0);

    let raw = diff_img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let y = y_idx as u32;
            let row_off = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let m = skin_mask[row_off + x_idx];
                if m == 0 {
                    continue;
                }
                let x = x_idx as u32;
                let hc = droplet_height(x, y, cell, density_prob, streak_len);
                if hc <= 0.08 {
                    continue;
                }
                let hy = droplet_height(x, y.saturating_add(1), cell, density_prob, streak_len);
                let w_f = (m as f32 / 255.0) * strength;
                // Top-lit droplet glint highlight + tiny bottom contact shadow, tuned to stay
                // crisply visible on Diffuse-only EFMI & dark-tanned skin without washing out tone.
                let slope_y = (hc - hy).clamp(-0.6, 0.6);
                let glint = (hc.powf(2.1) * 0.19 + (-slope_y).max(0.0) * 0.15) * w_f;
                let rim_dark = slope_y.max(0.0) * 0.055 * w_f;
                let p = x_idx * 4;
                let (l, a, b_ok) = srgb_to_oklab(row[p], row[p + 1], row[p + 2]);
                let nl = (l + glint - rim_dark).clamp(0.08, 0.98);
                let c_keep = if l < 0.60 {
                    (1.0 - glint * 0.75).max(0.72)
                } else {
                    (1.0 - glint * 1.25).max(0.58)
                };
                let nc = (a.hypot(b_ok) * c_keep).clamp(0.0, 0.20);
                let (nr, ng, nb) = oklch_to_srgb(nl, nc, b_ok.atan2(a));
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
            }
        });
}
