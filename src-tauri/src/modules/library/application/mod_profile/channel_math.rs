//! Stage 3A: Deterministic 64x64 Channel Mathematics (`glam` + `palette` + `imageproc`).
//!
//! Fixes both V1 statistical traps:
//! 1. **Opaque Alpha Trap**: solid `A = 255` Diffuses no longer pass as HoYo LightMaps; requires
//!    multi-peak discrete alpha (`>= 2` peaks separated by `>= 24`) OR decorrelated PBR channels.
//! 2. **Blue-Dress False NormalMap**: tangent-space normals must satisfy `(R,G) ≈ 128` AND
//!    unit-vector length `|Vec3(nx,ny,nz)| ≈ 1.0` (or 2-channel XY normal with constant `B`).

use crate::modules::library::application::mods::dds_decoder::decode_dds_to_image_bounded;
use glam::Vec3;
use image::{GrayImage, RgbaImage};
use imageproc::gradients::sobel_gradients;
use palette::{FromColor, Oklab, Srgb};
use std::path::Path;

#[derive(Debug, Clone, Copy)]
pub struct ChannelStats {
    pub active_px_ratio: f32,
    pub mean_r: f32,
    pub mean_g: f32,
    pub mean_b: f32,
    pub std_r: f32,
    pub std_g: f32,
    pub std_b: f32,
    /// Pearson correlation between R and G across active pixels (`-1.0..=1.0`).
    pub corr_rg: f32,
    /// Pearson correlation between G and B across active pixels (`-1.0..=1.0`).
    pub corr_gb: f32,
    /// Number of well-separated (`>= 24` apart) alpha histogram peaks with `>= 3%` coverage each.
    pub distinct_alpha_peaks: u8,
    /// Coverage of top-6 discrete alpha buckets (`±6` bin radius).
    pub discrete_alpha_ratio: f32,
    /// Median `|normalize_check(nx,ny,nz) - 1.0|` across active pixels using `glam::Vec3`.
    pub tangent_normal_unit_err: f32,
    /// True when the texture behaves as a 1D gradient ramp (near-zero variance along one axis).
    pub is_1d_ramp: bool,
    /// Mean normalized Sobel edge magnitude (`imageproc`).
    pub sobel_mean_edge: f32,
    /// Fraction of active pixels inside anime skin OKLab envelope (`palette`).
    pub oklab_skin_ratio: f32,
}

impl ChannelStats {
    /// True for genuine 3-channel tangent-space NormalMaps (`(128,128,255)` unit hemisphere),
    /// 2-channel XY NormalMaps (`B` constant `0` or `255` with `(R,G) ≈ 128`), OR sRGB-gamma-lifted
    /// yellow-green XY NormalMaps (e.g. GIMI `CharlotteHeadNormalMap.dds` re-saved as `DXGI=99`
    /// where linear `0.5 → 0.73` shifts `(128,128,0)` to `(186,186,0..45)`!).
    pub fn looks_like_tangent_normal(&self) -> bool {
        if self.active_px_ratio < 0.02 || self.oklab_skin_ratio >= 0.05 {
            return false;
        }
        let rg_centered = (96.0..=160.0).contains(&self.mean_r)
            && (96.0..=160.0).contains(&self.mean_g)
            && self.std_r <= 52.0
            && self.std_g <= 52.0;
        let is_3ch_tangent = rg_centered
            && self.mean_b >= 190.0
            && self.std_b <= 52.0
            && self.tangent_normal_unit_err <= 0.16;
        let is_2ch_xy_normal = rg_centered
            && self.std_b <= 4.0
            && (self.mean_b <= 8.0 || self.mean_b >= 247.0)
            && (self.std_r + self.std_g) >= 6.0;
        let is_srgb_lifted_xy_normal = self.oklab_skin_ratio < 0.03
            && (152.0..=222.0).contains(&self.mean_r)
            && (152.0..=222.0).contains(&self.mean_g)
            && (self.mean_r - self.mean_g).abs() <= 28.0
            && self.mean_b <= 56.0
            && self.std_b <= 34.0
            && self.std_r <= 48.0
            && self.std_g <= 48.0;
        is_3ch_tangent || is_2ch_xy_normal || is_srgb_lifted_xy_normal
    }

