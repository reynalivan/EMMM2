//! Zero-MB local Smart Material Detection v2 using discrete LightMap Alpha Material-ID
//! stratification, pure-Rust K-Means++ over `(OKLab + LightMap RGB + NormalMap roughness +
//! Gradient)`, MetalMap/TransparencyMask signals, UV-gutter filtering, and 3×3 majority voting.

use super::color_math::{resize_mask_if_needed, srgb_to_oklab};
use super::skin_mask::{compute_skin_mask, diffuse_gradient_at};
use super::GlossyTargetKind;
use crate::modules::games::api::domain::models::GameType;
use base64::Engine;
use image::{imageops::FilterType, DynamicImage, ImageFormat, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Cursor;

const SEGMENT_MAX_DIM: u32 = 256;
const KMEANS_ITERS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum MaterialClusterLabel {
    Skin,
    Hair,
    Metallic,
    Cloth,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct MaterialClusterInfo {
    pub id: u8,
    pub label: MaterialClusterLabel,
    pub coverage_pct: f32,
    pub swatch_hex: String,
    pub mean_l: f32,
    pub mean_c: f32,
    pub mean_h: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct MaterialSegmentResult {
    pub width: u32,
    pub height: u32,
    pub clusters: Vec<MaterialClusterInfo>,
    pub preview_data_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct UvPickResult {
    pub coverage_pct: f32,
    pub swatch_hex: String,
    pub preview_data_url: String,
    /// Compact normalized seed `(u, v)` + tolerance persisted for apply/re-preview.
    pub seed_u: f32,
    pub seed_v: f32,
    pub tolerance: f32,
}

const CLUSTER_COLORS: &[[u8; 3]] = &[
    [239, 68, 68],  // red (Skin)
    [59, 130, 246], // blue (Cloth)
    [234, 179, 8],  // amber (Metallic)
    [168, 85, 247], // purple (Hair)
    [34, 197, 94],  // green (Cloth 2)
    [236, 72, 153], // pink (Accent)
];

const GUTTER_LABEL: u8 = u8::MAX;
const ALPHA_BUCKET_MERGE_TOL: i32 = 14;

/// Optional auxiliary maps paired with a texture (automatically resized to working dims).
#[derive(Default)]
pub struct MaterialAuxMaps<'a> {
    pub normal_map: Option<&'a RgbaImage>,
    pub metal_map: Option<&'a RgbaImage>,
    pub transparency_mask: Option<&'a RgbaImage>,
}

#[inline]
fn normal_roughness_at(raw: &[u8], w: usize, h: usize, x: usize, y: usize) -> f32 {
    if w < 3 || h < 3 {
        return 0.0;
    }
    let lx = x.saturating_sub(1);
    let rx = (x + 1).min(w - 1);
    let uy = y.saturating_sub(1);
    let dy = (y + 1).min(h - 1);
    let lp = (y * w + lx) * 4;
    let rp = (y * w + rx) * 4;
    let up = (uy * w + x) * 4;
    let dp = (dy * w + x) * 4;
    let gx = (raw[rp] as i32 - raw[lp] as i32).unsigned_abs()
        + (raw[rp + 1] as i32 - raw[lp + 1] as i32).unsigned_abs();
    let gy = (raw[dp] as i32 - raw[up] as i32).unsigned_abs()
        + (raw[dp + 1] as i32 - raw[up + 1] as i32).unsigned_abs();
    ((gx + gy) as f32 / 96.0).min(1.0)
}

#[inline]
fn is_uv_gutter(diff_raw: &[u8], lm_raw: Option<&[u8]>, p: usize) -> bool {
    let diff_sum = diff_raw[p] as u16 + diff_raw[p + 1] as u16 + diff_raw[p + 2] as u16;
    if diff_sum > 6 {
        return false;
    }
    match lm_raw {
        Some(lr) => lr[p] == 0 && lr[p + 1] == 0 && lr[p + 2] == 0,
        None => diff_raw[p + 3] <= 8,
    }
}

#[inline]
fn quantize_alpha_bucket(alpha: u8) -> u8 {
    // Snap near standard Genshin Material-ID bands (0, 76, 128, 178, 255).
    const BANDS: [u8; 5] = [0, 76, 128, 178, 255];
    let mut best = BANDS[0];
    let mut best_d = (alpha as i32 - best as i32).abs();
    for &band in &BANDS[1..] {
        let d = (alpha as i32 - band as i32).abs();
        if d < best_d {
            best = band;
            best_d = d;
        }
    }
    if best_d <= ALPHA_BUCKET_MERGE_TOL {
        best
    } else {
        (alpha / 32).saturating_mul(32)
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn feature_vec(
    diff_raw: &[u8],
    lm_raw: Option<&[u8]>,
    nm_raw: Option<&[u8]>,
    metal_raw: Option<&[u8]>,
    w: usize,
    h: usize,
    x: usize,
    y: usize,
) -> [f32; 9] {
    let p = (y * w + x) * 4;
    let (ok_l, ok_a, ok_b) = srgb_to_oklab(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2]);
    let grad = (diffuse_gradient_at(diff_raw, w, h, x, y) as f32 / 128.0).min(1.0);
    let nm_var = nm_raw
        .map(|nr| normal_roughness_at(nr, w, h, x, y))
        .unwrap_or(0.0);
    let metal_val = metal_raw.map(|mr| mr[p] as f32 / 255.0).unwrap_or(0.0);
    let (lm_r, lm_g, lm_b) = match lm_raw {
        Some(lr) => (
            lr[p] as f32 / 255.0,
            lr[p + 1] as f32 / 255.0,
            lr[p + 2] as f32 / 255.0,
        ),
        None => (0.0, 0.5, 0.0),
    };
    [
        ok_l * 1.0,
        ok_a * 2.2,
        ok_b * 2.2,
        lm_r * 0.9,
        lm_g * 0.6,
        lm_b * 0.8,
        grad * 0.5,
        nm_var * 0.85,
        metal_val * 1.4,
    ]
}

#[inline]
fn dist_sq(a: &[f32; 9], b: &[f32; 9]) -> f32 {
    let mut sum = 0.0_f32;
    for i in 0..9 {
        let d = a[i] - b[i];
        sum += d * d;
    }
    sum
}

fn resize_opt(img: Option<&RgbaImage>, w: u32, h: u32) -> Option<RgbaImage> {
    img.map(|src| {
        if src.dimensions() == (w, h) {
            src.clone()
        } else {
            image::imageops::resize(src, w, h, FilterType::Triangle)
        }
    })
}

/// Runs deterministic Alpha-ID stratified K-Means++ over non-gutter pixels, followed by
/// 3×3 majority voting (SLIC-lite smoothing) respecting Alpha bucket boundaries.
pub fn cluster_materials(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_path_lower: &str,
    target_img: &RgbaImage,
    diffuse_img: Option<&RgbaImage>,
    k: usize,
) -> (Vec<u8>, Vec<MaterialClusterInfo>, RgbaImage) {
    cluster_materials_with_aux(
        game_type,
        target_kind,
        rel_path_lower,
        target_img,
        diffuse_img,
        &MaterialAuxMaps::default(),
        k,
    )
}

pub fn cluster_materials_with_aux(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    rel_path_lower: &str,
    target_img: &RgbaImage,
    diffuse_img: Option<&RgbaImage>,
    aux: &MaterialAuxMaps<'_>,
    k: usize,
) -> (Vec<u8>, Vec<MaterialClusterInfo>, RgbaImage) {
    let k = k.clamp(2, 6);
    let is_diffuse_only = target_kind.is_diffuse_only();
    let is_hoyo_lm = matches!(
        target_kind,
        GlossyTargetKind::GimiLightMap
            | GlossyTargetKind::SrmiLightMap
            | GlossyTargetKind::HimiLightMap
    );
    let file_name = rel_path_lower
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(rel_path_lower);
    let head_is_hair = !matches!(
        target_kind,
        GlossyTargetKind::SrmiLightMap
            | GlossyTargetKind::ZzmiLightMap
            | GlossyTargetKind::ZzmiMaterialMap
            | GlossyTargetKind::FaceDiffuse
    );
    let is_hair_file = !file_name.contains("headless")
        && (file_name.contains("hair")
            || (head_is_hair && file_name.contains("head") && !file_name.contains("face")));

    let (orig_w, orig_h) = target_img.dimensions();
    let work_target = if orig_w > SEGMENT_MAX_DIM || orig_h > SEGMENT_MAX_DIM {
        DynamicImage::ImageRgba8(target_img.clone())
            .resize(SEGMENT_MAX_DIM, SEGMENT_MAX_DIM, FilterType::Triangle)
            .to_rgba8()
    } else {
        target_img.clone()
    };
    let (w, h) = work_target.dimensions();
    let work_diff = if is_diffuse_only {
        work_target.clone()
    } else {
        resize_opt(diffuse_img, w, h).unwrap_or_else(|| work_target.clone())
    };
    let work_nm = resize_opt(aux.normal_map, w, h);
    let work_metal = resize_opt(aux.metal_map, w, h);

    let w_usize = w as usize;
    let h_usize = h as usize;
    let total = w_usize * h_usize;
    if total == 0 {
        return (Vec::new(), Vec::new(), work_diff);
    }

    let diff_raw = work_diff.as_raw();
    let lm_raw = (!is_diffuse_only).then_some(work_target.as_raw().as_slice());
    let nm_raw = work_nm.as_ref().map(|i| i.as_raw().as_slice());
    let metal_raw = work_metal.as_ref().map(|i| i.as_raw().as_slice());

    let mut is_gutter = vec![false; total];
    let mut alpha_buckets = vec![0_u8; total];
    let mut valid_indices = Vec::with_capacity(total);
    for idx in 0..total {
        let p = idx * 4;
        if is_uv_gutter(diff_raw, lm_raw, p) {
            is_gutter[idx] = true;
            continue;
        }
        if is_hoyo_lm {
            if let Some(lr) = lm_raw {
                alpha_buckets[idx] = quantize_alpha_bucket(lr[p + 3]);
            }
        }
        valid_indices.push(idx);
    }
    if valid_indices.is_empty() {
        return (vec![GUTTER_LABEL; total], Vec::new(), work_diff);
    }

    let features: Vec<[f32; 9]> = (0..total)
        .into_par_iter()
        .map(|idx| {
            feature_vec(
                diff_raw,
                lm_raw,
                nm_raw,
                metal_raw,
                w_usize,
                h_usize,
                idx % w_usize,
                idx / w_usize,
            )
        })
        .collect();

    // Stage 1: Discrete Alpha-ID buckets (largest first), then subdivide via K-Means++.
    let mut labels = vec![GUTTER_LABEL; total];
    let mut active_buckets: Vec<(u8, usize)> = Vec::new();
    if is_hoyo_lm {
        let mut counts = [0_usize; 256];
        for &idx in &valid_indices {
            counts[alpha_buckets[idx] as usize] += 1;
        }
        for (val, &cnt) in counts.iter().enumerate() {
            if cnt >= (valid_indices.len() / 64).max(16) {
                active_buckets.push((val as u8, cnt));
            }
        }
        active_buckets.sort_by_key(|bucket| std::cmp::Reverse(bucket.1));
        active_buckets.truncate(k);
    }

    let mut next_cid = 0_u8;
    if active_buckets.len() >= 2 {
        let mut bucket_members: Vec<Vec<usize>> = vec![Vec::new(); active_buckets.len()];
        for &idx in &valid_indices {
            let a = alpha_buckets[idx] as i32;
            let (best_bi, _) = active_buckets
                .iter()
                .enumerate()
                .min_by_key(|(_, (b_val, _))| (a - *b_val as i32).abs())
                .unwrap_or((0, &active_buckets[0]));
            bucket_members[best_bi].push(idx);
        }

        let mut slots = vec![1_usize; active_buckets.len()];
        let mut extra = k.saturating_sub(active_buckets.len());
        while extra > 0 {
            let Some((best_bi, _)) = bucket_members
                .iter()
                .enumerate()
                .max_by_key(|(bi, m)| m.len() / slots[*bi])
            else {
                break;
            };
            slots[best_bi] += 1;
            extra -= 1;
        }

        for (bi, members) in bucket_members.into_iter().enumerate() {
            let local_k = slots[bi].min(members.len()).max(1);
            if local_k == 1 {
                let cid = next_cid;
                next_cid = next_cid.saturating_add(1);
                for idx in members {
                    labels[idx] = cid;
                }
            } else {
                kmeans_assign_subset(&features, &members, local_k, next_cid, &mut labels);
                next_cid = next_cid.saturating_add(local_k as u8);
            }
        }
    } else {
        kmeans_assign_subset(&features, &valid_indices, k, 0, &mut labels);
        next_cid = k as u8;
    }

    // Stage 3: SLIC-lite 3×3 majority vote inside each Alpha bucket.
    let smoothed = smooth_cluster_labels(
        &labels,
        &alpha_buckets,
        &is_gutter,
        is_hoyo_lm,
        w_usize,
        h_usize,
    );

    let (skin_mask, _) = compute_skin_mask(
        game_type,
        target_kind,
        &work_target,
        (!is_diffuse_only).then_some(&work_diff),
    );

    let cluster_count = (next_cid as usize).max(1);
    let mut infos = Vec::with_capacity(cluster_count);
    let valid_total = valid_indices.len() as f32;
    for ci in 0..cluster_count {
        let mut count = 0_usize;
        let mut skin_hits = 0_usize;
        let mut sum_r = 0.0_f64;
        let mut sum_g = 0.0_f64;
        let mut sum_b = 0.0_f64;
        let mut sum_lm_r = 0.0_f64;
        let mut sum_lm_g = 0.0_f64;
        let mut sum_metal = 0.0_f64;
        let mut sum_nm_var = 0.0_f64;
        let mut sum_l = 0.0_f64;
        let mut sum_a = 0.0_f64;
        let mut sum_ok_b = 0.0_f64;

        for &idx in &valid_indices {
            if smoothed[idx] as usize != ci {
                continue;
            }
            count += 1;
            if skin_mask[idx] > 128 {
                skin_hits += 1;
            }
            let p = idx * 4;
            let r = diff_raw[p];
            let g = diff_raw[p + 1];
            let b = diff_raw[p + 2];
            sum_r += r as f64;
            sum_g += g as f64;
            sum_b += b as f64;
            let (ol, oa, ob) = srgb_to_oklab(r, g, b);
            sum_l += ol as f64;
            sum_a += oa as f64;
            sum_ok_b += ob as f64;
            if let Some(lr) = lm_raw {
                sum_lm_r += lr[p] as f64;
                sum_lm_g += lr[p + 1] as f64;
            }
            if let Some(mr) = metal_raw {
                sum_metal += mr[p] as f64;
            }
            if let Some(nr) = nm_raw {
                sum_nm_var +=
                    normal_roughness_at(nr, w_usize, h_usize, idx % w_usize, idx / w_usize) as f64;
            }
        }

        if count == 0 {
            continue;
        }
        let inv = 1.0 / count as f64;
        let coverage_pct = ((count as f32 / valid_total) * 1000.0).round() / 10.0;
        let mr = (sum_r * inv).round().clamp(0.0, 255.0) as u8;
        let mg = (sum_g * inv).round().clamp(0.0, 255.0) as u8;
        let mb = (sum_b * inv).round().clamp(0.0, 255.0) as u8;
        let skin_ratio = skin_hits as f32 / count as f32;
        let avg_lm_r = (sum_lm_r * inv) as f32;
        let avg_lm_g = (sum_lm_g * inv) as f32;
        let avg_metal = (sum_metal * inv) as f32;
        let avg_nm_var = (sum_nm_var * inv) as f32;

        let label = if (metal_raw.is_some() && avg_metal >= 110.0)
            || (!is_diffuse_only
                && ((game_type != GameType::Zzmi && avg_lm_r >= 180.0)
                    || (target_kind == GlossyTargetKind::ZzmiMaterialMap && avg_lm_g >= 150.0)))
        {
            MaterialClusterLabel::Metallic
        } else if skin_ratio >= 0.42 && avg_nm_var < 0.42 {
            MaterialClusterLabel::Skin
        } else if is_hair_file && coverage_pct >= 5.0 {
            MaterialClusterLabel::Hair
        } else {
            MaterialClusterLabel::Cloth
        };

        let mean_l = (sum_l * inv) as f32;
        let mean_a = (sum_a * inv) as f32;
        let mean_ok_b = (sum_ok_b * inv) as f32;
        infos.push(MaterialClusterInfo {
            id: ci as u8,
            label,
            coverage_pct,
            swatch_hex: format!("#{mr:02x}{mg:02x}{mb:02x}"),
            mean_l,
            mean_c: mean_a.hypot(mean_ok_b),
            mean_h: mean_ok_b.atan2(mean_a),
        });
    }

    infos.sort_by(|a, b| {
        b.coverage_pct
            .partial_cmp(&a.coverage_pct)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    (smoothed, infos, work_diff)
}

fn kmeans_assign_subset(
    features: &[[f32; 9]],
    members: &[usize],
    k: usize,
    base_id: u8,
    labels_out: &mut [u8],
) {
    if members.is_empty() {
        return;
    }
    let k = k.min(members.len()).max(1);
    let mut centroids = Vec::with_capacity(k);
    centroids.push(features[members[members.len() / 2]]);
    let stride = (members.len() / 1536).max(1);
    while centroids.len() < k {
        let mut best_idx = members[0];
        let mut best_d = -1.0_f32;
        let mut i = 0_usize;
        while i < members.len() {
            let idx = members[i];
            let min_d = centroids
                .iter()
                .map(|c| dist_sq(&features[idx], c))
                .fold(f32::MAX, f32::min);
            if min_d > best_d {
                best_d = min_d;
                best_idx = idx;
            }
            i += stride;
        }
        centroids.push(features[best_idx]);
    }

    let mut local = vec![0_u8; members.len()];
    for _ in 0..KMEANS_ITERS {
        local.par_iter_mut().enumerate().for_each(|(i, lbl)| {
            let f = &features[members[i]];
            let mut best_c = 0_u8;
            let mut best_d = f32::MAX;
            for (ci, c) in centroids.iter().enumerate() {
                let d = dist_sq(f, c);
                if d < best_d {
                    best_d = d;
                    best_c = ci as u8;
                }
            }
            *lbl = best_c;
        });

        let mut sums = vec![[0.0_f64; 9]; k];
        let mut counts = vec![0_usize; k];
        for (i, &lbl) in local.iter().enumerate() {
            let ci = lbl as usize;
            counts[ci] += 1;
            let f = &features[members[i]];
            for d in 0..9 {
                sums[ci][d] += f[d] as f64;
            }
        }
        for ci in 0..k {
            if counts[ci] > 0 {
                for d in 0..9 {
                    centroids[ci][d] = (sums[ci][d] / counts[ci] as f64) as f32;
                }
            }
        }
    }

    for (i, &idx) in members.iter().enumerate() {
        labels_out[idx] = base_id.saturating_add(local[i]);
    }
}

fn smooth_cluster_labels(
    labels: &[u8],
    alpha_buckets: &[u8],
    is_gutter: &[bool],
    check_alpha: bool,
    w: usize,
    h: usize,
) -> Vec<u8> {
    if w < 3 || h < 3 {
        return labels.to_vec();
    }
    let mut out = labels.to_vec();
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, dst) in row.iter_mut().enumerate() {
            let idx = y * w + x;
            if is_gutter[idx] || labels[idx] == GUTTER_LABEL {
                continue;
            }
            let cur_a = alpha_buckets[idx];
            let mut votes = [0_u8; 8];
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(h - 1);
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(w - 1);
            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    let nidx = ny * w + nx;
                    let nl = labels[nidx];
                    if nl == GUTTER_LABEL || (nl as usize) >= votes.len() {
                        continue;
                    }
                    if check_alpha && alpha_buckets[nidx] != cur_a {
                        continue;
                    }
                    votes[nl as usize] += 1;
                }
            }
            if let Some((best_l, &best_cnt)) = votes.iter().enumerate().max_by_key(|(_, &c)| c) {
                if best_cnt >= 5 {
                    *dst = best_l as u8;
                }
            }
        }
    });
    out
}

/// Builds a binary mask for a single selected cluster ID (resized safely if needed).
pub fn build_cluster_mask(
    labels: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    cluster_id: u8,
) -> Vec<u8> {
    let raw_mask: Vec<u8> = labels
        .iter()
        .map(|&l| if l == cluster_id { 255 } else { 0 })
        .collect();
    resize_mask_if_needed(&raw_mask, src_w, src_h, dst_w, dst_h)
}

/// Attenuates a mask where a paired `TransparencyMask` marks sheer/cutout lace pixels.
/// Guards against solid-black TexFx outline or dummy maps (`max_lum <= 24`, e.g. `outline.dds`)
/// so they can never zero out an entire hair or outfit recolor mask while still respecting genuine
/// semi-transparent grey/cutout masks.
pub fn apply_transparency_protection(mask: &mut [u8], trans_mask: &RgbaImage, w: u32, h: u32) {
    let Some(img) = resize_opt(Some(trans_mask), w, h) else {
        return;
    };
    let raw = img.as_raw();
    let total = (w as usize) * (h as usize);
    if total == 0 {
        return;
    }
    let step = (total / 4096).max(1);
    let mut max_lum = 0_u16;
    let mut i = 0_usize;
    while i < total {
        let p = i * 4;
        let lum = (raw[p] as u16 + raw[p + 1] as u16 + raw[p + 2] as u16) / 3;
        if lum > max_lum {
            max_lum = lum;
        }
        i += step;
    }
    if max_lum <= 24 {
        return;
    }
    // Guard against TexFx black-void/alpha-zero cutout masks (`CitlaliHeadTransparency.dds` where
    // opaque hair stores alpha=0 or lum=0): abort if black/transparent voids would wipe >= 80% of
    // active pixels, while still respecting genuine semi-transparent grey masks (`lum=120`).
    let mut active_before = 0_usize;
    let mut would_zero_void = 0_usize;
    for (idx, &m) in mask.iter().enumerate() {
        if m <= 128 {
            continue;
        }
        active_before += 1;
        let p = idx * 4;
        let lum = (raw[p] as u16 + raw[p + 1] as u16 + raw[p + 2] as u16) / 3;
        let alpha = raw[p + 3];
        if lum <= 28 || alpha <= 28 {
            would_zero_void += 1;
        }
    }
    if active_before > 0 && would_zero_void * 100 >= active_before * 80 {
        return;
    }
    for (idx, m) in mask.iter_mut().enumerate() {
        let p = idx * 4;
        let lum = (raw[p] as u16 + raw[p + 1] as u16 + raw[p + 2] as u16) / 3;
        let alpha = raw[p + 3];
        if lum < 235 || alpha < 235 {
            *m = 0;
        }
    }
}

/// Interactive Click-to-Pick UV Island via 4-connected BFS matching LightMap Alpha bucket (`±22`)
/// and OKLab perceptual distance (`tolerance` in `0.03..=0.35`).
pub fn pick_uv_island_mask(
    target_img: &RgbaImage,
    diffuse_img: Option<&RgbaImage>,
    is_diffuse_only: bool,
    seed_u: f32,
    seed_v: f32,
    tolerance: f32,
) -> (Vec<u8>, f32, String) {
    let (w, h) = target_img.dimensions();
    let w_usize = w as usize;
    let h_usize = h as usize;
    let total = w_usize * h_usize;
    if total == 0 {
        return (Vec::new(), 0.0, "#808080".to_string());
    }

    let diff_buf;
    let diff_img = if is_diffuse_only {
        target_img
    } else if let Some(d) = diffuse_img {
        if d.dimensions() == (w, h) {
            d
        } else {
            diff_buf = image::imageops::resize(d, w, h, FilterType::Triangle);
            &diff_buf
        }
    } else {
        target_img
    };

    let sx = ((seed_u.clamp(0.0, 1.0)) * (w.saturating_sub(1) as f32)).round() as usize;
    let sy = ((seed_v.clamp(0.0, 1.0)) * (h.saturating_sub(1) as f32)).round() as usize;
    let seed_idx = sy * w_usize + sx;
    let diff_raw = diff_img.as_raw();
    let lm_raw = (!is_diffuse_only).then_some(target_img.as_raw().as_slice());

    let sp = seed_idx * 4;
    let sr = diff_raw[sp];
    let sg = diff_raw[sp + 1];
    let sb = diff_raw[sp + 2];
    let seed_lab = srgb_to_oklab(sr, sg, sb);
    let seed_alpha = lm_raw.map(|lr| lr[sp + 3] as i32);
    let tol_sq = tolerance.clamp(0.03, 0.35).powi(2);

    let mut mask = vec![0_u8; total];
    let mut visited = vec![false; total];
    let mut queue = VecDeque::new();
    queue.push_back((sx, sy));
    visited[seed_idx] = true;

    let mut hit_count = 0_usize;
    while let Some((x, y)) = queue.pop_front() {
        let idx = y * w_usize + x;
        let p = idx * 4;
        if let (Some(sa), Some(lr)) = (seed_alpha, lm_raw) {
            if (lr[p + 3] as i32 - sa).abs() > 22 {
                continue;
            }
        }
        let lab = srgb_to_oklab(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2]);
        let dl = lab.0 - seed_lab.0;
        let da = lab.1 - seed_lab.1;
        let db = lab.2 - seed_lab.2;
        if dl * dl + da * da + db * db > tol_sq {
            continue;
        }
        mask[idx] = 255;
        hit_count += 1;

        let neighbors = [
            (x.wrapping_sub(1), y, x > 0),
            (x + 1, y, x + 1 < w_usize),
            (x, y.wrapping_sub(1), y > 0),
            (x, y + 1, y + 1 < h_usize),
        ];
        for (nx, ny, ok) in neighbors {
            if !ok {
                continue;
            }
            let nidx = ny * w_usize + nx;
            if !visited[nidx] {
                visited[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }

    let pct = ((hit_count as f32 / total as f32) * 1000.0).round() / 10.0;
    (mask, pct, format!("#{sr:02x}{sg:02x}{sb:02x}"))
}

/// Builds a binary mask combining one or more selected cluster IDs (resized safely if needed).
pub fn build_multi_cluster_mask(
    labels: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    cluster_ids: &[u8],
) -> Vec<u8> {
    let raw_mask: Vec<u8> = labels
        .iter()
        .map(|l| if cluster_ids.contains(l) { 255 } else { 0 })
        .collect();
    resize_mask_if_needed(&raw_mask, src_w, src_h, dst_w, dst_h)
}

/// Builds a compact color-coded PNG preview of clusters; when `selected_ids` is non-empty,
/// highlights only matching clusters in bright cyan while dimming unselected regions.
pub fn encode_cluster_preview_with_highlight(
    base: &RgbaImage,
    labels: &[u8],
    selected_ids: &[u8],
) -> Option<String> {
    let (w, h) = base.dimensions();
    if labels.len() != (w as usize) * (h as usize) {
        return None;
    }
    let isolating = !selected_ids.is_empty();
    let mut overlay = base.clone();
    let raw = overlay.as_mut();
    for (idx, &lbl) in labels.iter().enumerate() {
        let p = idx * 4;
        if lbl == GUTTER_LABEL {
            if isolating {
                raw[p] = (raw[p] as f32 * 0.28).round() as u8;
                raw[p + 1] = (raw[p + 1] as f32 * 0.28).round() as u8;
                raw[p + 2] = (raw[p + 2] as f32 * 0.28).round() as u8;
                raw[p + 3] = 255;
            }
            continue;
        }
        if isolating {
            if selected_ids.contains(&lbl) {
                raw[p] = (raw[p] as f32 * 0.35 + 34.0 * 0.65).round() as u8;
                raw[p + 1] = (raw[p + 1] as f32 * 0.35 + 211.0 * 0.65).round() as u8;
                raw[p + 2] = (raw[p + 2] as f32 * 0.35 + 238.0 * 0.65).round() as u8;
            } else {
                raw[p] = (raw[p] as f32 * 0.32).round() as u8;
                raw[p + 1] = (raw[p + 1] as f32 * 0.32).round() as u8;
                raw[p + 2] = (raw[p + 2] as f32 * 0.32).round() as u8;
            }
            raw[p + 3] = 255;
        } else {
            let col = CLUSTER_COLORS[(lbl as usize) % CLUSTER_COLORS.len()];
            raw[p] = (raw[p] as f32 * 0.45 + col[0] as f32 * 0.55).round() as u8;
            raw[p + 1] = (raw[p + 1] as f32 * 0.45 + col[1] as f32 * 0.55).round() as u8;
            raw[p + 2] = (raw[p + 2] as f32 * 0.45 + col[2] as f32 * 0.55).round() as u8;
            raw[p + 3] = 255;
        }
    }
    let mut png = Vec::new();
    DynamicImage::ImageRgba8(overlay)
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&png)
    ))
}

