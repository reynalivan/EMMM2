//! Phase 2 + V2 Stage 4: 3D-to-UV Semantic Anatomy Projection & `imageproc` Morphological Masking.
//!
//! - Uses `imageproc::distance_transform::euclidean_squared_distance_transform` for exact
//!   circular clearance halos (eliminating boxy square-dilation corner artifacts around irises)
//!   and `imageproc::region_labelling::connected_components` for fast 8-way UV island labeling.
//! - Generalizes 3D projection into a compact 128x128 `UvAnatomyMap` bitmask per texture
//!   (`UV_REGION_LEGS`, `UV_REGION_TORSO`, `UV_REGION_HEAD_HAIR`, `UV_REGION_WEAPON`) powered by
//!   `glam::Vec2` so Stocking stays strictly on legs, Skin Tan avoids weapon outliers, and
//!   Hair Recolor respects 3D head/hair geometry.

use super::types::{DrawAnatomyKind, ModProfile};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::body_shape::{
    bone_analyzer, is_combined_draw_vb_stride, BLEND_STRIDE, EFMI_BLEND_STRIDE,
};
use crate::modules::library::application::mod3d::head_anchor::compute_bone_clusters;
pub use crate::modules::library::application::mod3d::mesh_decoder::{
    f16_to_f32, infer_tc_uv_layout, read_uv_pair,
};
use crate::modules::library::application::mod3d::{
    resolve_mod_3d_manifest, Mod3dMeshDraw, Mod3dTextureRole,
};
use glam::Vec2;
use image::{imageops::FilterType, GrayImage, Luma};
use imageproc::distance_transform::euclidean_squared_distance_transform;
use imageproc::region_labelling::{connected_components, Connectivity};
use lru::LruCache;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

const MAX_CACHED_UV_MAPS: usize = 64;

fn uv_anatomy_cache() -> &'static Mutex<LruCache<String, Option<Arc<UvAnatomyMap>>>> {
    static CACHE: OnceLock<Mutex<LruCache<String, Option<Arc<UvAnatomyMap>>>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(MAX_CACHED_UV_MAPS).expect("nonzero uv cache cap"),
        ))
    })
}

pub(super) fn invalidate_uv_anatomy_cache(mod_root: Option<&Path>) {
    let Ok(mut guard) = uv_anatomy_cache().lock() else {
        return;
    };
    let Some(root) = mod_root else {
        guard.clear();
        return;
    };
    let needle = root
        .canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .to_ascii_lowercase();
    let stale: Vec<String> = guard
        .iter()
        .filter(|&(k, _)| k.contains(&needle))
        .map(|(k, _)| k.clone())
        .collect();
    for k in stale {
        guard.pop(&k);
    }
}

/// Bit flags stored per texel in `UvAnatomyMap`.
pub const UV_REGION_LEGS: u8 = 1 << 0;
pub const UV_REGION_TORSO: u8 = 1 << 1;
pub const UV_REGION_HEAD_HAIR: u8 = 1 << 2;
pub const UV_REGION_WEAPON: u8 = 1 << 3;
/// Feet / shoes / ankle-boots region (`< 9.5%` character height) excluded from bare-leg stockings.
pub const UV_REGION_FEET_SHOES: u8 = 1 << 4;
/// Lower-head / neck / jaw / ear transition band (`Beidou`, `Zhongli`, `Albedo`, `Kuki`, etc.).
pub const UV_REGION_NECK_EARS: u8 = 1 << 5;
/// Outer cloth / sock / leg-warmer / swimsuit shell detected `2.5..22mm` outside skin via `parry3d`.
pub const UV_REGION_OUTER_CLOTH: u8 = 1 << 6;

const ANATOMY_MAP_DIM: u32 = 128;
const MAX_ANATOMY_MAP_LONG_DIM: u32 = 384;

/// Computes aspect-proportional UV projection grid dimensions so ultra-wide Natlan atlases
/// (`6144x2048` 3:1 `JahodaBodyA`) preserve 3x horizontal precision (`384x128`) instead of
/// squashing the hair panel into 21 texels, while square sheets stay at `128x128`.
fn compute_anatomy_grid_dims(profile: Option<&ModProfile>, target_tex_rel: &str) -> (u32, u32) {
    let Some(entry) = profile.and_then(|p| p.find_texture(target_tex_rel)) else {
        return (ANATOMY_MAP_DIM, ANATOMY_MAP_DIM);
    };
    let (tw, th) = (entry.width, entry.height);
    if tw == 0 || th == 0 || tw == th {
        return (ANATOMY_MAP_DIM, ANATOMY_MAP_DIM);
    }
    if tw > th {
        let gw = (((ANATOMY_MAP_DIM as f32) * (tw as f32 / th as f32)).round() as u32)
            .clamp(ANATOMY_MAP_DIM, MAX_ANATOMY_MAP_LONG_DIM);
        (gw, ANATOMY_MAP_DIM)
    } else {
        let gh = (((ANATOMY_MAP_DIM as f32) * (th as f32 / tw as f32)).round() as u32)
            .clamp(ANATOMY_MAP_DIM, MAX_ANATOMY_MAP_LONG_DIM);
        (ANATOMY_MAP_DIM, gh)
    }
}

/// Compact 128x128 bitmask mapping 2D UV texels to 3D anatomical regions.
#[derive(Debug, Clone)]
pub struct UvAnatomyMap {
    pub width: u32,
    pub height: u32,
    pub flags: Vec<u8>,
}

impl UvAnatomyMap {
    /// Extracts an Euclidean-dilated `0..=255` mask resized to `(target_w, target_h)` for a
    /// specific region bit (`UV_REGION_*`). Returns `None` if fewer than 12 texels carry `bit`.
    pub fn region_mask(&self, bit: u8, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
        let mut hits = 0_usize;
        let raw: Vec<u8> = self
            .flags
            .iter()
            .map(|&f| {
                if (f & bit) != 0 {
                    hits += 1;
                    255
                } else {
                    0
                }
            })
            .collect();
        if hits < 12 {
            return None;
        }
        let radius = ((self.width.max(self.height) as f32) * 0.018).clamp(1.5, 4.0);
        let dilated = dilate_mask_euclidean(&raw, self.width, self.height, radius);
        if self.width == target_w && self.height == target_h {
            return Some(dilated);
        }
        let img = GrayImage::from_raw(self.width, self.height, dilated)?;
        let resized = image::imageops::resize(&img, target_w, target_h, FilterType::Triangle);
        Some(resized.into_raw())
    }

    /// Returns a `0..=255` mask that is `0` on `exclude_bit` texels (only when those texels do
    /// not also carry `keep_bits`) and `255` everywhere else. Returns `None` if no texels match.
    pub fn exclude_only_mask(
        &self,
        exclude_bit: u8,
        keep_bits: u8,
        target_w: u32,
        target_h: u32,
    ) -> Option<Vec<u8>> {
        let mut excl_hits = 0_usize;
        let raw_excl: Vec<u8> = self
            .flags
            .iter()
            .map(|&f| {
                if (f & exclude_bit) != 0 && (f & keep_bits) == 0 {
                    excl_hits += 1;
                    255
                } else {
                    0
                }
            })
            .collect();
        if excl_hits < 8 {
            return None;
        }
        let dilated = dilate_mask_euclidean(&raw_excl, self.width, self.height, 1.5);
        let inverted: Vec<u8> = dilated
            .into_iter()
            .map(|v| 255_u8.saturating_sub(v))
            .collect();
        if self.width == target_w && self.height == target_h {
            return Some(inverted);
        }
        let img = GrayImage::from_raw(self.width, self.height, inverted)?;
        let resized = image::imageops::resize(&img, target_w, target_h, FilterType::Triangle);
        Some(resized.into_raw())
    }