    /// True for unmistakable green-channel-dominated HoYo LightMaps (including sRGB-gamma-lifted
    /// LightMaps accidentally saved as `DXGI=99` or misnamed `*Diffuse.dds`, e.g. Ganyutwilight).
    /// Requires real AO/channel variation (`std >= 4.0`) so tiny flat solid-green test fixtures
    /// never false-trigger as HoYo LightMaps.
    pub fn is_strong_green_lightmap(&self) -> bool {
        self.active_px_ratio >= 0.02
            && (self.std_r + self.std_g + self.std_b) >= 4.0
            && self.mean_g >= 85.0
            && self.mean_r <= 62.0
            && self.mean_b <= 62.0
            && (self.mean_g - self.mean_r) >= 48.0
            && (self.mean_g - self.mean_b) >= 48.0
            && self.oklab_skin_ratio < 0.025
    }

    /// True for HoYo LightMaps / PBR MaterialMaps:
    /// - Rejects solid opaque `A = 255` Diffuses (`distinct_alpha_peaks == 1`).
    /// - Rejects colorful multi-hue anime Diffuses (e.g. red cloth + skin).
    /// - Confirms when multi-peak Material-ID alpha exists (`>= 2` peaks + high discrete ratio)
    ///   OR strong green-AO/low-red PBR channel distribution with decorrelated RGB.
    pub fn looks_like_hoyo_lightmap(&self) -> bool {
        if self.active_px_ratio < 0.02 || self.looks_like_tangent_normal() || self.is_1d_ramp {
            return false;
        }
        let multi_peak_hoyo = self.distinct_alpha_peaks >= 2
            && self.discrete_alpha_ratio >= 0.78
            && self.mean_b < 225.0;
        let green_ao_pbr = self.is_strong_green_lightmap()
            || (self.mean_g >= 80.0
                && self.mean_r <= 40.0
                && self.mean_b <= 45.0
                && self.oklab_skin_ratio < 0.02);
        let decorrelated_pbr = self.corr_rg < 0.20
            && self.corr_gb < 0.20
            && self.mean_r < 90.0
            && self.oklab_skin_ratio < 0.03
            && (self.std_r + self.std_g + self.std_b) >= 24.0;
        multi_peak_hoyo || green_ao_pbr || decorrelated_pbr
    }

    /// True when pixel statistics prove this texture is a non-albedo technical map (NormalMap,
    /// LightMap, or 1D ShadowRamp) and must NEVER bind as a character Diffuse albedo.
    pub fn looks_like_non_albedo_map(&self) -> bool {
        self.looks_like_tangent_normal() || self.looks_like_hoyo_lightmap() || self.is_1d_ramp
    }

    /// True for natural sRGB Albedo/Diffuse character sheets (real shading variance with
    /// correlated RGB channels, not flat solid color, not green-AO LightMap, not tangent normal).
    pub fn looks_like_natural_diffuse(&self) -> bool {
        if self.active_px_ratio < 0.02
            || self.looks_like_tangent_normal()
            || self.looks_like_hoyo_lightmap()
            || self.is_1d_ramp
        {
            return false;
        }
        // Flat uniform test/mask images (`std < 8`) lack shading variance to prove Diffuse.
        if (self.std_r + self.std_g + self.std_b) < 8.0 {
            return false;
        }
        let correlated = self.corr_rg >= 0.45 && self.corr_gb >= 0.45;
        let has_skin = self.oklab_skin_ratio >= 0.04;
        (correlated && self.distinct_alpha_peaks <= 1)
            || (has_skin && self.corr_rg >= 0.30 && self.distinct_alpha_peaks <= 1)
    }
}