/// Builds a compact color-coded PNG preview of K-Means clusters blended over `base`.
pub fn encode_cluster_preview_png(base: &RgbaImage, labels: &[u8]) -> Option<String> {
    encode_cluster_preview_with_highlight(base, labels, &[])
}

/// Builds a PNG highlight overlay for a single binary UV-pick mask.
pub fn encode_mask_overlay_png(base: &RgbaImage, mask: &[u8]) -> Option<String> {
    let (w, h) = base.dimensions();
    if mask.len() != (w as usize) * (h as usize) {
        return None;
    }
    let mut overlay = base.clone();
    let raw = overlay.as_mut();
    for (idx, &m) in mask.iter().enumerate() {
        if m == 0 {
            continue;
        }
        let a = (m as f32 / 255.0) * 0.62;
        let inv = 1.0 - a;
        let p = idx * 4;
        raw[p] = (raw[p] as f32 * inv + 56.0 * a).round() as u8;
        raw[p + 1] = (raw[p + 1] as f32 * inv + 189.0 * a).round() as u8;
        raw[p + 2] = (raw[p + 2] as f32 * inv + 248.0 * a).round() as u8;
        raw[p + 3] = 255;
    }
    let mut png = Vec::new();
    DynamicImage::ImageRgba8(overlay)
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&png)
    ))
}