    /// Returns a `0..=255` mask strictly covering legs/thighs (`UV_REGION_LEGS`) while keeping
    /// feet/shoes, torso/arms, and head/hair zeroed so bare-leg stockings stop cleanly above boots
    /// and never bleed onto adjacent arm UV islands (`SRMI Yukong`, `Robin`).
    pub fn legs_above_shoes_mask(&self, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
        let non_legs = UV_REGION_FEET_SHOES | UV_REGION_TORSO | UV_REGION_HEAD_HAIR;
        let mut hits = 0_usize;
        let raw: Vec<u8> = self
            .flags
            .iter()
            .map(|&f| {
                if (f & UV_REGION_LEGS) != 0 && (f & non_legs) == 0 {
                    hits += 1;
                    255
                } else {
                    0
                }
            })
            .collect();
        let fallback_only_shoes = hits < 12;
        let seed_raw = if fallback_only_shoes {
            let mut sh_hits = 0_usize;
            let v: Vec<u8> = self
                .flags
                .iter()
                .map(|&f| {
                    if (f & UV_REGION_LEGS) != 0 && (f & UV_REGION_FEET_SHOES) == 0 {
                        sh_hits += 1;
                        255
                    } else {
                        0
                    }
                })
                .collect();
            if sh_hits < 12 {
                return self.region_mask(UV_REGION_LEGS, target_w, target_h);
            }
            v
        } else {
            raw
        };
        let radius = ((self.width.max(self.height) as f32) * 0.014).clamp(1.0, 2.5);
        let mut dilated = dilate_mask_euclidean(&seed_raw, self.width, self.height, radius);
        let clip_bits = if fallback_only_shoes {
            UV_REGION_FEET_SHOES
        } else {
            non_legs
        };
        for (dst, &f) in dilated.iter_mut().zip(self.flags.iter()) {
            if (f & clip_bits) != 0 && (f & UV_REGION_LEGS) == 0 {
                *dst = 0;
            }
        }
        if self.width == target_w && self.height == target_h {
            return Some(dilated);
        }
        let img = GrayImage::from_raw(self.width, self.height, dilated)?;
        let resized = image::imageops::resize(&img, target_w, target_h, FilterType::Triangle);
        Some(resized.into_raw())
    }

    /// Returns a `0..=255` mask strictly covering pure leg-only cloth/tights texels
    /// (`UV_REGION_LEGS` with zero `UV_REGION_TORSO`, `UV_REGION_FEET_SHOES`, or `UV_REGION_HEAD_HAIR`)
    /// so `Auto` stocking never darkens one-piece bodysuits or dresses (`ZZMI Miyabi`).
    pub fn pure_leg_cloth_mask(&self, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
        let excl = UV_REGION_FEET_SHOES | UV_REGION_TORSO | UV_REGION_HEAD_HAIR;
        let mut hits = 0_usize;
        let raw: Vec<u8> = self
            .flags
            .iter()
            .map(|&f| {
                if (f & UV_REGION_LEGS) != 0 && (f & excl) == 0 {
                    hits += 1;
                    255
                } else {
                    0
                }
            })
            .collect();
        if hits < 18 {
            return None;
        }
        let radius = ((self.width.max(self.height) as f32) * 0.012).clamp(1.0, 2.5);
        let mut dilated = dilate_mask_euclidean(&raw, self.width, self.height, radius);
        for (dst, &f) in dilated.iter_mut().zip(self.flags.iter()) {
            if (f & excl) != 0 && (f & UV_REGION_LEGS) == 0 {
                *dst = 0;
            }
        }
        if self.width == target_w && self.height == target_h {
            return Some(dilated);
        }
        let img = GrayImage::from_raw(self.width, self.height, dilated)?;
        let resized = image::imageops::resize(&img, target_w, target_h, FilterType::Triangle);
        Some(resized.into_raw())
    }

    /// Returns a `0..=255` mask strictly covering pure Head/Hair texels (`UV_REGION_HEAD_HAIR`
    /// excluding torso, legs, feet/shoes, and weapons) so shared Natlan `*Body*` atlases
    /// (`Citlali`, `Jahoda`) can recolor hair with zero bleed onto body/legs/clothes.
    pub fn head_hair_only_mask(&self, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
        let non_hair = UV_REGION_TORSO | UV_REGION_LEGS | UV_REGION_FEET_SHOES | UV_REGION_WEAPON;
        let mut hits = 0_usize;
        let raw: Vec<u8> = self
            .flags
            .iter()
            .map(|&f| {
                if (f & UV_REGION_HEAD_HAIR) != 0 && (f & non_hair) == 0 {
                    hits += 1;
                    255
                } else {
                    0
                }
            })
            .collect();
        if hits < 20 {
            return None;
        }
        let radius = ((self.width.max(self.height) as f32) * 0.015).clamp(1.2, 3.0);
        let mut dilated = dilate_mask_euclidean(&raw, self.width, self.height, radius);
        for (dst, &f) in dilated.iter_mut().zip(self.flags.iter()) {
            if (f & non_hair) != 0 && (f & UV_REGION_HEAD_HAIR) == 0 {
                *dst = 0;
            }
        }
        if self.width == target_w && self.height == target_h {
            return Some(dilated);
        }
        let img = GrayImage::from_raw(self.width, self.height, dilated)?;
        let resized = image::imageops::resize(&img, target_w, target_h, FilterType::Triangle);
        Some(resized.into_raw())
    }

    /// Returns a `0..=255` mask isolating the anatomical neck / ear / jaw band (`UV_REGION_NECK_EARS`)
    /// so GIMI `*HeadDiffuse.dds` can tan ears & upper necks without ever touching hair strands.
    pub fn neck_ears_mask(&self, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
        self.region_mask(UV_REGION_NECK_EARS, target_w, target_h)
    }

    /// Returns a `0..=255` keep-mask zeroing out `parry3d`-detected outer cloth/sock shells
    /// (`UV_REGION_OUTER_CLOTH`) that float `2.5..22mm` outside an inner bare-skin layer.
    pub fn exclude_outer_cloth_mask(&self, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
        self.exclude_only_mask(UV_REGION_OUTER_CLOTH, 0, target_w, target_h)
    }
}

/// Expands a binary mask (`0` or `> 0`) by exact circular Euclidean radius `radius_px`
/// using `imageproc`'s linear-time Felzenszwalb-Huttenlocher squared distance transform.
pub fn dilate_mask_euclidean(src: &[u8], w: u32, h: u32, radius_px: f32) -> Vec<u8> {
    let total = (w as usize).saturating_mul(h as usize);
    if total == 0 || src.len() != total {
        return src.to_vec();
    }
    if radius_px <= 0.0 || !src.iter().any(|&v| v > 0) {
        return src.to_vec();
    }
    let Some(gray) = GrayImage::from_raw(w, h, src.to_vec()) else {
        return src.to_vec();
    };
    let dt = euclidean_squared_distance_transform(&gray);
    let r2 = (radius_px * radius_px) as f64;
    let mut out = vec![0_u8; total];
    for (dst, px) in out.iter_mut().zip(dt.pixels()) {
        if px.0[0] <= r2 {
            *dst = 255;
        }
    }
    out
}