/// Computes deterministic channel mathematics directly on an `RgbaImage` (typically 64x64 mip).
pub fn probe_channel_stats_from_rgba(rgba: &RgbaImage) -> ChannelStats {
    let (w, h) = rgba.dimensions();
    let total_px = ((w as usize) * (h as usize)).max(1);
    let raw = rgba.as_raw();

    let mut active_n = 0_usize;
    let mut sum_r = 0.0_f64;
    let mut sum_g = 0.0_f64;
    let mut sum_b = 0.0_f64;
    let mut sum_r2 = 0.0_f64;
    let mut sum_g2 = 0.0_f64;
    let mut sum_b2 = 0.0_f64;
    let mut sum_rg = 0.0_f64;
    let mut sum_gb = 0.0_f64;
    let mut alpha_hist = [0_u32; 256];
    let mut skin_hits = 0_usize;
    let mut unit_errs: Vec<f32> = Vec::with_capacity(total_px);
    let mut luma_buf = vec![0_u8; total_px];

    for (idx, &[r, g, b, a]) in raw.as_chunks::<4>().0.iter().enumerate() {
        let luma = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32)
            .round()
            .clamp(0.0, 255.0) as u8;
        luma_buf[idx] = luma;

        // Ignore empty black UV gutter pixels (`rgb <= 3`) so gutters do not skew correlations.
        let is_active = r > 3 || g > 3 || b > 3;
        alpha_hist[a as usize] += 1;
        if !is_active {
            continue;
        }
        active_n += 1;
        let rf = r as f64;
        let gf = g as f64;
        let bf = b as f64;
        sum_r += rf;
        sum_g += gf;
        sum_b += bf;
        sum_r2 += rf * rf;
        sum_g2 += gf * gf;
        sum_b2 += bf * bf;
        sum_rg += rf * gf;
        sum_gb += gf * bf;

        // Tangent-space unit-vector length error via `glam::Vec3`.
        let nvec = Vec3::new(
            r as f32 / 127.5 - 1.0,
            g as f32 / 127.5 - 1.0,
            b as f32 / 127.5 - 1.0,
        );
        unit_errs.push((nvec.length() - 1.0).abs());

        // Perceptual OKLab skin-tone check via `palette`.
        let srgb = Srgb::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        let ok = Oklab::from_color(srgb);
        if (0.42..=0.96).contains(&ok.l)
            && (0.008..=0.11).contains(&ok.a)
            && (0.015..=0.14).contains(&ok.b)
        {
            skin_hits += 1;
        }
    }

    let n_eff = active_n.max(1) as f64;
    let mean_r = (sum_r / n_eff) as f32;
    let mean_g = (sum_g / n_eff) as f32;
    let mean_b = (sum_b / n_eff) as f32;

    let var_r = ((sum_r2 / n_eff) - (mean_r as f64).powi(2)).max(0.0);
    let var_g = ((sum_g2 / n_eff) - (mean_g as f64).powi(2)).max(0.0);
    let var_b = ((sum_b2 / n_eff) - (mean_b as f64).powi(2)).max(0.0);
    let std_r = var_r.sqrt() as f32;
    let std_g = var_g.sqrt() as f32;
    let std_b = var_b.sqrt() as f32;

    let cov_rg = (sum_rg / n_eff) - (mean_r as f64) * (mean_g as f64);
    let cov_gb = (sum_gb / n_eff) - (mean_g as f64) * (mean_b as f64);
    let corr_rg = if var_r > 4.0 && var_g > 4.0 {
        (cov_rg / (var_r.sqrt() * var_g.sqrt())).clamp(-1.0, 1.0) as f32
    } else if var_r <= 4.0 && var_g <= 4.0 {
        // Uniform single-color patch: treat as correlated (not PBR multi-channel noise).
        1.0
    } else {
        0.0
    };
    let corr_gb = if var_g > 4.0 && var_b > 4.0 {
        (cov_gb / (var_g.sqrt() * var_b.sqrt())).clamp(-1.0, 1.0) as f32
    } else if var_g <= 4.0 && var_b <= 4.0 {
        1.0
    } else {
        0.0
    };

    // Multi-peak alpha analysis: peaks must be >= 24 apart and >= 3% of total pixels.
    let mut remaining = alpha_hist;
    let mut bucket_total = 0_u32;
    let mut distinct_alpha_peaks = 0_u8;
    let mut peak_centers: Vec<usize> = Vec::new();
    let min_peak_px = ((total_px as f32) * 0.03).max(4.0) as u32;
    for _ in 0..6 {
        let (best_idx, &best_cnt) = remaining
            .iter()
            .enumerate()
            .max_by_key(|(_, &c)| c)
            .unwrap_or((0, &0));
        if best_cnt == 0 {
            break;
        }
        let lo = best_idx.saturating_sub(6);
        let hi = (best_idx + 6).min(255);
        let mut hood_sum = 0_u32;
        for slot in &mut remaining[lo..=hi] {
            hood_sum += *slot;
            *slot = 0;
        }
        bucket_total += hood_sum;
        if hood_sum >= min_peak_px && peak_centers.iter().all(|&c| c.abs_diff(best_idx) >= 24) {
            peak_centers.push(best_idx);
            distinct_alpha_peaks = distinct_alpha_peaks.saturating_add(1);
        }
    }

    unit_errs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let tangent_normal_unit_err = unit_errs.get(unit_errs.len() / 2).copied().unwrap_or(1.0);

    // 1D ramp detection: compare variance along rows vs columns.
    let is_1d_ramp = detect_1d_ramp(&luma_buf, w as usize, h as usize);

    // Sobel edge energy via `imageproc`.
    let sobel_mean_edge = GrayImage::from_raw(w, h, luma_buf)
        .map(|gray| {
            let edges = sobel_gradients(&gray);
            let sum: f64 = edges.pixels().map(|p| p.0[0] as f64).sum();
            (sum / total_px as f64) as f32
        })
        .unwrap_or(0.0);

    ChannelStats {
        active_px_ratio: active_n as f32 / total_px as f32,
        mean_r,
        mean_g,
        mean_b,
        std_r,
        std_g,
        std_b,
        corr_rg,
        corr_gb,
        distinct_alpha_peaks,
        discrete_alpha_ratio: bucket_total as f32 / total_px as f32,
        tangent_normal_unit_err,
        is_1d_ramp,
        sobel_mean_edge,
        oklab_skin_ratio: skin_hits as f32 / n_eff as f32,
    }
}

