//! Shared pure-Rust color math (OKLab/OKLCH), deterministic noise hashes,
//! hue wrapping, blush protection, and safe mask resizing helpers.

use image::{imageops::FilterType, GrayImage};

#[inline]
pub(crate) fn mix_hash(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h
}

#[inline]
pub(crate) fn cell_hash_3d(cx: u32, cy: u32, salt: u32) -> u32 {
    mix_hash(
        cx.wrapping_mul(0x9E37_79B9)
            .wrapping_add(cy.wrapping_mul(0x85EB_CA6B))
            .wrapping_add(salt.wrapping_mul(0xC2B2_AE35)),
    )
}

/// Fast deterministic pixel hash returning a value in `[-spread, spread]`.
#[inline]
pub(crate) fn grain_delta(x: u32, y: u32, spread: u8) -> i32 {
    if spread == 0 {
        return 0;
    }
    let h = cell_hash_3d(x, y, 0);
    let span = (spread as u32) * 2 + 1;
    (h % span) as i32 - spread as i32
}

#[inline]
fn lattice_noise(x: u32, y: u32) -> f32 {
    (cell_hash_3d(x, y, 0) & 0xFFFF) as f32 / 65535.0
}

#[inline]
fn bilinear_value_noise(x: u32, y: u32, scale: u32) -> f32 {
    let gx = x / scale;
    let gy = y / scale;
    let fx = (x % scale) as f32 / scale as f32;
    let fy = (y % scale) as f32 / scale as f32;

    let n00 = lattice_noise(gx, gy);
    let n10 = lattice_noise(gx.wrapping_add(1), gy);
    let n01 = lattice_noise(gx, gy.wrapping_add(1));
    let n11 = lattice_noise(gx.wrapping_add(1), gy.wrapping_add(1));

    let nx0 = n00 + (n10 - n00) * fx;
    let nx1 = n01 + (n11 - n01) * fx;
    nx0 + (nx1 - nx0) * fy
}

/// 2-octave procedural pore/fine-line micro-texture returning a delta in `-12..=12`.
#[inline]
pub(crate) fn pore_micro_detail(x: u32, y: u32) -> i32 {
    let fine = bilinear_value_noise(x, y, 3);
    let medium = bilinear_value_noise(x.wrapping_add(17), y.wrapping_add(31), 7);
    ((fine * 0.65 + medium * 0.35 - 0.5) * 24.0).round() as i32
}

#[inline]
pub(crate) fn lerp_u8(orig: u8, target: u8, weight: f32) -> u8 {
    (orig as f32 + (target as f32 - orig as f32) * weight)
        .round()
        .clamp(0.0, 255.0) as u8
}

#[inline]
pub(crate) fn wrap_hue_delta(target_h: f32, src_h: f32) -> f32 {
    let mut dh = target_h - src_h;
    while dh > std::f32::consts::PI {
        dh -= std::f32::consts::TAU;
    }
    while dh < -std::f32::consts::PI {
        dh += std::f32::consts::TAU;
    }
    dh
}

#[inline]
pub(crate) fn is_blush_pixel(preserve_blush: bool, chroma: f32, hue: f32) -> bool {
    preserve_blush && chroma > 0.068 && (0.05..=0.75).contains(&hue)
}

/// Continuous `0.0..=1.0` blush preservation weight in OKLCH space so rosy cheek blush
/// blends smoothly onto tanned skin without hard pink sticker cutoffs (`Kuki`, `Ayaka2`).
#[inline]
pub(crate) fn blush_blend_weight(preserve_blush: bool, chroma: f32, hue: f32) -> f32 {
    if !preserve_blush || !(0.02..=0.84).contains(&hue) || chroma <= 0.052 {
        return 0.0;
    }
    let tc = ((chroma - 0.052) / 0.060).clamp(0.0, 1.0);
    let c_w = tc * tc * (3.0 - 2.0 * tc);
    // Smooth bell around rosy-pink/coral cheek hues (~0.38 rad), tapering smoothly at edges.
    let h_dist = ((hue - 0.38).abs() / 0.42).clamp(0.0, 1.0);
    let th = 1.0 - h_dist;
    let h_w = th * th * (3.0 - 2.0 * th);
    (c_w * h_w).clamp(0.0, 1.0)
}

