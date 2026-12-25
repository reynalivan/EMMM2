//! Smart Skin v2 mask engine for GIMI, SRMI, HIMI, and ZZMI.
//!
//! Combines 4 pure-Rust signals (no heavy ML dependencies, parallelized with `rayon`):
//! 1. **LightMap Alpha Material-ID bucket** (GIMI/SRMI/HIMI) — separates skin from
//!    skin-colored cloth that shares the same RGB tone.
//! 2. **Smoothness / edge-gradient filter** — rejects high-frequency hair/lace patterns.
//! 3. **Adaptive per-character CIELAB (`ΔE`) calibration** — learns the character's
//!    actual skin tone (pale/porcelain, medium/tan, dark/deep, fantasy).
//! 4. **Connected-component / UV-island voting** — drops tiny speckles and fills
//!    minor interior gaps (shadows, moles, tattoos).

use super::GlossyTargetKind;
use crate::modules::games::api::domain::models::GameType;
use image::{imageops::FilterType, RgbaImage};
use rayon::prelude::*;
use std::collections::VecDeque;

const MIN_SEED_PIXELS: usize = 16;
const ALPHA_BUCKET_TOLERANCE: i32 = 22;
const SMOOTH_GRADIENT_MAX: u32 = 140;
const ISLAND_GRID_MAX_DIM: u32 = 512;