/// Computes a smooth C1-feathered mask (`255` inside `inner_r`, smoothly fading to `0` at `outer_r`).
pub fn feather_mask_euclidean(src: &[u8], w: u32, h: u32, inner_r: f32, outer_r: f32) -> Vec<u8> {
    let total = (w as usize).saturating_mul(h as usize);
    if total == 0 || src.len() != total || !src.iter().any(|&v| v > 0) {
        return vec![0_u8; total];
    }
    let Some(gray) = GrayImage::from_raw(w, h, src.to_vec()) else {
        return vec![0_u8; total];
    };
    let dt = euclidean_squared_distance_transform(&gray);
    let in_r = inner_r.max(0.0);
    let out_r = outer_r.max(in_r + 0.5);
    let span = out_r - in_r;
    let mut out = vec![0_u8; total];
    for (dst, px) in out.iter_mut().zip(dt.pixels()) {
        let d = px.0[0].sqrt() as f32;
        if d <= in_r {
            *dst = 255;
        } else if d < out_r {
            let t = ((d - in_r) / span).clamp(0.0, 1.0);
            let s = 1.0 - t * t * (3.0 - 2.0 * t);
            *dst = (s * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Labels 8-connected foreground UV islands (`mask > 0`) via `imageproc::region_labelling`,
/// returning `(labels_per_pixel, max_label)`. Background pixels receive `0`.
pub fn label_uv_islands(mask: &[u8], w: u32, h: u32) -> (Vec<u32>, u32) {
    let total = (w as usize).saturating_mul(h as usize);
    if total == 0 || mask.len() != total {
        return (vec![0_u32; total], 0);
    }
    let binary: Vec<u8> = mask.iter().map(|&v| if v > 0 { 255 } else { 0 }).collect();
    let Some(gray) = GrayImage::from_raw(w, h, binary) else {
        return (vec![0_u32; total], 0);
    };
    let labeled = connected_components(&gray, Connectivity::Eight, Luma([0_u8]));
    let mut out = Vec::with_capacity(total);
    let mut max_id = 0_u32;
    for px in labeled.pixels() {
        let id = px.0[0];
        if id > max_id {
            max_id = id;
        }
        out.push(id);
    }
    (out, max_id)
}

fn read_f32_le(buf: &[u8], off: usize) -> Option<f32> {
    let b: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(f32::from_le_bytes(b))
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let b: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(b))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(b))
}

fn draw_binds_texture(draw: &Mod3dMeshDraw, target_rel: &str) -> bool {
    let norm = |s: &str| {
        s.trim()
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_ascii_lowercase()
    };
    let tn = norm(target_rel);
    let tb = tn.rsplit('/').next().unwrap_or(&tn);
    draw.textures.iter().any(|t| {
        if !matches!(
            t.role,
            Mod3dTextureRole::Diffuse | Mod3dTextureRole::LightMap | Mod3dTextureRole::MaterialMap
        ) {
            return false;
        }
        let rn = norm(&t.rel_path);
        let rb = rn.rsplit('/').next().unwrap_or(&rn);
        rn == tn || rb == tb
    })
}

fn rasterize_tri_flag(
    out: &mut [u8],
    w: usize,
    h: usize,
    uv0: Vec2,
    uv1: Vec2,
    uv2: Vec2,
    bit: u8,
) {
    let max_x_f = (w.saturating_sub(1)) as f32;
    let max_y_f = (h.saturating_sub(1)) as f32;
    let to_px = |uv: Vec2| {
        Vec2::new(
            uv.x.rem_euclid(1.0) * max_x_f,
            uv.y.rem_euclid(1.0) * max_y_f,
        )
    };
    let p0 = to_px(uv0);
    let p1 = to_px(uv1);
    let p2 = to_px(uv2);
    let min_p = p0.min(p1).min(p2);
    let max_p = p0.max(p1).max(p2);
    if (max_p.x - min_p.x) > w as f32 * 0.45 || (max_p.y - min_p.y) > h as f32 * 0.45 {
        return;
    }
    let min_x = (min_p.x.floor() as isize - 1).clamp(0, w as isize - 1) as usize;
    let max_x = (max_p.x.ceil() as isize + 1).clamp(0, w as isize - 1) as usize;
    let min_y = (min_p.y.floor() as isize - 1).clamp(0, h as isize - 1) as usize;
    let max_y = (max_p.y.ceil() as isize + 1).clamp(0, h as isize - 1) as usize;
    let area = (p1.x - p0.x) * (p2.y - p0.y) - (p2.x - p0.x) * (p1.y - p0.y);
    if area.abs() < 1e-4 {
        return;
    }
    let inv = 1.0 / area;
    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        let row = y * w;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let w0 = ((p1.x - px) * (p2.y - py) - (p2.x - px) * (p1.y - py)) * inv;
            let w1 = ((p2.x - px) * (p0.y - py) - (p0.x - px) * (p2.y - py)) * inv;
            let w2 = 1.0 - w0 - w1;
            if w0 >= -0.02 && w1 >= -0.02 && w2 >= -0.02 {
                out[row + x] |= bit;
            }
        }
    }
}

/// Projects all 3D triangles bound to `target_tex_rel` onto a compact 128x128 UV bitmask
/// classifying every UV texel into `UV_REGION_LEGS`, `UV_REGION_TORSO`, `UV_REGION_HEAD_HAIR`,
/// and `UV_REGION_WEAPON`. Results are memoized in a bounded LRU cache keyed by canonical root,
/// target texture, game type, and `ModProfile` fingerprint to eliminate mega-pack O(N^2) re-reads.
pub fn project_uv_anatomy_map(
    mod_root: &Path,
    target_tex_rel: &str,
    game_type: GameType,
    profile: Option<&ModProfile>,
) -> Option<UvAnatomyMap> {
    let canon_root = mod_root
        .canonicalize()
        .unwrap_or_else(|_| mod_root.to_path_buf());
    let fp = profile
        .map(|p| p.fingerprint.clone())
        .or_else(|| {
            super::profile_mod(mod_root, game_type)
                .ok()
                .map(|p| p.fingerprint.clone())
        })
        .unwrap_or_default();
    let cache_key = format!(
        "{:?}::{}::{}::{}",
        game_type,
        canon_root.to_string_lossy().to_ascii_lowercase(),
        target_tex_rel.replace('\\', "/").to_ascii_lowercase(),
        fp
    );
    if let Ok(mut guard) = uv_anatomy_cache().lock() {
        if let Some(hit) = guard.get(&cache_key) {
            return hit.as_deref().cloned();
        }
    }
    let computed = project_uv_anatomy_map_uncached(mod_root, target_tex_rel, game_type, profile);
    if let Ok(mut guard) = uv_anatomy_cache().lock() {
        guard.put(cache_key, computed.clone().map(Arc::new));
    }
    computed
}