#[inline]
fn srgb_to_linear_f(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Direct Björn Ottosson sRGB → OKLab conversion (no polar trig round-trip).
#[inline]
#[allow(clippy::excessive_precision)]
pub(crate) fn srgb_to_oklab(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let lr = srgb_to_linear_f(r);
    let lg = srgb_to_linear_f(g);
    let lb = srgb_to_linear_f(b);

    let l = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb).cbrt();
    let m = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb).cbrt();
    let s = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb).cbrt();

    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

#[inline]
pub(crate) fn srgb_to_oklch(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (ok_l, ok_a, ok_b) = srgb_to_oklab(r, g, b);
    (ok_l, ok_a.hypot(ok_b), ok_b.atan2(ok_a))
}

#[inline]
#[allow(clippy::excessive_precision)]
fn oklch_to_linear_rgb(ok_l: f32, c: f32, h: f32) -> (f32, f32, f32) {
    let ok_a = c * h.cos();
    let ok_b = c * h.sin();

    let l_ = ok_l + 0.3963377774 * ok_a + 0.2158037573 * ok_b;
    let m_ = ok_l - 0.1055613458 * ok_a - 0.0638541728 * ok_b;
    let s_ = ok_l - 0.0894841775 * ok_a - 1.2914855480 * ok_b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    (
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    )
}

#[inline]
fn in_srgb_gamut(lr: f32, lg: f32, lb: f32) -> bool {
    (0.0..=1.0).contains(&lr) && (0.0..=1.0).contains(&lg) && (0.0..=1.0).contains(&lb)
}

/// Converts OKLCH to sRGB with 10-step binary chroma rollback to stay in gamut.
#[inline]
pub(crate) fn oklch_to_srgb(ok_l: f32, c: f32, h: f32) -> (u8, u8, u8) {
    let (mut lr, mut lg, mut lb) = oklch_to_linear_rgb(ok_l, c, h);
    if !in_srgb_gamut(lr, lg, lb) && c > 0.001 {
        let mut lo = 0.0_f32;
        let mut hi = c;
        for _ in 0..10 {
            let mid = (lo + hi) * 0.5;
            let (tr, tg, tb) = oklch_to_linear_rgb(ok_l, mid, h);
            if in_srgb_gamut(tr, tg, tb) {
                lo = mid;
                lr = tr;
                lg = tg;
                lb = tb;
            } else {
                hi = mid;
            }
        }
        if !in_srgb_gamut(lr, lg, lb) {
            (lr, lg, lb) = oklch_to_linear_rgb(ok_l, lo, h);
        }
    }
    (
        linear_to_srgb_u8(lr),
        linear_to_srgb_u8(lg),
        linear_to_srgb_u8(lb),
    )
}

/// Converts Cartesian OKLab `(L, a, b)` to in-gamut sRGB with binary chroma rollback.
#[inline]
pub(crate) fn oklab_to_srgb(ok_l: f32, ok_a: f32, ok_b: f32) -> (u8, u8, u8) {
    let c = ok_a.hypot(ok_b);
    let h = if c > 1e-6 { ok_b.atan2(ok_a) } else { 0.0 };
    oklch_to_srgb(ok_l, c, h)
}

/// Formats an RGB triple as lowercase `#rrggbb`.
#[inline]
pub(crate) fn format_hex_rgb(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Safely resizes a single-channel mask without panicking on dimension mismatches.
pub(crate) fn resize_mask_if_needed(
    mask: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    if (src_w, src_h) == (dst_w, dst_h) {
        return mask.to_vec();
    }
    match GrayImage::from_raw(src_w, src_h, mask.to_vec()) {
        Some(m_img) => {
            image::imageops::resize(&m_img, dst_w, dst_h, FilterType::Triangle).into_raw()
        }
        None => vec![255_u8; (dst_w as usize) * (dst_h as usize)],
    }
}