/// Returns `(mask, coverage_pct)` where `mask` has length `width * height`
/// and values in `0..=255` representing skin weight per pixel.
pub fn compute_skin_mask(
    _game_type: GameType,
    target_kind: GlossyTargetKind,
    target_img: &RgbaImage,
    diffuse_img: Option<&RgbaImage>,
) -> (Vec<u8>, f32) {
    let (width, height) = target_img.dimensions();
    let total = (width as usize) * (height as usize);
    if total == 0 {
        return (Vec::new(), 0.0);
    }

    let resized_diffuse;
    let is_diffuse_only = target_kind.is_diffuse_only();
    let diffuse_ref = if is_diffuse_only {
        Some(target_img)
    } else {
        match diffuse_img {
            Some(img) if img.dimensions() == (width, height) => Some(img),
            Some(img) => {
                resized_diffuse = image::imageops::resize(img, width, height, FilterType::Triangle);
                Some(&resized_diffuse)
            }
            None => None,
        }
    };

    let target_raw = target_img.as_raw();
    let diffuse_raw = diffuse_ref.map(RgbaImage::as_raw);
    let w_usize = width as usize;
    let h_usize = height as usize;

    let is_hoyo_lm = matches!(
        target_kind,
        GlossyTargetKind::GimiLightMap
            | GlossyTargetKind::SrmiLightMap
            | GlossyTargetKind::HimiLightMap
    );
    let is_material_map = target_kind == GlossyTargetKind::ZzmiMaterialMap;
    let (g_min, g_max, rb_max) = if target_kind == GlossyTargetKind::GimiLightMap {
        (105_u8, 150_u8, 48_u8)
    } else {
        (90_u8, 165_u8, 64_u8)
    };

    // Pass 1: High-confidence seeds (smooth + color/lightmap match).
    let mut seeds = vec![0_u8; total];
    seeds
        .par_chunks_mut(w_usize)
        .enumerate()
        .for_each(|(y, row)| {
            let base = y * w_usize;
            for (x, out) in row.iter_mut().enumerate() {
                let p = (base + x) * 4;
                let r = target_raw[p];
                let g = target_raw[p + 1];
                let b = target_raw[p + 2];

                if is_hoyo_lm {
                    let lm_skin = (g_min..=g_max).contains(&g) && r <= rb_max && b <= rb_max;
                    if !lm_skin {
                        continue;
                    }
                    let keep = match diffuse_raw {
                        Some(dr) => {
                            let smooth = diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                <= SMOOTH_GRADIENT_MAX;
                            smooth && is_diffuse_skin_tone(dr[p], dr[p + 1], dr[p + 2])
                        }
                        None => true,
                    };
                    if keep {
                        *out = 1;
                    }
                } else if is_diffuse_only {
                    let smooth = diffuse_gradient_at(target_raw, w_usize, h_usize, x, y)
                        <= SMOOTH_GRADIENT_MAX;
                    if smooth && is_diffuse_skin_tone(r, g, b) {
                        *out = 1;
                    }
                } else {
                    if is_material_map && r > 16 {
                        continue;
                    }
                    let keep = match diffuse_raw {
                        Some(dr) => {
                            let smooth = diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                <= SMOOTH_GRADIENT_MAX;
                            smooth && is_diffuse_skin_tone(dr[p], dr[p + 1], dr[p + 2])
                        }
                        None => {
                            let a = target_raw[p + 3];
                            a > 16 && (r > 8 || g > 8 || b > 8)
                        }
                    };
                    if keep {
                        *out = 1;
                    }
                }
            }
        });

    // Compute dominant LightMap Alpha Material-ID bucket (GIMI/SRMI/HIMI) so skin-colored
    // cloth with a different Material ID is rejected consistently.
    let mut alpha_hist = [0_usize; 16];
    let mut seed_count = 0_usize;
    for (idx, &is_seed) in seeds.iter().enumerate() {
        if is_seed == 0 {
            continue;
        }
        seed_count += 1;
        let a = target_raw[idx * 4 + 3];
        alpha_hist[(a / 16) as usize] += 1;
    }

    let dominant_alpha: Option<u8> = if is_hoyo_lm && seed_count >= MIN_SEED_PIXELS {
        alpha_hist
            .iter()
            .enumerate()
            .max_by_key(|(_, &c)| c)
            .map(|(bucket, _)| (bucket as u8 * 16).saturating_add(8))
    } else {
        None
    };

    let alpha_matches = |alpha_val: u8| -> bool {
        match dominant_alpha {
            Some(dom) => (alpha_val as i32 - dom as i32).abs() <= ALPHA_BUCKET_TOLERANCE,
            None => true,
        }
    };

    // Compute adaptive per-character CIELAB skin centroid from surviving seeds.
    let mean_lab: Option<(f32, f32, f32)> = if let Some(dr) = diffuse_raw {
        let mut sum_l = 0.0_f64;
        let mut sum_a = 0.0_f64;
        let mut sum_b = 0.0_f64;
        let mut lab_count = 0_usize;
        for (idx, &is_seed) in seeds.iter().enumerate() {
            if is_seed == 0 {
                continue;
            }
            if !alpha_matches(target_raw[idx * 4 + 3]) {
                continue;
            }
            let p = idx * 4;
            let (l, a, b) = rgb_to_lab(dr[p], dr[p + 1], dr[p + 2]);
            sum_l += l as f64;
            sum_a += a as f64;
            sum_b += b as f64;
            lab_count += 1;
        }
        if lab_count >= MIN_SEED_PIXELS {
            Some((
                (sum_l / lab_count as f64) as f32,
                (sum_a / lab_count as f64) as f32,
                (sum_b / lab_count as f64) as f32,
            ))
        } else {
            None
        }
    } else {
        None
    };

    // Pass 2: Candidate expansion gated by dominant Alpha bucket & adaptive CIELAB.
    // On GIMI LightMaps, permanent AO-shadowed skin (neck under chin, collarbone, under-bust)
    // is encoded as G=0..89, R<=24, B<=24 with the exact same skin Material-ID alpha and diffuse tone.
    let (exp_g_min, exp_g_max, exp_rb_max) = if target_kind == GlossyTargetKind::GimiLightMap {
        (90_u8, 158_u8, 60_u8)
    } else {
        (g_min, g_max, rb_max)
    };
    let mut candidates = vec![0_u8; total];
    let mut ao_vote_seeds = vec![0_u8; total];
    candidates
        .par_chunks_mut(w_usize)
        .zip(ao_vote_seeds.par_chunks_mut(w_usize))
        .enumerate()
        .for_each(|(y, (row, ao_seed_row))| {
            let base = y * w_usize;
            for (x, out) in row.iter_mut().enumerate() {
                let p = (base + x) * 4;
                let r = target_raw[p];
                let g = target_raw[p + 1];
                let b = target_raw[p + 2];
                let a = target_raw[p + 3];

                if is_hoyo_lm {
                    if !alpha_matches(a) {
                        continue;
                    }
                    let lm_lit_skin =
                        (exp_g_min..=exp_g_max).contains(&g) && r <= exp_rb_max && b <= exp_rb_max;
                    let lm_ao_skin = target_kind == GlossyTargetKind::GimiLightMap
                        && g < exp_g_min
                        && r <= 24
                        && b <= 24;
                    if !lm_lit_skin && !lm_ao_skin {
                        continue;
                    }
                    let (keep, promote_seed) = match diffuse_raw {
                        Some(dr) => {
                            let d_r = dr[p];
                            let d_g = dr[p + 1];
                            let d_b = dr[p + 2];
                            if is_obviously_non_skin_cloth(d_r, d_g, d_b) {
                                (false, false)
                            } else if lm_ao_skin {
                                // Strict CIELAB match required for G=0..89 AO skin so dark cloth never leaks.
                                match mean_lab {
                                    Some(ml) => {
                                        let lab = rgb_to_lab(d_r, d_g, d_b);
                                        let chroma_d = (lab.1 - ml.1).hypot(lab.2 - ml.2);
                                        let lum_d = (lab.0 - ml.0).abs();
                                        let strong = is_diffuse_skin_tone(d_r, d_g, d_b)
                                            && chroma_d <= 12.0
                                            && lum_d <= 26.0;
                                        let tight = chroma_d <= 10.0
                                            && lum_d <= 18.0
                                            && diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                                <= SMOOTH_GRADIENT_MAX;
                                        (strong || tight, tight)
                                    }
                                    None => (false, false),
                                }
                            } else if is_diffuse_skin_tone(d_r, d_g, d_b) {
                                (true, false)
                            } else if let Some(ml) = mean_lab {
                                (is_adaptive_lab_match(rgb_to_lab(d_r, d_g, d_b), ml), false)
                            } else {
                                ((118..=138).contains(&g) && r <= 20 && b <= 20, false)
                            }
                        }
                        None => (lm_lit_skin, false),
                    };
                    if keep {
                        *out = 255;
                        if promote_seed {
                            ao_seed_row[x] = 1;
                        }
                    }
                } else if is_diffuse_only {
                    let keep = !is_obviously_non_skin_cloth(r, g, b)
                        && (is_diffuse_skin_tone(r, g, b)
                            || mean_lab
                                .map(|ml| is_adaptive_lab_match(rgb_to_lab(r, g, b), ml))
                                .unwrap_or(false));
                    if keep {
                        *out = 255;
                    }
                } else {
                    if is_material_map && r > 16 {
                        continue;
                    }
                    let keep = match diffuse_raw {
                        Some(dr) => {
                            let d_r = dr[p];
                            let d_g = dr[p + 1];
                            let d_b = dr[p + 2];
                            if is_obviously_non_skin_cloth(d_r, d_g, d_b) {
                                false
                            } else if is_diffuse_skin_tone(d_r, d_g, d_b) {
                                true
                            } else if let Some(ml) = mean_lab {
                                is_adaptive_lab_match(rgb_to_lab(d_r, d_g, d_b), ml)
                            } else {
                                false
                            }
                        }
                        None => a > 16 && (r > 8 || g > 8 || b > 8),
                    };
                    if keep {
                        *out = 255;
                    }
                }
            }
        });

    // Merge verified AO-skin seeds strictly for island voting (never affects alpha_hist or mean_lab).
    if target_kind == GlossyTargetKind::GimiLightMap {
        for (dst, &ao) in seeds.iter_mut().zip(ao_vote_seeds.iter()) {
            if ao > 0 {
                *dst = 1;
            }
        }
    }

    // Pass 3: Connected-component / UV-island voting on bounded grid.
    let voted = vote_uv_islands(&candidates, &seeds, w_usize, h_usize);

    // Pass 4: 3x3 majority close + 1px box feather for clean anti-aliased boundaries.
    let cleaned = smooth_and_feather(&voted, w_usize, h_usize);
    let active_weight: f64 = cleaned.par_iter().map(|&v| v as f64 / 255.0).sum();
    let coverage_pct = ((active_weight / total as f64) * 100.0) as f32;
    (cleaned, coverage_pct)
}