fn project_uv_anatomy_map_uncached(
    mod_root: &Path,
    target_tex_rel: &str,
    game_type: GameType,
    profile: Option<&ModProfile>,
) -> Option<UvAnatomyMap> {
    let manifest = resolve_mod_3d_manifest(mod_root, game_type).ok()?;
    let is_z_up = matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi);
    let (grid_w, grid_h) = compute_anatomy_grid_dims(profile, target_tex_rel);
    let w_usize = grid_w as usize;
    let h_usize = grid_h as usize;
    let mut flags = vec![0_u8; w_usize * h_usize];
    let mut projected_tris = 0_usize;

    let tex_anatomy = profile
        .map(|p| p.texture_anatomy(target_tex_rel))
        .unwrap_or(DrawAnatomyKind::Unknown);

    for draw in &manifest.draws {
        if !draw_binds_texture(draw, target_tex_rel) {
            continue;
        }
        let (Some(vb_ref), Some(ib_ref)) = (&draw.vertex_buffer, &draw.index_buffer) else {
            continue;
        };
        let vb_stride = vb_ref.stride.unwrap_or(40) as usize;
        if vb_stride < 12 {
            continue;
        }
        let Ok(vb) = std::fs::read(mod_root.join(&vb_ref.rel_path)) else {
            continue;
        };
        let Ok(ib) = std::fs::read(mod_root.join(&ib_ref.rel_path)) else {
            continue;
        };
        let vcount = vb.len() / vb_stride;
        if vcount < 24 {
            continue;
        }

        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut core_xs: Vec<f32> = Vec::with_capacity(512);
        let mut core_zs: Vec<f32> = Vec::with_capacity(512);
        for vi in (0..vcount).step_by((vcount / 1024).max(1)) {
            let off = vi * vb_stride;
            if let (Some(rx), Some(ry), Some(rz)) = (
                read_f32_le(&vb, off),
                read_f32_le(&vb, off + 4),
                read_f32_le(&vb, off + 8),
            ) {
                let [x, y, z] = super::mesh_topology::to_canonical_pos([rx, ry, rz], is_z_up);
                if x.is_finite() && y.is_finite() && z.is_finite() && y.abs() < 200.0 {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    if x.abs() <= 0.25 {
                        core_xs.push(x);
                        core_zs.push(z);
                    }
                }
            }
        }
        let height = max_y - min_y;
        if !height.is_finite() || height < 0.08 {
            continue;
        }
        // Compute spine `(mid_x, mid_z)` from median core vertices (immune to asymmetric tails,
        // wings, or side ribbons on `SRMI Yukong` & `Robin`).
        let mid_x = if core_xs.len() >= 12 {
            core_xs.sort_by(|a, b| a.total_cmp(b));
            let med = core_xs[core_xs.len() / 2];
            if med.abs() <= 0.06 {
                0.0
            } else {
                med
            }
        } else {
            0.0
        };
        let mid_z = if core_zs.len() >= 12 {
            core_zs.sort_by(|a, b| a.total_cmp(b));
            core_zs[core_zs.len() / 2]
        } else {
            0.0
        };
        let sec_low = draw.section_name.to_ascii_lowercase();
        let draw_is_weapon = tex_anatomy == DrawAnatomyKind::Weapon
            || sec_low.contains("weapon")
            || sec_low.contains("sword")
            || sec_low.contains("lance")
            || sec_low.contains("gun");
        // Check explicit non-head draw labels BEFORE texture-level anatomy so a `LegsA` or `Dress`
        // draw that shares a `*Hair*` texture (`ZZMI Miyabi LegsA -> HairADiffuse`) is never stamped
        // as `UV_REGION_HEAD_HAIR`.
        let draw_is_explicit_legs = sec_low.contains("leg")
            || sec_low.contains("thigh")
            || sec_low.contains("sock")
            || sec_low.contains("shoe")
            || sec_low.contains("boot")
            || sec_low.contains("foot");
        let draw_is_explicit_body_cloth = sec_low.contains("body")
            || sec_low.contains("dress")
            || sec_low.contains("cloth")
            || sec_low.contains("skirt")
            || sec_low.contains("bikini")
            || sec_low.contains("jacket")
            || sec_low.contains("coat")
            || sec_low.contains("shirt")
            || sec_low.contains("hat");
        let vb_low = vb_ref.rel_path.replace('\\', "/").to_ascii_lowercase();
        let tex_low = target_tex_rel.replace('\\', "/").to_ascii_lowercase();
        let zzmi_isolated_head_mesh = game_type == GameType::Zzmi
            && min_y >= 0.65
            && !sec_low.contains("face")
            && !vb_low.contains("face")
            && !tex_low.contains("face")
            && (sec_low.contains("head")
                || vb_low.starts_with("head/")
                || vb_low.contains("/head/")
                || vb_low.starts_with("hair/")
                || vb_low.contains("/hair/")
                || tex_low.starts_with("head/")
                || tex_low.contains("/head/")
                || tex_low.starts_with("hair/")
                || tex_low.contains("/hair/"));
        // Combined EFMI upper-body+hair mega-atlases (`Ardelia` `278e343e` `Y=[0.895..1.697]`,
        // `height=0.802m`) carry outstretched arms & torso alongside hair — do NOT let
        // texture-level `HeadHair`/`Face` force `draw_is_head = true`, so hair is cleanly isolated
        // via `yc >= head_y_lo` without ever stamping arms/chest as `UV_REGION_HEAD_HAIR`.
        let efmi_combined_upper_body = game_type == GameType::Efmi && height >= 0.65;
        let draw_is_head = zzmi_isolated_head_mesh
            || (!draw_is_explicit_legs
                && !draw_is_explicit_body_cloth
                && (sec_low.contains("hair")
                    || sec_low.contains("bang")
                    || (matches!(game_type, GameType::Gimi | GameType::Himi)
                        && sec_low.contains("head")
                        && !sec_low.contains("face"))
                    || (!efmi_combined_upper_body
                        && (tex_anatomy == DrawAnatomyKind::HeadHair
                            || tex_anatomy == DrawAnatomyKind::Face))));

        let sample_verts: Vec<usize> = (0..vcount).step_by((vcount / 48).max(1)).take(48).collect();
        let tc_opt = if let Some(tc_ref) = draw.texcoord_buffer.as_ref() {
            std::fs::read(mod_root.join(&tc_ref.rel_path))
                .ok()
                .and_then(|bytes| {
                    let stride = tc_ref.stride.map(|s| s as usize).or_else(|| {
                        bytes
                            .len()
                            .is_multiple_of(vcount)
                            .then_some(bytes.len() / vcount)
                    })?;
                    if stride < 4 || bytes.len() < vcount * stride {
                        return None;
                    }
                    let (uv_off, is_f16) = infer_tc_uv_layout(&bytes, stride, &sample_verts)?;
                    Some((bytes, stride, uv_off, is_f16))
                })
        } else if vb_stride >= 52 {
            // Combined DrawVB (`84 / 92 / 96 / 100`): probe inline Texcoord at bytes 40..vb_stride.
            infer_tc_uv_layout(&vb, vb_stride, &sample_verts)
                .map(|(uv_off, is_f16)| (vb.clone(), vb_stride, uv_off, is_f16))
        } else {
            None
        };
        let Some((tc, tc_stride, uv_off, is_f16)) = tc_opt else {
            continue;
        };

        let is_r16 = ib_ref
            .format
            .as_deref()
            .is_some_and(|f| f.to_ascii_uppercase().contains("R16"));
        let elem = if is_r16 { 2 } else { 4 };
        let total_avail = ib.len() / elem;
        let start = draw.start_index as usize;
        let count = draw
            .index_count
            .map(|c| c as usize)
            .unwrap_or_else(|| total_avail.saturating_sub(start))
            .min(total_avail.saturating_sub(start));
        let tri_count = count / 3;
        let base_v = draw.base_vertex;

        let read_idx = |pos: usize| -> Option<usize> {
            let raw_i = if is_r16 {
                read_u16_le(&ib, pos * 2)? as i64
            } else {
                read_u32_le(&ib, pos * 4)? as i64
            };
            let shifted = raw_i + base_v as i64;
            (shifted >= 0 && (shifted as usize) < vcount).then_some(shifted as usize)
        };
        let read_xyz = |vi: usize| -> Option<[f32; 3]> {
            let off = vi * vb_stride;
            let rx = read_f32_le(&vb, off)?;
            let ry = read_f32_le(&vb, off + 4)?;
            let rz = read_f32_le(&vb, off + 8)?;
            Some(super::mesh_topology::to_canonical_pos(
                [rx, ry, rz],
                is_z_up,
            ))
        };
        let read_uv = |vi: usize| -> Option<Vec2> {
            let [u, v] = read_uv_pair(&tc, vi, tc_stride, uv_off, is_f16)?;
            Some(Vec2::new(u, v))
        };

        let leg_y_hi = min_y + height * 0.54;
        let foot_y_hi = min_y + height * 0.095;
        // When an upper-body+hair mesh starts above the knees (`min_y >= 0.45`, e.g. `EFMI Ardelia`
        // `278e343e` `Y=[0.895..1.697]`, hair sub-draw `Y=[1.462..1.697]`), use standing crown
        // stature (`max_y * 0.855 ≈ 1.451m`) instead of `min_y + height * 0.865` (`1.589m`) so
        // hair locks above the neck are cleanly separated from arms/torso.
        let head_y_lo = if min_y >= 0.45 && max_y >= 1.48 {
            max_y * 0.855
        } else {
            min_y + height * 0.865
        };
        let is_isolated_head_mesh = !draw_is_weapon
            && !draw_is_explicit_legs
            && !draw_is_explicit_body_cloth
            && min_y >= 1.15
            && max_y >= 1.45
            && (0.14..0.65).contains(&height);
        let upper_leg_x_max = (height * 0.122).clamp(0.14, 0.205);
        let lower_leg_x_max = (height * 0.155).clamp(0.16, 0.25);
        let is_full_body_vb = height >= 1.10 && min_y < 0.25;

        // V5 `parry3d` Outer-Cloth / Sock Layer Detection: raycast inward `2.5..22mm` along vertex
        // normals on non-head body draws (`64..=30k` tris) using ONLY the vertices actually indexed
        // by this draw (prevents `O(draws * full_vb)` blowup on 179-draw mega-toggle mods like Citlali/Klee).
        let outer_cloth_flags: Option<Vec<bool>> = if !draw_is_head
            && !draw_is_weapon
            && vb_stride >= 24
            && (64..=30_000).contains(&tri_count)
            && vcount <= 95_000
        {
            let mut local_map = vec![u32::MAX; vcount];
            let mut local_pos: Vec<[f32; 3]> = Vec::new();
            let mut local_nrm: Vec<[f32; 3]> = Vec::new();
            let mut local_tris: Vec<[u32; 3]> = Vec::with_capacity(tri_count);
            let mut valid_nrm = 0_usize;

            let mut intern_v = |vi: usize| -> u32 {
                let existing = local_map[vi];
                if existing != u32::MAX {
                    return existing;
                }
                let off = vi * vb_stride;
                let px = read_f32_le(&vb, off).unwrap_or(0.0);
                let py = read_f32_le(&vb, off + 4).unwrap_or(0.0);
                let pz = read_f32_le(&vb, off + 8).unwrap_or(0.0);
                let nx = read_f32_le(&vb, off + 12).unwrap_or(0.0);
                let ny = read_f32_le(&vb, off + 16).unwrap_or(0.0);
                let nz = read_f32_le(&vb, off + 20).unwrap_or(0.0);
                let cp = super::mesh_topology::to_canonical_pos([px, py, pz], is_z_up);
                let cn = super::mesh_topology::to_canonical_pos([nx, ny, nz], is_z_up);
                let n2 = cn[0] * cn[0] + cn[1] * cn[1] + cn[2] * cn[2];
                if n2.is_finite() && n2 > 0.25 {
                    valid_nrm += 1;
                }
                let id = local_pos.len() as u32;
                local_pos.push(cp);
                local_nrm.push(cn);
                local_map[vi] = id;
                id
            };

            for t in 0..tri_count {
                let base = start + t * 3;
                if let (Some(i0), Some(i1), Some(i2)) =
                    (read_idx(base), read_idx(base + 1), read_idx(base + 2))
                {
                    let a = intern_v(i0);
                    let b = intern_v(i1);
                    let c = intern_v(i2);
                    local_tris.push([a, b, c]);
                }
            }
            if !local_pos.is_empty() && valid_nrm * 4 >= local_pos.len() {
                super::mesh_topology::build_canonical_trimesh(&local_pos, &local_tris).map(|tm| {
                    let local_flags = super::mesh_topology::probe_outer_cloth_vertices(
                        &tm, &local_pos, &local_nrm,
                    );
                    let mut full_flags = vec![false; vcount];
                    for (vi, &lid) in local_map.iter().enumerate() {
                        if lid != u32::MAX {
                            full_flags[vi] = local_flags[lid as usize];
                        }
                    }
                    full_flags
                })
            } else {
                None
            }
        } else {
            None
        };

        // V6 Blend-Bone Forehead Accessory Separation (`GIMI Jahoda` bone=98 forehead goggles vs
        // bone=7/99..105 trailing hair): identify rigid anterior forehead accessory bones on
        // shared `*Body*` draws so goggles/visors/glasses are NEVER stamped as `UV_REGION_HEAD_HAIR`.
        let mut draw_vertex_dom_bone: Option<Vec<u16>> = None;
        let mut forehead_accessory_bones: HashSet<u16> = HashSet::new();
        if draw_is_explicit_body_cloth && height >= 0.65 && tri_count >= 16 {
            let blend_loaded: Option<(Vec<u8>, usize, Option<usize>)> =
                if let Some(ref b_ref) = draw.blend_buffer {
                    std::fs::read(mod_root.join(&b_ref.rel_path))
                        .ok()
                        .and_then(|bytes| {
                            let stride = b_ref
                                .stride
                                .map(|s| s as usize)
                                .filter(|&s| s == BLEND_STRIDE || s == EFMI_BLEND_STRIDE)
                                .or_else(|| {
                                    let exact = bytes.len() / vcount;
                                    if bytes.len().is_multiple_of(vcount)
                                        && (exact == BLEND_STRIDE || exact == EFMI_BLEND_STRIDE)
                                    {
                                        Some(exact)
                                    } else if bytes.len() >= vcount * BLEND_STRIDE {
                                        Some(BLEND_STRIDE)
                                    } else if bytes.len() >= vcount * EFMI_BLEND_STRIDE {
                                        Some(EFMI_BLEND_STRIDE)
                                    } else {
                                        None
                                    }
                                })?;
                            (bytes.len() >= vcount * stride).then_some((bytes, stride, None))
                        })
                } else if is_combined_draw_vb_stride(vb_stride) {
                    bone_analyzer::detect_embedded_blend_offset(&vb, vb_stride)
                        .map(|off| (Vec::new(), BLEND_STRIDE, Some(off)))
                } else {
                    None
                };

            if let Some((b_bytes, b_stride, embedded_off)) = blend_loaded {
                let mut seen = vec![false; vcount];
                let mut dom_bones = vec![u16::MAX; vcount];
                let mut b_pts: Vec<[f32; 3]> = Vec::new();
                let mut b_ws: Vec<[f32; 4]> = Vec::new();
                let mut b_ids: Vec<[u16; 4]> = Vec::new();
                for t in 0..tri_count {
                    let base = start + t * 3;
                    for k in 0..3 {
                        let Some(vi) = read_idx(base + k) else {
                            continue;
                        };
                        if seen[vi] {
                            continue;
                        }
                        seen[vi] = true;
                        let Some(p) = read_xyz(vi) else {
                            continue;
                        };
                        let (ws, bs) = if let Some(off) = embedded_off {
                            let boff = vi * vb_stride + off;
                            if boff + BLEND_STRIDE > vb.len() {
                                continue;
                            }
                            bone_analyzer::read_blend_weights_and_ids(
                                &vb[boff..boff + BLEND_STRIDE],
                                0,
                                BLEND_STRIDE,
                            )
                        } else {
                            bone_analyzer::read_blend_weights_and_ids(&b_bytes, vi, b_stride)
                        };
                        let ids = [
                            bs[0].clamp(0, u16::MAX as i32) as u16,
                            bs[1].clamp(0, u16::MAX as i32) as u16,
                            bs[2].clamp(0, u16::MAX as i32) as u16,
                            bs[3].clamp(0, u16::MAX as i32) as u16,
                        ];
                        let mut best_w = 0.0_f32;
                        let mut best_b = u16::MAX;
                        for slot in 0..4 {
                            if ws[slot] > best_w {
                                best_w = ws[slot];
                                best_b = ids[slot];
                            }
                        }
                        if best_w >= 0.45 {
                            dom_bones[vi] = best_b;
                        }
                        b_pts.push(p);
                        b_ws.push(ws);
                        b_ids.push(ids);
                    }
                }
                let clusters = compute_bone_clusters(&b_pts, &b_ws, &b_ids, 0.45, 8);
                for cl in clusters {
                    // Compact anterior upper-forehead accessory bone (goggles/visor/glasses):
                    // sits strictly high above face socket (`min_y >= 0.845 H`), compact vertically
                    // (`span_y <= 0.125m`), and strictly anterior (`min_z >= mid_z - 0.010`,
                    // `center_z >= mid_z + 0.035`), never wrapping behind the head like hair.
                    let is_forehead_accessory = cl.min[1] >= min_y + height * 0.845
                        && cl.span_y() <= 0.125
                        && cl.min[2] >= mid_z - 0.010
                        && cl.center[2] >= mid_z + 0.035;
                    if is_forehead_accessory {
                        forehead_accessory_bones.insert(cl.bone_id);
                    }
                }
                if !forehead_accessory_bones.is_empty() {
                    draw_vertex_dom_bone = Some(dom_bones);
                }
            }
        }

        for t in 0..tri_count {
            let base = start + t * 3;
            let (Some(i0), Some(i1), Some(i2)) =
                (read_idx(base), read_idx(base + 1), read_idx(base + 2))
            else {
                continue;
            };
            let (Some(p0), Some(p1), Some(p2)) = (read_xyz(i0), read_xyz(i1), read_xyz(i2)) else {
                continue;
            };
            let (Some(uv0), Some(uv1), Some(uv2)) = (read_uv(i0), read_uv(i1), read_uv(i2)) else {
                continue;
            };
            let xc = (p0[0] + p1[0] + p2[0]) / 3.0;
            let yc = (p0[1] + p1[1] + p2[1]) / 3.0;
            let zc = (p0[2] + p1[2] + p2[2]) / 3.0;

            // Height-aware leg X radius excludes hanging A-pose forearms/hands (`|x| > 0.205m` at
            // `y >= 0.36 H` on `SRMI Yukong` & `Robin`) while keeping wide-stance legs/ankles.
            let leg_x_max = if yc >= min_y + height * 0.36 {
                upper_leg_x_max
            } else {
                lower_leg_x_max
            };

            // Full-body VBs bound to `*Hair*`/`*Head*` (`ZZMI BelleHairPosition` with bare legs +
            // hair, `GIMI Kuki` with bikini top packed on `Head` IB): separate legs & front chest
            // garments from true hair while keeping trailing rear braids/ponytails as `HEAD_HAIR`.
            let head_draw_is_hair = if !draw_is_head {
                false
            } else if zzmi_isolated_head_mesh {
                true
            } else if is_full_body_vb && game_type == GameType::Zzmi {
                yc >= min_y + height * 0.74
            } else if is_full_body_vb && matches!(game_type, GameType::Gimi | GameType::Himi) {
                let is_front_chest_garment = yc >= min_y + height * 0.52
                    && yc < min_y + height * 0.80
                    && zc > mid_z + 0.032
                    && (xc - mid_x).abs() <= 0.16;
                yc >= min_y + height * 0.52 && !is_front_chest_garment
            } else {
                height < 0.65 || yc >= min_y + height * 0.30
            };

            let tri_is_forehead_accessory = draw_vertex_dom_bone.as_ref().is_some_and(|dom| {
                let votes = [i0, i1, i2]
                    .into_iter()
                    .filter(|&vi| {
                        dom.get(vi)
                            .is_some_and(|b| forehead_accessory_bones.contains(b))
                    })
                    .count();
                votes >= 2
            });

            let can_have_legs = height >= 0.65 && min_y < 0.35;
            // Shared Natlan `*Body*` atlases (`Jahoda` bob/bangs/twin-tails): hair occupies the
            // central head volume strictly above shoulders (`>= 0.785 H`, `|x - mid_x| <= 0.185`)
            // while excluding the front nose/cheek/chin socket (`0.785..0.855 H, z > mid_z + 3.5cm`)
            // AND rigid anterior forehead accessory bones (`Jahoda` `bone=98` goggles).
            let body_cloth_hair_y = min_y + height * 0.785;
            let in_front_face_socket =
                yc < min_y + height * 0.855 && zc > mid_z + 0.035 && (xc - mid_x).abs() <= 0.065;
            let in_body_cloth_hair = draw_is_explicit_body_cloth
                && !tri_is_forehead_accessory
                && height >= 0.65
                && yc >= body_cloth_hair_y
                && (xc - mid_x).abs() <= 0.185
                && !in_front_face_socket;
            // Partial lower-body (`Ardelia a2888b1d` `Y=[-0.002..0.822]`), torso-only
            // (`Ardelia 2ee77752` `Y=[0.705..1.443]`), and headless EFMI bodies (`Gilberta`
            // `max_y=1.44m`) never reach head/hair stature and must NOT stamp collars/waists
            // as `UV_REGION_HEAD_HAIR`.
            let can_have_head_by_height = if game_type == GameType::Efmi {
                max_y >= 1.50
            } else if min_y >= 0.35 {
                max_y >= 1.45
            } else {
                max_y >= 1.08
            };
            let mut bit = if draw_is_weapon {
                UV_REGION_WEAPON
            } else if draw_is_explicit_legs {
                if can_have_legs && yc < foot_y_hi {
                    UV_REGION_FEET_SHOES
                } else {
                    UV_REGION_LEGS
                }
            } else if head_draw_is_hair
                || is_isolated_head_mesh
                || (!draw_is_explicit_body_cloth
                    && can_have_head_by_height
                    && height >= 0.65
                    && yc >= head_y_lo)
                || in_body_cloth_hair
            {
                UV_REGION_HEAD_HAIR
            } else if can_have_legs && yc < foot_y_hi && (xc - mid_x).abs() <= lower_leg_x_max {
                UV_REGION_FEET_SHOES
            } else if can_have_legs
                && yc >= foot_y_hi
                && yc <= leg_y_hi
                && (xc - mid_x).abs() <= leg_x_max
            {
                UV_REGION_LEGS
            } else {
                UV_REGION_TORSO
            };

            // Stamp `UV_REGION_NECK_EARS` on anatomical neck / collarbone / ear triangles across ALL
            // non-weapon draws (both Head and Body) so upper-chest/neck V-bands (`Beidou`, `Robin`,
            // `Ayaka`, `Kuki`) and protruding elf ears (`Klee`, `Layla`, `Citlali`, `|x| <= 0.195`)
            // are protected as skin rather than zeroed out as hair.
            let max_ear_x = if draw_is_head { 0.195 } else { 0.115 };
            let in_neck_ear_band = if height >= 0.65 {
                yc >= min_y + height * 0.72
                    && yc <= min_y + height * 0.89
                    && (xc - mid_x).abs() <= max_ear_x
            } else {
                yc <= min_y + height * 0.68 && (xc - mid_x).abs() <= max_ear_x
            };
            if !draw_is_weapon && in_neck_ear_band {
                bit |= UV_REGION_NECK_EARS;
            }

            if let Some(ref oc) = outer_cloth_flags {
                let oc_votes = usize::from(oc.get(i0).copied().unwrap_or(false))
                    + usize::from(oc.get(i1).copied().unwrap_or(false))
                    + usize::from(oc.get(i2).copied().unwrap_or(false));
                if oc_votes >= 2 {
                    bit |= UV_REGION_OUTER_CLOTH;
                }
            }

            rasterize_tri_flag(&mut flags, w_usize, h_usize, uv0, uv1, uv2, bit);
            projected_tris += 1;
        }
    }

    if projected_tris < 12 {
        return None;
    }
    Some(UvAnatomyMap {
        width: grid_w,
        height: grid_h,
        flags,
    })
}