fn detect_1d_ramp(luma: &[u8], w: usize, h: usize) -> bool {
    if w < 8 || h < 2 || luma.len() != w * h {
        return false;
    }
    // Real ShadowRamps are elongated LUT strips (aspect >= 2:1). Requiring non-square aspect
    // prevents square character Diffuse/LightMap atlases with vertical/horizontal UV bands from
    // ever false-triggering as 1D ramps.
    let is_strip = w >= h.saturating_mul(2) || h >= w.saturating_mul(2);
    if !is_strip {
        return false;
    }
    let mut row_means = vec![0.0_f64; h];
    let mut col_means = vec![0.0_f64; w];
    for y in 0..h {
        let row = &luma[y * w..(y + 1) * w];
        let mut s = 0.0_f64;
        for (x, &v) in row.iter().enumerate() {
            let vf = v as f64;
            s += vf;
            col_means[x] += vf;
        }
        row_means[y] = s / w as f64;
    }
    for c in &mut col_means {
        *c /= h as f64;
    }
    let variance = |vals: &[f64]| -> f64 {
        let m = vals.iter().sum::<f64>() / vals.len().max(1) as f64;
        vals.iter().map(|&v| (v - m).powi(2)).sum::<f64>() / vals.len().max(1) as f64
    };
    let row_var = variance(&row_means);
    let col_var = variance(&col_means);
    let max_v = row_var.max(col_var);
    let min_v = row_var.min(col_var);
    // Horizontal ramp (varies across X -> high col_var, near-zero row_var) or vertical ramp.
    max_v >= 25.0 && (min_v / max_v) < 0.04
}