/// Fast 4-neighbor RGB gradient magnitude to reject high-frequency hair/lace textures.
#[inline]
pub(crate) fn diffuse_gradient_at(
    raw: &[u8],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
) -> u32 {
    if width < 3 || height < 3 {
        return 0;
    }
    let lx = x.saturating_sub(1);
    let rx = (x + 1).min(width - 1);
    let uy = y.saturating_sub(1);
    let dy = (y + 1).min(height - 1);

    let lp = (y * width + lx) * 4;
    let rp = (y * width + rx) * 4;
    let up = (uy * width + x) * 4;
    let dp = (dy * width + x) * 4;

    let gx = (raw[rp] as i32 - raw[lp] as i32).unsigned_abs()
        + (raw[rp + 1] as i32 - raw[lp + 1] as i32).unsigned_abs()
        + (raw[rp + 2] as i32 - raw[lp + 2] as i32).unsigned_abs();
    let gy = (raw[dp] as i32 - raw[up] as i32).unsigned_abs()
        + (raw[dp + 1] as i32 - raw[up + 1] as i32).unsigned_abs()
        + (raw[dp + 2] as i32 - raw[up + 2] as i32).unsigned_abs();
    gx + gy
}

/// Pure-Rust sRGB -> CIELAB (D65) conversion.
#[inline]
fn srgb_to_linear(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn lab_f(t: f32) -> f32 {
    if t > 0.008856 {
        t.cbrt()
    } else {
        7.787 * t + 16.0 / 116.0
    }
}

#[inline]
#[allow(clippy::excessive_precision)]
pub(crate) fn rgb_to_lab(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let lr = srgb_to_linear(r);
    let lg = srgb_to_linear(g);
    let lb = srgb_to_linear(b);

    let x = (0.4124564 * lr + 0.3575761 * lg + 0.1804375 * lb) / 0.95047;
    let y = 0.2126729 * lr + 0.7151522 * lg + 0.0721750 * lb;
    let z = (0.0193339 * lr + 0.1191920 * lg + 0.9503041 * lb) / 1.08883;

    let fx = lab_f(x);
    let fy = lab_f(y);
    let fz = lab_f(z);

    let l = 116.0 * fy - 16.0;
    let a = 500.0 * (fx - fy);
    let b = 200.0 * (fy - fz);
    (l, a, b)
}

#[inline]
fn is_adaptive_lab_match(lab: (f32, f32, f32), mean_lab: (f32, f32, f32)) -> bool {
    let chroma_dist = (lab.1 - mean_lab.1).hypot(lab.2 - mean_lab.2);
    let lum_diff = (lab.0 - mean_lab.0).abs();
    chroma_dist <= 18.0 && lum_diff <= 42.0
}

/// Multi-tone skin detector covering medium/tan, dark/deep, and very pale/porcelain
/// anime skin while rejecting neutral pure white and pitch black.
pub(crate) fn is_diffuse_skin_tone(r: u8, g: u8, b: u8) -> bool {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;

    let y = 0.299 * rf + 0.587 * gf + 0.114 * bf;
    let cb = 128.0 - 0.168736 * rf - 0.331264 * gf + 0.5 * bf;
    let cr = 128.0 + 0.5 * rf - 0.418688 * gf - 0.081312 * bf;

    // 1. Medium / tan / warm skin (classical YCbCr)
    if (60.0..=250.0).contains(&y) && (74.0..=134.0).contains(&cb) && (129.0..=180.0).contains(&cr)
    {
        return true;
    }

    // 2. Dark / deep skin (lower luminance with warm R >= G / R >= B balance)
    if (28.0..=115.0).contains(&y)
        && (72.0..=132.0).contains(&cb)
        && (128.0..=178.0).contains(&cr)
        && r >= g
        && r >= b
        && r.saturating_sub(b) >= 6
    {
        return true;
    }

    // 3. Very pale / porcelain anime skin (rejects pure neutral white fabric)
    let is_pure_white = r >= 244 && g >= 244 && b >= 244 && r.saturating_sub(b) <= 3;
    if !is_pure_white
        && r >= 195
        && g >= 175
        && b >= 165
        && r >= g
        && (r as i32 - b as i32) >= 2
        && (r as i32 - g as i32) <= 38
        && (g as i32 - b as i32).abs() <= 24
    {
        return true;
    }

    // Warm anime fallback
    r >= g && g >= b && r.saturating_sub(b) >= 10 && r >= 120
}

/// Filters out pitch-black, pure neutral white, and saturated green/blue cloth.
pub(crate) fn is_obviously_non_skin_cloth(r: u8, g: u8, b: u8) -> bool {
    if r < 22 && g < 22 && b < 22 {
        return true;
    }
    if r >= 245 && g >= 245 && b >= 245 && r.saturating_sub(b) <= 2 {
        return true;
    }
    let strong_green = g > r.saturating_add(22) && g > b.saturating_add(18);
    let strong_blue = b > r.saturating_add(22) && b > g.saturating_add(14);
    strong_green || strong_blue
}

/// 4-connected BFS island voting on a bounded grid (<= 512px) to reject isolated
/// speckles and preserve coherent UV islands.
fn vote_uv_islands(candidates: &[u8], seeds: &[u8], width: usize, height: usize) -> Vec<u8> {
    let total = width * height;
    if total < 16 {
        return candidates.to_vec();
    }

    let max_dim = width.max(height) as u32;
    let step = if max_dim > ISLAND_GRID_MAX_DIM {
        max_dim.div_ceil(ISLAND_GRID_MAX_DIM) as usize
    } else {
        1
    };
    let gw = width.div_ceil(step);
    let gh = height.div_ceil(step);
    let gtotal = gw * gh;

    let mut g_cand = vec![0_u8; gtotal];
    let mut g_seed = vec![0_u8; gtotal];
    for gy in 0..gh {
        let sy = (gy * step).min(height - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(width - 1);
            let idx = sy * width + sx;
            g_cand[gy * gw + gx] = u8::from(candidates[idx] >= 128);
            g_seed[gy * gw + gx] = u8::from(seeds[idx] > 0);
        }
    }

    let min_area = (gtotal / 4_500).max(4);
    let mut visited = vec![false; gtotal];
    let mut g_keep = vec![false; gtotal];
    let mut queue = VecDeque::new();
    let mut component = Vec::new();

    for start in 0..gtotal {
        if g_cand[start] == 0 || visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        component.clear();
        queue.push_back(start);

        let mut seed_hits = 0_usize;
        while let Some(cur) = queue.pop_front() {
            component.push(cur);
            if g_seed[cur] > 0 {
                seed_hits += 1;
            }
            let cx = cur % gw;
            let cy = cur / gw;
            let neighbors = [
                (cx > 0).then(|| cur - 1),
                (cx + 1 < gw).then(|| cur + 1),
                (cy > 0).then(|| cur - gw),
                (cy + 1 < gh).then(|| cur + gw),
            ];
            for n in neighbors.into_iter().flatten() {
                if g_cand[n] > 0 && !visited[n] {
                    visited[n] = true;
                    queue.push_back(n);
                }
            }
        }

        let area = component.len();
        let ratio = seed_hits as f32 / area as f32;
        let keep_regular =
            area >= min_area && (ratio >= 0.35 || (area >= min_area * 4 && ratio >= 0.25));
        let keep_small_neck_strip = area >= 10 && ratio >= 0.50;
        if keep_regular || keep_small_neck_strip {
            for idx in &component {
                g_keep[*idx] = true;
            }
        }
    }

    let mut out = vec![0_u8; total];
    out.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let gy = (y / step).min(gh - 1);
        let base = y * width;
        for (x, dst) in row.iter_mut().enumerate() {
            if candidates[base + x] < 128 {
                continue;
            }
            let gx = (x / step).min(gw - 1);
            if g_keep[gy * gw + gx] {
                *dst = 255;
            }
        }
    });
    out
}