/// Projected 3D vertical hair root-to-tip height map (`0` = crown, `255` = tips) paired with a
/// per-pixel projection coverage mask (`255` = covered by 3D hair geometry, `0` = unprojected UV
/// area that should fall back to 2D UV-island ordering instead of being forced to `0.0`).
#[derive(Debug, Clone)]
pub struct HairHeightProjection {
    pub heights: Vec<u8>,
    pub coverage: Vec<u8>,
}

/// Projects 3D vertical root-to-tip height (`0` = highest 3D hair crown/root, `255` = lowest 3D
/// hair tips) onto UV space for `target_tex_rel`, fixing flipped/horizontal hair UV islands
/// during Ombre recoloring across all 4 games (including ZZMI `stride=24`, EFMI `f16`, and
/// SRMI augmented base-asset hair draws like `BronyaHairA`).
pub fn project_hair_root_to_tip_map(
    mod_root: &Path,
    target_tex_rel: &str,
    game_type: GameType,
    w: u32,
    h: u32,
) -> Option<Vec<u8>> {
    project_hair_root_to_tip_map_with_app_data(mod_root, target_tex_rel, game_type, w, h, None)
}

pub fn project_hair_root_to_tip_map_with_app_data(
    mod_root: &Path,
    target_tex_rel: &str,
    game_type: GameType,
    w: u32,
    h: u32,
    app_data_dir: Option<&Path>,
) -> Option<Vec<u8>> {
    project_hair_root_to_tip_with_coverage(mod_root, target_tex_rel, game_type, w, h, app_data_dir)
        .map(|p| p.heights)
}

