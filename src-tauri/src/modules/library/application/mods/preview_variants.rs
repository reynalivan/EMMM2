//! Pre-blurred NSFW censor (`32 px` short side, darkened) and lightweight
//! backdrop (`96 px` short side, desaturated) image derivatives.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::{ImageFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::shared::errors::AppError;

const CENSOR_SHORT_SIDE: u32 = 32;
const BACKDROP_SHORT_SIDE: u32 = 96;
const SAMPLE_GRID: usize = 4;
const CENSOR_SLATE_RGB: [u32; 3] = [12, 12, 14];
const CENSOR_COVER_ALPHA: u32 = 150;
const BACKDROP_DESATURATE_PCT: u32 = 30;
const CACHE_SUBDIR: &str = "thumb-variants";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum PreviewVariantKind {
    Censor,
    Backdrop,
}

impl PreviewVariantKind {
    fn tag(self) -> &'static str {
        match self {
            Self::Censor => "censor32",
            Self::Backdrop => "backdrop96",
        }
    }
}

pub fn variant_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join(CACHE_SUBDIR)
}

fn target_dims(width: u32, height: u32, short_side: u32) -> (u32, u32) {
    let shorter = width.min(height);
    if shorter == 0 || shorter <= short_side {
        return (width, height);
    }
    let scale = |side: u32| {
        ((u64::from(side) * u64::from(short_side) + u64::from(shorter) / 2) / u64::from(shorter))
            .max(1) as u32
    };
    (scale(width), scale(height))
}

fn sample_points(side: u32, out_side: u32) -> Vec<usize> {
    let s = side as usize;
    let o = out_side as usize;
    let mut pts = Vec::with_capacity(o * SAMPLE_GRID);
    for idx in 0..o {
        let start = idx * s / o;
        let span = ((idx + 1) * s / o - start).max(1);
        for k in 0..SAMPLE_GRID {
            let p = start + (2 * k + 1) * span / (2 * SAMPLE_GRID);
            pts.push(p.min(s - 1));
        }
    }
    pts
}

fn separable_blur_pass(pixels: &mut [[u32; 4]], width: usize, height: usize, horizontal: bool) {
    let src = pixels.to_vec();
    for y in 0..height {
        for x in 0..width {
            let (before, after) = if horizontal {
                (
                    y * width + x.saturating_sub(1),
                    y * width + (x + 1).min(width - 1),
                )
            } else {
                (
                    y.saturating_sub(1) * width + x,
                    (y + 1).min(height - 1) * width + x,
                )
            };
            let here = y * width + x;
            for ch in 0..4 {
                pixels[here][ch] = (src[before][ch] + 2 * src[here][ch] + src[after][ch] + 2) / 4;
            }
        }
    }
}

fn shrunk_blurred_rgba(img: &RgbaImage, short_side: u32) -> Option<(u32, u32, Vec<[u32; 4]>)> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let (ow, oh) = target_dims(w, h, short_side);
    let xs = sample_points(w, ow);
    let ys = sample_points(h, oh);
    let count = (SAMPLE_GRID * SAMPLE_GRID) as u32;
    let mut pixels = Vec::with_capacity((ow * oh) as usize);

    for y_chunk in ys.as_chunks::<SAMPLE_GRID>().0 {
        for x_chunk in xs.as_chunks::<SAMPLE_GRID>().0 {
            let mut sum = [0_u32; 4];
            for &sy in y_chunk {
                for &sx in x_chunk {
                    let px = img.get_pixel(sx as u32, sy as u32).0;
                    for ch in 0..4 {
                        sum[ch] += u32::from(px[ch]);
                    }
                }
            }
            for total in &mut sum {
                *total = (*total + count / 2) / count;
            }
            pixels.push(sum);
        }
    }

    let (uw, uh) = (ow as usize, oh as usize);
    for _ in 0..2 {
        separable_blur_pass(&mut pixels, uw, uh, true);
        separable_blur_pass(&mut pixels, uw, uh, false);
    }
    Some((ow, oh, pixels))
}

/// Generate a darkened, heavily smoothed `32 px` short-side censor image preserving alpha.
pub fn generate_censor_copy(img: &RgbaImage) -> RgbaImage {
    let Some((w, h, pixels)) = shrunk_blurred_rgba(img, CENSOR_SHORT_SIDE) else {
        return img.clone();
    };
    let mut out = RgbaImage::new(w, h);
    for (idx, [r, g, b, a]) in pixels.into_iter().enumerate() {
        let darken = |ch: u32, tint: u32| {
            ((ch * (255 - CENSOR_COVER_ALPHA)) / 255
                + (tint * CENSOR_COVER_ALPHA * a) / (255 * 255))
                .min(255) as u8
        };
        let x = (idx as u32) % w;
        let y = (idx as u32) / w;
        out.put_pixel(
            x,
            y,
            Rgba([
                darken(r, CENSOR_SLATE_RGB[0]),
                darken(g, CENSOR_SLATE_RGB[1]),
                darken(b, CENSOR_SLATE_RGB[2]),
                a.min(255) as u8,
            ]),
        );
    }
    out
}