/// Decodes a DDS texture at bounded 64x64 resolution and computes its `ChannelStats`.
pub fn probe_channel_stats(path: &Path) -> Option<ChannelStats> {
    let (_, img) = decode_dds_to_image_bounded(path, 64).ok()?;
    let rgba = img.to_rgba8();
    Some(probe_channel_stats_from_rgba(&rgba))
}

/// Probes whether a ZZMI MaterialMap uses channel `R > 16` as a sparse transparency cutout
/// (`< 50%` of pixels) vs a whole-body roughness/ID channel (`>= 50%`).
pub fn probe_zzmi_mat_r_is_cutout_from_rgba(rgba: &RgbaImage) -> bool {
    let raw = rgba.as_raw();
    let total = raw.len() / 4;
    if total == 0 {
        return true;
    }
    let mut r_high = 0_usize;
    for &[r, _, _, _] in raw.as_chunks::<4>().0 {
        if r > 16 {
            r_high += 1;
        }
    }
    // Whole-body roughness/ID ZZMI MaterialMaps carry `R > 16` across >65% of texels;
    // sparse transparency cutout masks sit at <=65% (including 50/50 split regions).
    r_high * 100 <= total * 65
}

/// Bounded 64x64 probe of a ZZMI MaterialMap DDS file for `R > 16` cutout semantics.
pub fn probe_zzmi_mat_r_is_cutout(path: &Path) -> Option<bool> {
    let (_, img) = decode_dds_to_image_bounded(path, 64).ok()?;
    Some(probe_zzmi_mat_r_is_cutout_from_rgba(&img.to_rgba8()))
}