/// Parallel 3x3 majority close followed by a 1px box feather to prevent jagged edges.
fn smooth_and_feather(binary: &[u8], width: usize, height: usize) -> Vec<u8> {
    if width < 3 || height < 3 {
        return binary.to_vec();
    }

    let mut closed = binary.to_vec();
    closed
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            if y == 0 || y == height - 1 {
                return;
            }
            for (x, out) in row.iter_mut().enumerate().take(width - 1).skip(1) {
                let mut hits = 0_u8;
                for dy in -1_isize..=1 {
                    let nr = ((y as isize + dy) as usize) * width;
                    for dx in -1_isize..=1 {
                        let nx = (x as isize + dx) as usize;
                        if binary[nr + nx] >= 128 {
                            hits += 1;
                        }
                    }
                }
                *out = if hits >= 5 { 255 } else { 0 };
            }
        });

    let mut feathered = closed.clone();
    feathered
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            if y == 0 || y == height - 1 {
                return;
            }
            for (x, out) in row.iter_mut().enumerate().take(width - 1).skip(1) {
                let mut sum = 0_u16;
                for dy in -1_isize..=1 {
                    let nr = ((y as isize + dy) as usize) * width;
                    for dx in -1_isize..=1 {
                        let nx = (x as isize + dx) as usize;
                        sum += closed[nr + nx] as u16;
                    }
                }
                *out = (sum / 9) as u8;
            }
        });

    feathered
}