pub fn project_hair_root_to_tip_with_coverage(
    mod_root: &Path,
    target_tex_rel: &str,
    game_type: GameType,
    w: u32,
    h: u32,
    app_data_dir: Option<&Path>,
) -> Option<HairHeightProjection> {
    let mut manifest = resolve_mod_3d_manifest(mod_root, game_type).ok()?;
    let has_local_match = manifest
        .draws
        .iter()
        .any(|d| draw_binds_texture(d, target_tex_rel));
    if !has_local_match && game_type == GameType::Srmi {
        if let Some(app_dir) = app_data_dir {
            crate::modules::library::application::mod3d::base_assets::augment_manifest_with_base_assets(
                &mut manifest,
                mod_root,
                mod_root.parent(),
                game_type,
                app_dir,
                None,
                false,
            );
        }
    }
    let read_buf = |rel: &str| -> Option<Vec<u8>> {
        if let Some(rest) = rel.strip_prefix(
            crate::modules::library::application::mod3d::base_assets::CACHED_BASE_ASSET_PREFIX,
        ) {
            let root =
                crate::modules::library::application::mod3d::base_assets::base_assets_cache_root(
                    app_data_dir?,
                );
            return std::fs::read(root.join(rest)).ok();
        }
        if let Some(rest) = rel.strip_prefix(
            crate::modules::library::application::mod3d::base_assets::CROSS_MOD_ASSET_PREFIX,
        ) {
            let parent = mod_root.parent()?;
            return std::fs::read(parent.join(rest)).ok();
        }
        std::fs::read(mod_root.join(rel)).ok()
    };
    let is_z_up = matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi);
    let dim = ANATOMY_MAP_DIM as usize;
    let mut sum_t = vec![0.0_f32; dim * dim];
    let mut cnt_t = vec![0_u32; dim * dim];
    let mut projected_tris = 0_usize;

    for draw in &manifest.draws {
        let matches_aug_hair = !has_local_match
            && draw.id.contains("baseasset")
            && (draw.id.contains("hair")
                || draw.section_name.to_ascii_lowercase().contains("hair"));
        if !draw_binds_texture(draw, target_tex_rel) && !matches_aug_hair {
            continue;
        }
        let (Some(vb_ref), Some(ib_ref)) = (&draw.vertex_buffer, &draw.index_buffer) else {
            continue;
        };
        let vb_stride = vb_ref.stride.unwrap_or(40) as usize;
        if vb_stride < 12 {
            continue;
        }
        let Some(vb) = read_buf(&vb_ref.rel_path) else {
            continue;
        };
        let Some(ib) = read_buf(&ib_ref.rel_path) else {
            continue;
        };
        let vcount = vb.len() / vb_stride;
        if vcount < 12 {
            continue;
        }

        let is_r16 = ib_ref
            .format
            .as_deref()
            .is_some_and(|f| f.to_ascii_uppercase().contains("R16"));
        let elem = if is_r16 { 2 } else { 4 };
        let total_avail = ib.len() / elem;
        let start = draw.start_index as usize;
        let count = draw
            .index_count
            .map(|c| c as usize)
            .unwrap_or_else(|| total_avail.saturating_sub(start))
            .min(total_avail.saturating_sub(start));
        let tri_count = count / 3;
        if tri_count == 0 {
            continue;
        }
        let base_v = draw.base_vertex;
        let read_idx = |pos: usize| -> Option<usize> {
            let raw_i = if is_r16 {
                read_u16_le(&ib, pos * 2)? as i64
            } else {
                read_u32_le(&ib, pos * 4)? as i64
            };
            let shifted = raw_i + base_v as i64;
            (shifted >= 0 && (shifted as usize) < vcount).then_some(shifted as usize)
        };
        let read_pos = |vi: usize| -> Option<[f32; 3]> {
            let off = vi * vb_stride;
            let x = read_f32_le(&vb, off)?;
            let y = read_f32_le(&vb, off + 4)?;
            let z = read_f32_le(&vb, off + 8)?;
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                return None;
            }
            if x.abs() >= 200.0 || y.abs() >= 200.0 || z.abs() >= 200.0 {
                return None;
            }
            // Skip hidden 3DMigoto toggle vertices collapsed to exact origin `(0, 0, 0)`.
            if x.abs() < 1e-4 && y.abs() < 1e-4 && z.abs() < 1e-4 {
                return None;
            }
            Some([x, y, z])
        };
        let pos_height = |p: [f32; 3]| -> f32 {
            if is_z_up {
                p[2]
            } else {
                p[1]
            }
        };
        let tri_is_degenerate_3d = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| -> bool {
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let cx = ab[1] * ac[2] - ab[2] * ac[1];
            let cy = ab[2] * ac[0] - ab[0] * ac[2];
            let cz = ab[0] * ac[1] - ab[1] * ac[0];
            (cx * cx + cy * cy + cz * cz) < 1e-12
        };

        // Measure robust 3D height bounds (`p04..p96`) strictly on non-collapsed triangles of this
        // draw, clamped to `<= 0.78m` downward span so collapsed `(0,0,0)` toggle verts and stray
        // skirt/accessory vertices never compress hair strands below `gradient_start`.
        let mut sampled_ys = Vec::with_capacity(512);
        let mut sample_verts = Vec::with_capacity(48);
        for t in (0..tri_count).step_by((tri_count / 512).max(1)) {
            let base = start + t * 3;
            let (Some(i0), Some(i1), Some(i2)) =
                (read_idx(base), read_idx(base + 1), read_idx(base + 2))
            else {
                continue;
            };
            let (Some(p0), Some(p1), Some(p2)) = (read_pos(i0), read_pos(i1), read_pos(i2)) else {
                continue;
            };
            if tri_is_degenerate_3d(p0, p1, p2) {
                continue;
            }
            for (vi, pos) in [(i0, p0), (i1, p1), (i2, p2)] {
                if sample_verts.len() < 48 {
                    sample_verts.push(vi);
                }
                sampled_ys.push(pos_height(pos));
            }
        }
        if sampled_ys.len() < 12 || sample_verts.is_empty() {
            continue;
        }
        sampled_ys.sort_by(|a, b| a.total_cmp(b));
        let yn = sampled_ys.len();
        let max_y = sampled_ys[(yn * 96 / 100).min(yn - 1)];
        let raw_min_y = sampled_ys[(yn * 4 / 100).min(yn - 1)];
        let min_y = raw_min_y.max(max_y - 0.78);
        let span = max_y - min_y;
        if !span.is_finite() || span < 0.05 {
            continue;
        }

        let tc_opt = if let Some(tc_ref) = draw.texcoord_buffer.as_ref() {
            read_buf(&tc_ref.rel_path).and_then(|bytes| {
                let stride = tc_ref.stride.map(|s| s as usize).or_else(|| {
                    bytes
                        .len()
                        .is_multiple_of(vcount)
                        .then_some(bytes.len() / vcount)
                })?;
                if stride < 4 || bytes.len() < vcount * stride {
                    return None;
                }
                let (uv_off, is_f16) = infer_tc_uv_layout(&bytes, stride, &sample_verts)?;
                Some((bytes, stride, uv_off, is_f16))
            })
        } else if vb_stride >= 52 {
            infer_tc_uv_layout(&vb, vb_stride, &sample_verts)
                .map(|(uv_off, is_f16)| (vb.clone(), vb_stride, uv_off, is_f16))
        } else {
            None
        };
        let Some((tc, tc_stride, uv_off, is_f16)) = tc_opt else {
            continue;
        };

        let max_f = (dim - 1) as f32;
        let to_px =
            |uv: [f32; 2]| Vec2::new(uv[0].rem_euclid(1.0) * max_f, uv[1].rem_euclid(1.0) * max_f);
        for t in 0..tri_count {
            let base = start + t * 3;
            let (Some(i0), Some(i1), Some(i2)) =
                (read_idx(base), read_idx(base + 1), read_idx(base + 2))
            else {
                continue;
            };
            let (Some(v0), Some(v1), Some(v2)) = (read_pos(i0), read_pos(i1), read_pos(i2)) else {
                continue;
            };
            if tri_is_degenerate_3d(v0, v1, v2) {
                continue;
            }
            let (y0, y1, y2) = (pos_height(v0), pos_height(v1), pos_height(v2));
            let (Some(uv0), Some(uv1), Some(uv2)) = (
                read_uv_pair(&tc, i0, tc_stride, uv_off, is_f16),
                read_uv_pair(&tc, i1, tc_stride, uv_off, is_f16),
                read_uv_pair(&tc, i2, tc_stride, uv_off, is_f16),
            ) else {
                continue;
            };
            let p0 = to_px(uv0);
            let p1 = to_px(uv1);
            let p2 = to_px(uv2);
            let min_p = p0.min(p1).min(p2);
            let max_p = p0.max(p1).max(p2);
            if (max_p.x - min_p.x) > dim as f32 * 0.45 || (max_p.y - min_p.y) > dim as f32 * 0.45 {
                continue;
            }
            let min_x = (min_p.x.floor() as isize - 1).clamp(0, dim as isize - 1) as usize;
            let max_x = (max_p.x.ceil() as isize + 1).clamp(0, dim as isize - 1) as usize;
            let min_y_px = (min_p.y.floor() as isize - 1).clamp(0, dim as isize - 1) as usize;
            let max_y_px = (max_p.y.ceil() as isize + 1).clamp(0, dim as isize - 1) as usize;
            let area = (p1.x - p0.x) * (p2.y - p0.y) - (p2.x - p0.x) * (p1.y - p0.y);
            if area.abs() < 1e-4 {
                continue;
            }
            let inv = 1.0 / area;
            // `0.0` = top crown (max_y), `1.0` = bottom hair tips (min_y).
            let t0 = ((max_y - y0) / span).clamp(0.0, 1.0);
            let t1 = ((max_y - y1) / span).clamp(0.0, 1.0);
            let t2 = ((max_y - y2) / span).clamp(0.0, 1.0);
            for py_i in min_y_px..=max_y_px {
                let py = py_i as f32 + 0.5;
                let row = py_i * dim;
                for px_i in min_x..=max_x {
                    let px = px_i as f32 + 0.5;
                    let w0 = ((p1.x - px) * (p2.y - py) - (p2.x - px) * (p1.y - py)) * inv;
                    let w1 = ((p2.x - px) * (p0.y - py) - (p0.x - px) * (p2.y - py)) * inv;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= -0.02 && w1 >= -0.02 && w2 >= -0.02 {
                        let val = (w0 * t0 + w1 * t1 + w2 * t2).clamp(0.0, 1.0);
                        sum_t[row + px_i] += val;
                        cnt_t[row + px_i] += 1;
                    }
                }
            }
            projected_tris += 1;
        }
    }

    if projected_tris < 12 {
        return None;
    }

    // Build initial height grid (`0..=255`) + 8-pass seam-gutter dilation so UV borders stay smooth.
    let mut grid = vec![0_u8; dim * dim];
    let mut filled = vec![false; dim * dim];
    for i in 0..(dim * dim) {
        if cnt_t[i] > 0 {
            grid[i] = ((sum_t[i] / cnt_t[i] as f32) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            filled[i] = true;
        }
    }
    for _ in 0..8 {
        let prev_grid = grid.clone();
        let prev_filled = filled.clone();
        for y in 0..dim {
            for x in 0..dim {
                let idx = y * dim + x;
                if prev_filled[idx] {
                    continue;
                }
                let mut acc = 0_u32;
                let mut n = 0_u32;
                for (dx, dy) in [(-1_isize, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < dim && (ny as usize) < dim {
                        let ni = (ny as usize) * dim + (nx as usize);
                        if prev_filled[ni] {
                            acc += prev_grid[ni] as u32;
                            n += 1;
                        }
                    }
                }
                if let Some(avg) = acc.checked_div(n) {
                    grid[idx] = avg as u8;
                    filled[idx] = true;
                }
            }
        }
    }
    let cov_grid: Vec<u8> = filled
        .into_iter()
        .map(|f| if f { 255 } else { 0 })
        .collect();

    if ANATOMY_MAP_DIM == w && ANATOMY_MAP_DIM == h {
        return Some(HairHeightProjection {
            heights: grid,
            coverage: cov_grid,
        });
    }
    let img = GrayImage::from_raw(ANATOMY_MAP_DIM, ANATOMY_MAP_DIM, grid)?;
    let cov_img = GrayImage::from_raw(ANATOMY_MAP_DIM, ANATOMY_MAP_DIM, cov_grid)?;
    let resized = image::imageops::resize(&img, w, h, FilterType::Triangle);
    let resized_cov = image::imageops::resize(&cov_img, w, h, FilterType::Triangle);
    Some(HairHeightProjection {
        heights: resized.into_raw(),
        coverage: resized_cov.into_raw(),
    })
}

/// Projects 3D leg/thigh triangles (above feet/shoes `0.095 H` and below `0.54 H`, inside torso/leg
/// X band) bound to `target_diffuse_rel` onto the 2D UV atlas, returning an Euclidean-dilated leg
/// semantic UV mask. Returns `None` if no 3D draw matches the target diffuse or geometry is absent.
pub fn project_leg_stocking_uv_mask(
    mod_root: &Path,
    target_diffuse_rel: &str,
    game_type: GameType,
    w: u32,
    h: u32,
) -> Option<Vec<u8>> {
    project_uv_anatomy_map(mod_root, target_diffuse_rel, game_type, None)?
        .legs_above_shoes_mask(w, h)
}