/// Measures the character's baseline lit-skin lightness & chroma in OKLab (`palette`) directly
/// from a bounded Diffuse image using the **80th percentile (P80)** of detected skin pixels.
/// Using P80 instead of a simple mean prevents dark outfits, brown leather, stockings, and baked
/// AO shadows from dragging pale characters (`Qiqi`, `Keqing`, `Rosaria`, `Hu Tao`, `Piper`,
/// `Clara`, `Yukong`) below the naturally-dark-skin threshold while keeping genuine dark skins
/// (`Candace`, `Dehya`, `Xilonen`, `Kaeya`, `Iansan`, `Xinyan`) accurately identified.
pub fn probe_skin_baseline_from_rgba(
    rgba: &RgbaImage,
) -> Option<super::types::SkinBaselineProfile> {
    use crate::modules::library::application::glossy_skin::skin_mask::{
        is_diffuse_skin_tone, is_obviously_non_skin_cloth,
    };

    let raw = rgba.as_raw();
    let mut samples: Vec<(f32, f32)> = Vec::new();

    for &[r, g, b, _a] in raw.as_chunks::<4>().0 {
        if r <= 8 && g <= 8 && b <= 8 {
            continue;
        }
        if is_obviously_non_skin_cloth(r, g, b) || !is_diffuse_skin_tone(r, g, b) {
            continue;
        }
        let srgb = Srgb::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        let ok = Oklab::from_color(srgb);
        // Reject near-white cloth, deep shadow creases, and muddy brown leather/boots.
        if !(0.34..=0.95).contains(&ok.l) {
            continue;
        }
        let c = ok.a.hypot(ok.b);
        if !(0.018..=0.145).contains(&c) {
            continue;
        }
        let hue = ok.b.atan2(ok.a);
        if !(0.22..=1.18).contains(&hue) {
            continue;
        }
        samples.push((ok.l, c));
    }

    if samples.len() < 16 {
        return None;
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let p80_idx = ((samples.len() * 80) / 100).min(samples.len() - 1);
    let band_lo = ((samples.len() * 72) / 100).min(p80_idx);
    let band_hi = ((samples.len() * 88) / 100).min(samples.len() - 1);
    let band = &samples[band_lo..=band_hi];
    let base_skin_l = band.iter().map(|&(l, _)| l).sum::<f32>() / band.len() as f32;
    let base_skin_chroma = band.iter().map(|&(_, c)| c).sum::<f32>() / band.len() as f32;
    Some(super::types::SkinBaselineProfile {
        base_skin_l,
        base_skin_chroma,
        is_naturally_dark_skin: base_skin_l < 0.745,
        sampled_skin_px: samples.len() as u32,
    })
}

/// Decodes a Diffuse DDS at 64x64 and returns its `SkinBaselineProfile`.
pub fn probe_skin_baseline(path: &Path) -> Option<super::types::SkinBaselineProfile> {
    let (_, img) = decode_dds_to_image_bounded(path, 64).ok()?;
    probe_skin_baseline_from_rgba(&img.to_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn srgb_lifted_yellow_normal_and_green_lightmap_are_detected_as_non_albedo() {
        // 1. GIMI XY tangent NormalMap re-saved as DXGI=99 sRGB (CharlotteHeadNormalMap):
        // linear (0.5, 0.5, 0.0) gamma-lifted to ~(186, 186, 8) yellow-green.
        let mut nm = RgbaImage::new(32, 32);
        for (x, y, px) in nm.enumerate_pixels_mut() {
            let r = (182 + ((x * 3 + y) % 14)) as u8;
            let g = (180 + ((x + y * 5) % 16)) as u8;
            *px = Rgba([r, g, 10, 255]);
        }
        let nm_stats = probe_channel_stats_from_rgba(&nm);
        assert!(
            nm_stats.looks_like_tangent_normal(),
            "sRGB-lifted XY normal must be detected: {nm_stats:?}"
        );
        assert!(nm_stats.looks_like_non_albedo_map());
        assert!(!nm_stats.looks_like_natural_diffuse());

        // 2. Strong green HoYo LightMap misnamed *Diffuse.dds (Ganyutwilight):
        let mut lm = RgbaImage::new(32, 32);
        for (x, y, px) in lm.enumerate_pixels_mut() {
            let g = (124 + ((x + y) % 24)) as u8;
            let a = if y < 16 { 128 } else { 255 };
            *px = Rgba([18, g, 16, a]);
        }
        let lm_stats = probe_channel_stats_from_rgba(&lm);
        assert!(
            lm_stats.is_strong_green_lightmap(),
            "green HoYo LightMap must trigger strong green guard: {lm_stats:?}"
        );
        assert!(lm_stats.looks_like_hoyo_lightmap());
        assert!(lm_stats.looks_like_non_albedo_map());
        assert!(!lm_stats.looks_like_natural_diffuse());

        // 3. Natural warm anime skin + shading Diffuse must remain valid albedo:
        let mut diff = RgbaImage::new(32, 32);
        for (x, y, px) in diff.enumerate_pixels_mut() {
            let shade = ((x + y) as f32 / 64.0) * 0.45 + 0.55;
            *px = Rgba([
                (238.0 * shade) as u8,
                (198.0 * shade) as u8,
                (176.0 * shade) as u8,
                255,
            ]);
        }
        let diff_stats = probe_channel_stats_from_rgba(&diff);
        assert!(
            diff_stats.looks_like_natural_diffuse(),
            "natural skin diffuse must pass: {diff_stats:?}"
        );
        assert!(!diff_stats.looks_like_non_albedo_map());
    }
}