/// Generate a desaturated, softly blurred `96 px` short-side backdrop image preserving alpha.
pub fn generate_backdrop_copy(img: &RgbaImage) -> RgbaImage {
    let Some((w, h, pixels)) = shrunk_blurred_rgba(img, BACKDROP_SHORT_SIDE) else {
        return img.clone();
    };
    let mut out = RgbaImage::new(w, h);
    for (idx, [r, g, b, a]) in pixels.into_iter().enumerate() {
        let luma = (299 * r + 587 * g + 114 * b) / 1000;
        let desat = |ch: u32| {
            ((ch * (100 - BACKDROP_DESATURATE_PCT) + luma * BACKDROP_DESATURATE_PCT) / 100).min(255)
                as u8
        };
        let x = (idx as u32) % w;
        let y = (idx as u32) / w;
        out.put_pixel(x, y, Rgba([desat(r), desat(g), desat(b), a.min(255) as u8]));
    }
    out
}

/// Return path to cached WebP derivative for `source_path`, generating it lazily on miss.
pub fn get_or_create_preview_variant(
    source_path: &Path,
    cache_root: &Path,
    kind: PreviewVariantKind,
) -> Result<PathBuf, AppError> {
    let meta = fs::metadata(source_path)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut hasher = blake3::Hasher::new();
    hasher.update(source_path.to_string_lossy().as_bytes());
    hasher.update(&meta.len().to_le_bytes());
    hasher.update(&modified.to_le_bytes());
    hasher.update(kind.tag().as_bytes());
    let key = hasher.finalize().to_hex();

    let dir = variant_cache_dir(cache_root);
    let out_path = dir.join(format!("{key}.webp"));
    if out_path.is_file() {
        return Ok(out_path);
    }
    fs::create_dir_all(&dir)?;

    let decoded = crate::platform::images::decode_bounded_image_from_path(source_path)
        .map_err(|err| AppError::Io(format!("Failed to decode preview image: {err}")))?
        .to_rgba8();
    let variant = match kind {
        PreviewVariantKind::Censor => generate_censor_copy(&decoded),
        PreviewVariantKind::Backdrop => generate_backdrop_copy(&decoded),
    };
    let mut buf = Vec::new();
    variant
        .write_to(&mut std::io::Cursor::new(&mut buf), ImageFormat::WebP)
        .map_err(|err| AppError::Io(format!("Failed to encode variant WebP: {err}")))?;
    crate::platform::fs::atomic_file::atomic_write(&out_path, &buf)?;
    Ok(out_path)
}

/// Evict cached variant files older than `retention_days`.
pub fn prune_preview_variants(cache_root: &Path, retention_days: u64) -> usize {
    let dir = variant_cache_dir(cache_root);
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let max_age = Duration::from_secs(retention_days.saturating_mul(24 * 60 * 60));
    let now = SystemTime::now();
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let expired = fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|mtime| now.duration_since(mtime).ok())
            .is_some_and(|age| age > max_age);
        if expired && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba(rgba))
    }

    #[test]
    fn derivatives_preserve_aspect_ratio_and_alpha() {
        assert_eq!(
            generate_censor_copy(&solid(640, 360, [255, 255, 255, 255])).dimensions(),
            (57, 32)
        );
        assert_eq!(
            generate_censor_copy(&solid(1080, 1920, [255, 255, 255, 255])).dimensions(),
            (32, 57)
        );
        assert_eq!(
            generate_censor_copy(&solid(20, 10, [255, 255, 255, 255])).dimensions(),
            (20, 10)
        );
        let transparent = generate_censor_copy(&solid(64, 64, [0, 0, 0, 0]));
        assert!(transparent.pixels().all(|p| p.0 == [0, 0, 0, 0]));
    }

    #[test]
    fn censor_removes_high_contrast_detail_and_backdrop_keeps_grey() {
        let mut checker = RgbaImage::new(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let c = if (x + y) % 2 == 0 { 255 } else { 0 };
                checker.put_pixel(x, y, Rgba([c, c, c, 255]));
            }
        }
        let censored = generate_censor_copy(&checker);
        let min_r = censored.pixels().map(|p| p.0[0]).min().unwrap();
        let max_r = censored.pixels().map(|p| p.0[0]).max().unwrap();
        assert!(max_r - min_r <= 2, "{min_r}..={max_r}");

        let grey = generate_backdrop_copy(&solid(640, 360, [120, 120, 120, 255]));
        assert_eq!(grey.dimensions(), (171, 96));
        assert!(grey.pixels().all(|p| p.0 == [120, 120, 120, 255]));
    }
}
