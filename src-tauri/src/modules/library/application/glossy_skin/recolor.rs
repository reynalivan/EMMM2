//! Non-destructive OKLab/OKLCH Hair & Outfit Recoloring with:
//! 1. Multi-stop anime tonal ramps (hue-shifted Shadow -> Base -> Highlight),
//! 2. Per-UV-island Root-to-Tip Ombre / Dip-Dye gradients,
//! 3. Strand micro-contrast preservation & line-art protection,
//! 4. Hair LightMap/MaterialMap sheen presets (`Soft` / `Silk` / `Glossy`),
//! 5. Pure-Rust offline Reference-Image Hair Palette Extraction.

use super::color_math::{
    format_hex_rgb, lerp_u8, mix_hash, oklab_to_srgb, srgb_to_oklab, wrap_hue_delta,
};
use super::GlossyTargetKind;
use crate::modules::library::application::mods::dds_decoder::decode_dds_to_image_bounded;
use crate::shared::errors::AppError;
use image::{imageops::FilterType, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;

const MAX_REF_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_REF_IMAGE_DIM: u32 = 512;
const ISLAND_GRID_MAX_DIM: u32 = 256;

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
    Ink,
    Silver,
    Platinum,
    Sakura,
    Honey,
    Chestnut,
    Copper,
    Crimson,
    Burgundy,
    Midnight,
    Ocean,
    Frost,
    Mint,
    Matcha,
    Lavender,
    Violet,
    RoseGold,
    AshGray,
    Sunset,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum HairSheenPreset {
    #[default]
    Off,
    Soft,
    Silk,
    Glossy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ExtractedHairPalette {
    pub base_hex: String,
    pub shadow_hex: String,
    pub highlight_hex: String,
    pub tip_hex: String,
    pub suggested_gradient_mix: u8,
    pub suggested_contrast: i8,
    pub sampled_pixels: u32,
}

fn default_true() -> bool {
    true
}

fn default_gradient_start() -> u8 {
    52
}

fn default_gradient_fade() -> u8 {
    35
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
    /// Optional override for dark shadow stop (`#RRGGBB`) in the multi-stop anime tonal ramp.
    #[serde(default)]
    pub shadow_hex: Option<String>,
    /// Optional override for specular highlight stop (`#RRGGBB`) in the multi-stop anime tonal ramp.
    #[serde(default)]
    pub highlight_hex: Option<String>,
    /// Optional root-to-tip Ombre / Dip-Dye tip color (`#RRGGBB`).
    #[serde(default)]
    pub tip_hex: Option<String>,
    /// Where the root-to-tip ombre starts along each hair UV island (`0..=100`).
    #[serde(default = "default_gradient_start")]
    pub gradient_start: u8,
    /// Transition width of the root-to-tip ombre (`5..=100`).
    #[serde(default = "default_gradient_fade")]
    pub gradient_fade: u8,
    /// Mix strength of the root-to-tip ombre (`0..=100`; `0` = off unless preset enables default).
    #[serde(default)]
    pub gradient_mix: u8,
    /// Optional specular sheen preset applied to Hair LightMap / MaterialMap.
    #[serde(default)]
    pub hair_sheen: HairSheenPreset,
    /// Strand micro-contrast adjustment (`-30..=50`) preserving root/strand depth.
    #[serde(default)]
    pub strand_contrast: i8,
    /// Automatically exclude non-hair ribbons, hats, and cloth accessories on shared `Head` atlases.
    #[serde(default = "default_true")]
    pub exclude_hair_accessories: bool,
    /// Per-UV-island micro-lightness strand separation (`0..=100`; `0` = exact bit-identical off).
    #[serde(default)]
    pub strand_depth: u8,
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
            shadow_hex: None,
            highlight_hex: None,
            tip_hex: None,
            gradient_start: default_gradient_start(),
            gradient_fade: default_gradient_fade(),
            gradient_mix: 0,
            hair_sheen: HairSheenPreset::Off,
            strand_contrast: 0,
            exclude_hair_accessories: true,
            strand_depth: 0,
        }
    }
}

pub fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    try_parse_hex_rgb(hex).unwrap_or((59, 130, 246))
}

fn try_parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some((r, g, b))
}

#[derive(Debug, Clone, Copy)]
struct TonalStops {
    shadow: (f32, f32, f32),    // OKLab (L, a, b)
    base: (f32, f32, f32),      // OKLab (L, a, b)
    highlight: (f32, f32, f32), // OKLab (L, a, b)
}

#[derive(Debug, Clone, Copy)]
struct PresetSpec {
    shadow: (u8, u8, u8),
    base: (u8, u8, u8),
    highlight: (u8, u8, u8),
    default_tip: Option<(u8, u8, u8)>,
    default_grad_mix: u8,
}

/// Derives harmonious anime shadow (cooler, deeper, richer chroma) & highlight (warmer, luminous)
/// OKLab stops from any arbitrary sRGB base color.
fn derive_tonal_stops_from_rgb(base_rgb: (u8, u8, u8)) -> TonalStops {
    let (bl, ba, bb) = srgb_to_oklab(base_rgb.0, base_rgb.1, base_rgb.2);
    let bc = ba.hypot(bb);
    let bh = if bc > 1e-4 { bb.atan2(ba) } else { 4.55_f32 };

    // Anime shadows shift cooler (toward blue-violet) & gain subtle chroma depth.
    let sh_l = (bl * 0.56).clamp(0.14, 0.72);
    let sh_c = if bc < 0.02 {
        0.022
    } else {
        (bc * 1.12).clamp(0.02, 0.22)
    };
    let sh_h = bh - 0.18;

    // Anime highlights shift slightly warmer & desaturate gently so speculars glow naturally.
    let hi_l = (bl + (0.95 - bl) * 0.58).clamp(0.55, 0.96);
    let hi_c = if bc < 0.02 {
        0.012
    } else {
        (bc * 0.52).clamp(0.008, 0.12)
    };
    let hi_h = bh + 0.14;

    TonalStops {
        shadow: (sh_l, sh_c * sh_h.cos(), sh_c * sh_h.sin()),
        base: (bl, ba, bb),
        highlight: (hi_l, hi_c * hi_h.cos(), hi_c * hi_h.sin()),
    }
}

/// Clean-room curated multi-tone anime hair & outfit palettes (shadow, base, highlight, optional ombre tip).
fn preset_spec(preset: RecolorPreset, custom_hex: &str) -> PresetSpec {
    match preset {
        RecolorPreset::Black => PresetSpec {
            shadow: (18, 18, 28),
            base: (36, 36, 44),
            highlight: (176, 162, 150),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::White => PresetSpec {
            shadow: (116, 114, 134),
            base: (234, 236, 244),
            highlight: (250, 249, 246),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Blonde => PresetSpec {
            shadow: (146, 94, 52),
            base: (234, 198, 122),
            highlight: (252, 242, 206),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Pink => PresetSpec {
            shadow: (132, 54, 96),
            base: (238, 126, 178),
            highlight: (255, 224, 234),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Red => PresetSpec {
            shadow: (92, 20, 42),
            base: (210, 56, 68),
            highlight: (255, 196, 186),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Blue => PresetSpec {
            shadow: (22, 46, 116),
            base: (64, 128, 232),
            highlight: (192, 230, 255),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Purple => PresetSpec {
            shadow: (56, 28, 108),
            base: (148, 86, 224),
            highlight: (236, 208, 255),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Emerald => PresetSpec {
            shadow: (20, 72, 58),
            base: (50, 140, 104),
            highlight: (184, 248, 216),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Ink => PresetSpec {
            shadow: (20, 20, 26),
            base: (44, 44, 50),
            highlight: (240, 216, 178),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Silver => PresetSpec {
            shadow: (120, 128, 156),
            base: (216, 224, 240),
            highlight: (246, 250, 255),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Platinum => PresetSpec {
            shadow: (156, 150, 164),
            base: (235, 232, 236),
            highlight: (255, 254, 252),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Sakura => PresetSpec {
            shadow: (164, 70, 108),
            base: (244, 156, 184),
            highlight: (255, 239, 224),
            default_tip: Some((224, 110, 152)),
            default_grad_mix: 0,
        },
        RecolorPreset::Honey => PresetSpec {
            shadow: (168, 104, 50),
            base: (244, 200, 114),
            highlight: (255, 246, 210),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Chestnut => PresetSpec {
            shadow: (70, 34, 28),
            base: (152, 84, 54),
            highlight: (248, 216, 168),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Copper => PresetSpec {
            shadow: (104, 40, 22),
            base: (198, 92, 40),
            highlight: (255, 216, 168),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Crimson => PresetSpec {
            shadow: (100, 18, 34),
            base: (184, 36, 54),
            highlight: (255, 180, 196),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Burgundy => PresetSpec {
            shadow: (52, 12, 28),
            base: (118, 30, 60),
            highlight: (232, 156, 184),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Midnight => PresetSpec {
            shadow: (16, 24, 46),
            base: (30, 44, 82),
            highlight: (152, 194, 255),
            default_tip: Some((20, 34, 70)),
            default_grad_mix: 0,
        },
        RecolorPreset::Ocean => PresetSpec {
            shadow: (24, 54, 92),
            base: (62, 114, 168),
            highlight: (164, 220, 255),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Frost => PresetSpec {
            shadow: (108, 134, 184),
            base: (184, 212, 244),
            highlight: (248, 252, 255),
            default_tip: Some((150, 176, 228)),
            default_grad_mix: 0,
        },
        RecolorPreset::Mint => PresetSpec {
            shadow: (30, 110, 114),
            base: (92, 208, 200),
            highlight: (230, 255, 255),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Matcha => PresetSpec {
            shadow: (72, 102, 70),
            base: (148, 184, 124),
            highlight: (232, 248, 208),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Lavender => PresetSpec {
            shadow: (88, 54, 92),
            base: (148, 96, 148),
            highlight: (226, 190, 230),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Violet => PresetSpec {
            shadow: (62, 38, 104),
            base: (118, 86, 168),
            highlight: (235, 210, 255),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::RoseGold => PresetSpec {
            shadow: (134, 78, 82),
            base: (216, 162, 152),
            highlight: (255, 242, 228),
            default_tip: Some((200, 124, 138)),
            default_grad_mix: 45,
        },
        RecolorPreset::AshGray => PresetSpec {
            shadow: (74, 76, 90),
            base: (146, 148, 164),
            highlight: (232, 234, 246),
            default_tip: None,
            default_grad_mix: 0,
        },
        RecolorPreset::Sunset => PresetSpec {
            shadow: (120, 36, 60),
            base: (234, 118, 62),
            highlight: (255, 230, 180),
            default_tip: Some((220, 92, 130)),
            default_grad_mix: 72,
        },
        RecolorPreset::Custom => {
            let base = parse_hex_rgb(custom_hex);
            let derived = derive_tonal_stops_from_rgb(base);
            let sh = oklab_to_srgb(derived.shadow.0, derived.shadow.1, derived.shadow.2);
            let hi = oklab_to_srgb(
                derived.highlight.0,
                derived.highlight.1,
                derived.highlight.2,
            );
            PresetSpec {
                shadow: sh,
                base,
                highlight: hi,
                default_tip: None,
                default_grad_mix: 0,
            }
        }
    }
}

fn resolve_tonal_stops(params: &RecolorParams) -> (TonalStops, Option<TonalStops>, u8) {
    let spec = preset_spec(params.preset, &params.target_hex);
    let shadow_rgb = params
        .shadow_hex
        .as_deref()
        .and_then(try_parse_hex_rgb)
        .unwrap_or(spec.shadow);
    let highlight_rgb = params
        .highlight_hex
        .as_deref()
        .and_then(try_parse_hex_rgb)
        .unwrap_or(spec.highlight);

    let base_stops = TonalStops {
        shadow: srgb_to_oklab(shadow_rgb.0, shadow_rgb.1, shadow_rgb.2),
        base: srgb_to_oklab(spec.base.0, spec.base.1, spec.base.2),
        highlight: srgb_to_oklab(highlight_rgb.0, highlight_rgb.1, highlight_rgb.2),
    };

    let explicit_tip = params.tip_hex.as_deref().and_then(try_parse_hex_rgb);
    let tip_rgb = explicit_tip.or(spec.default_tip);
    let grad_mix = if params.gradient_mix > 0 {
        params.gradient_mix.min(100)
    } else if explicit_tip.is_none() {
        spec.default_grad_mix
    } else {
        0
    };
    let tip_stops = if grad_mix > 0 {
        tip_rgb.map(derive_tonal_stops_from_rgb)
    } else {
        None
    };

    (base_stops, tip_stops, grad_mix)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return 0.0;
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates the 3-stop OKLab tonal ramp `(L, a, b)` for normalized tone `t ∈ [0.0..=1.0]`
/// (`0.0` = deep shadow, `0.5` = base midtone, `1.0` = bright highlight) using shortest-arc
/// OKLCH hue interpolation with bounded angular shift so highlights/shadows never cross the
/// origin into an opposite/complementary hue and white hair dyed dark never washes out.
#[inline]
fn sample_ramp_oklab(stops: &TonalStops, t: f32) -> (f32, f32, f32) {
    let ba_c = stops.base.1.hypot(stops.base.2);
    let ba_h = if ba_c > 1e-4 {
        stops.base.2.atan2(stops.base.1)
    } else {
        0.0
    };
    if t <= 0.5 {
        let u = smoothstep(0.0, 0.5, t);
        let l = stops.shadow.0 + (stops.base.0 - stops.shadow.0) * u;
        let sh_c = stops.shadow.1.hypot(stops.shadow.2);
        let sh_h = if sh_c > 1e-4 {
            stops.shadow.2.atan2(stops.shadow.1)
        } else {
            ba_h
        };
        let dh = wrap_hue_delta(sh_h, ba_h).clamp(-0.42, 0.42);
        let h = ba_h + dh * (1.0 - u);
        let c = (sh_c + (ba_c - sh_c) * u).clamp(0.0, 0.24);
        (l, c * h.cos(), c * h.sin())
    } else {
        let u = smoothstep(0.5, 1.0, t);
        let hi_l_eff = stops.base.0 + (stops.highlight.0 - stops.base.0) * 0.50;
        let l = stops.base.0 + (hi_l_eff - stops.base.0) * u;
        let hi_c = stops.highlight.1.hypot(stops.highlight.2);
        let hi_h = if hi_c > 1e-4 {
            stops.highlight.2.atan2(stops.highlight.1)
        } else {
            ba_h
        };
        let dh = wrap_hue_delta(hi_h, ba_h).clamp(-0.35, 0.35);
        let hu = smoothstep(0.62, 1.0, t);
        let h = ba_h + dh * hu;
        let target_hi_c = hi_c.max(ba_c * 0.65);
        let c = (ba_c + (target_hi_c - ba_c) * hu).clamp(0.0, 0.24);
        (l, c * h.cos(), c * h.sin())
    }
}

/// Detects a uniform UV background gutter (black, pure white, or flat solid color) from the
/// texture corners so background margins never skew hair luminance quantiles.
fn detect_corner_uv_gutter(img: &RgbaImage) -> Option<(u8, u8, u8)> {
    let (w, h) = img.dimensions();
    if w < 32 || h < 32 {
        return None;
    }
    let corners = [
        img.get_pixel(0, 0),
        img.get_pixel(w - 1, 0),
        img.get_pixel(0, h - 1),
        img.get_pixel(w - 1, h - 1),
    ];
    for c0 in corners {
        let matches = corners
            .iter()
            .filter(|c1| {
                c0[0].abs_diff(c1[0]) as u16
                    + c0[1].abs_diff(c1[1]) as u16
                    + c0[2].abs_diff(c1[2]) as u16
                    <= 12
            })
            .count();
        if matches >= 3 {
            return Some((c0[0], c0[1], c0[2]));
        }
    }
    None
}

/// Computes `(p10, p50, p90)` inside `mask`, ignoring black ink gutters, pure-white background
/// margins (e.g. mod author credits on white canvas), and detected flat corner UV gutters.
fn compute_mask_quantiles(img: &RgbaImage, mask: &[u8]) -> (f32, f32, f32) {
    let (w, h) = img.dimensions();
    let total = (w as usize) * (h as usize);
    let raw = img.as_raw();
    let step = (total / 4096).max(1);
    let bg_rgb = detect_corner_uv_gutter(img);
    let mut ls_filtered = Vec::with_capacity(4096);
    let mut ls_all = Vec::with_capacity(4096);
    let mut i = 0_usize;
    while i < total {
        if mask[i] > 128 {
            let p = i * 4;
            let (r, g, b) = (raw[p], raw[p + 1], raw[p + 2]);
            let (l, _, _) = srgb_to_oklab(r, g, b);
            if l >= 0.05 {
                ls_all.push(l);
                let is_white_gutter = l > 0.985;
                let is_corner_bg = bg_rgb.is_some_and(|(br, bg, bb)| {
                    r.abs_diff(br) as u16 + g.abs_diff(bg) as u16 + b.abs_diff(bb) as u16 <= 14
                });
                if !is_white_gutter && !is_corner_bg {
                    ls_filtered.push(l);
                }
            }
        }
        i += step;
    }
    let ls = if ls_filtered.len() >= 16 && ls_filtered.len() * 20 >= ls_all.len() {
        &mut ls_filtered
    } else {
        &mut ls_all
    };
    if ls.is_empty() {
        return (0.28, 0.50, 0.72);
    }
    ls.sort_by(|a, b| a.total_cmp(b));
    let n = ls.len();
    (ls[n / 10], ls[n / 2], ls[n * 9 / 10])
}

/// Per-UV-island vertical gradient progress (`v_map`) and connected island IDs (`id_map`)
/// computed once via BFS on a bounded `<= 256px` grid.
struct IslandMap {
    v_map: Vec<u8>,
    id_map: Vec<u32>,
    gw: usize,
    gh: usize,
    step: usize,
}

/// Computes a per-UV-island vertical progress map (`0..=255` from top=root to bottom=tip)
/// and deterministic connected-component IDs (`1..=N`, `0` = inactive) on a bounded `<= 256px`
/// grid so both ombre gradients and per-lock strand depth share a single BFS pass.
fn compute_island_vertical_map(mask: &[u8], width: usize, height: usize) -> IslandMap {
    let max_dim = width.max(height);
    let step = if max_dim > ISLAND_GRID_MAX_DIM as usize {
        max_dim.div_ceil(ISLAND_GRID_MAX_DIM as usize)
    } else {
        1
    };
    let gw = width.div_ceil(step).max(1);
    let gh = height.div_ceil(step).max(1);
    let gtotal = gw * gh;

    let mut active = vec![false; gtotal];
    for gy in 0..gh {
        let sy = (gy * step).min(height - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(width - 1);
            active[gy * gw + gx] = mask[sy * width + sx] > 32;
        }
    }

    let mut visited = vec![false; gtotal];
    let mut v_map = vec![0_u8; gtotal];
    let mut id_map = vec![0_u32; gtotal];
    let mut queue = VecDeque::new();
    let mut comp = Vec::new();
    let mut next_island_id = 1_u32;

    for start in 0..gtotal {
        if !active[start] || visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        comp.clear();
        queue.push_back(start);

        let island_id = next_island_id;
        next_island_id = next_island_id.wrapping_add(1).max(1);

        let mut min_y = usize::MAX;
        let mut max_y = 0_usize;
        while let Some(cur) = queue.pop_front() {
            let cx = cur % gw;
            let cy = cur / gw;
            min_y = min_y.min(cy);
            max_y = max_y.max(cy);
            comp.push((cur, cy));

            if cx > 0 && active[cur - 1] && !visited[cur - 1] {
                visited[cur - 1] = true;
                queue.push_back(cur - 1);
            }
            if cx + 1 < gw && active[cur + 1] && !visited[cur + 1] {
                visited[cur + 1] = true;
                queue.push_back(cur + 1);
            }
            if cy > 0 && active[cur - gw] && !visited[cur - gw] {
                visited[cur - gw] = true;
                queue.push_back(cur - gw);
            }
            if cy + 1 < gh && active[cur + gw] && !visited[cur + gw] {
                visited[cur + gw] = true;
                queue.push_back(cur + gw);
            }
        }

        let span = max_y.saturating_sub(min_y);
        for &(idx, cy) in &comp {
            let t = if span >= 2 {
                ((cy - min_y) as f32 / span as f32).clamp(0.0, 1.0)
            } else {
                (cy as f32 / gh.saturating_sub(1).max(1) as f32).clamp(0.0, 1.0)
            };
            v_map[idx] = (t * 255.0).round() as u8;
            id_map[idx] = island_id;
        }
    }

    IslandMap {
        v_map,
        id_map,
        gw,
        gh,
        step,
    }
}

#[derive(Debug, Clone, Copy)]
struct TonalEvalCtx {
    src_p10: f32,
    src_p50: f32,
    span_lo: f32,
    span_hi: f32,
    user_contrast: f32,
}

#[inline]
fn eval_tonal_pixel(
    l_norm: f32,
    ctx: &TonalEvalCtx,
    stops: &TonalStops,
    is_black: bool,
    is_white: bool,
    use_multi_stop: bool,
) -> (f32, f32, f32) {
    // Preserve crisp ink/linework (`[12, 12, 12]` OKLCH L=0.154) while allowing dark charcoal/black
    // fabric & hair (`[40..62]` L=0.26..0.34, `Kuki` black bikini) to take vivid dye colors.
    let line_guard = smoothstep(0.14, 0.24, l_norm);
    let (tone_t, under) = if l_norm <= ctx.src_p50 {
        let t = (0.5 - 0.5 * (ctx.src_p50 - l_norm) / ctx.span_lo).clamp(0.0, 0.5);
        let u = ((ctx.src_p10 - l_norm) / ctx.src_p10.max(0.10)).clamp(0.0, 0.35);
        (t, u)
    } else {
        let t = (0.5 + 0.5 * (l_norm - ctx.src_p50) / ctx.span_hi).clamp(0.5, 1.0);
        (t, 0.0)
    };
    let contrast_shift = (tone_t - 0.5) * 0.11 * ctx.user_contrast;

    if is_black {
        // Rich anime Ink/Black: deep cool charcoal shadow, true dark midtone, subtle warm-gold
        // sheen ONLY on top specular peaks (`tone_t > 0.76`) so white hair never turns khaki.
        let sh_l = stops.shadow.0.clamp(0.13, 0.22);
        let ba_l = stops.base.0.clamp(0.24, 0.32);
        let hi_l = 0.38_f32;
        let base_l = if tone_t <= 0.5 {
            sh_l + (ba_l - sh_l) * smoothstep(0.0, 0.5, tone_t) - under * 0.08
        } else {
            ba_l + (hi_l - ba_l) * smoothstep(0.5, 1.0, tone_t)
        };
        let mapped_l = (base_l + contrast_shift).clamp(0.08, 0.46);
        let target_l = l_norm + (mapped_l - l_norm) * line_guard;
        if use_multi_stop {
            let peak_w = smoothstep(0.76, 1.0, tone_t);
            let target_a = ((stops.shadow.1 * 0.40 * (1.0 - peak_w)
                + stops.highlight.1 * 0.32 * peak_w)
                * line_guard)
                .clamp(-0.024, 0.024);
            let target_b = ((stops.shadow.2 * 0.40 * (1.0 - peak_w)
                + stops.highlight.2 * 0.32 * peak_w)
                * line_guard)
                .clamp(-0.024, 0.024);
            return (target_l, target_a, target_b);
        }
        return (target_l, 0.0, 0.0);
    }

    if is_white {
        // Luminous anime White/Silver/Platinum preserving crisp root shadow depth (>= 0.34 contrast).
        let sh_l = stops.shadow.0.clamp(0.52, 0.64);
        let ba_l = stops.base.0.clamp(0.84, 0.91);
        let hi_l = 0.94_f32;
        let base_l = if tone_t <= 0.5 {
            sh_l + (ba_l - sh_l) * smoothstep(0.0, 0.5, tone_t) - under * 0.14
        } else {
            ba_l + (hi_l - ba_l) * smoothstep(0.5, 1.0, tone_t)
        };
        let mapped_l = (base_l + contrast_shift * 1.15).clamp(0.22, 0.95);
        let target_l = l_norm + (mapped_l - l_norm) * line_guard;
        if use_multi_stop {
            let u = if tone_t <= 0.5 {
                smoothstep(0.0, 0.5, tone_t)
            } else {
                1.0
            };
            let ra = stops.shadow.1 + (stops.base.1 - stops.shadow.1) * u;
            let rb = stops.shadow.2 + (stops.base.2 - stops.shadow.2) * u;
            let chroma_lim = if tone_t < 0.45 { 0.032 } else { 0.018 };
            let rc = ra.hypot(rb);
            let sc = if rc > chroma_lim {
                chroma_lim / rc
            } else {
                1.0
            };
            return (target_l, ra * sc * line_guard, rb * sc * line_guard);
        }
        return (target_l, 0.0, 0.0);
    }

    let (ramp_l, ramp_a, ramp_b) = if use_multi_stop {
        sample_ramp_oklab(stops, tone_t)
    } else {
        let sh_l = stops.shadow.0;
        let ba_l = stops.base.0;
        let hi_l = ba_l + (stops.highlight.0 - ba_l) * 0.50;
        let l = if tone_t <= 0.5 {
            sh_l + (ba_l - sh_l) * smoothstep(0.0, 0.5, tone_t)
        } else {
            ba_l + (hi_l - ba_l) * smoothstep(0.5, 1.0, tone_t)
        };
        (l, stops.base.1, stops.base.2)
    };
    let mapped_l = (ramp_l - under * 0.12 + contrast_shift).clamp(0.08, 0.94);
    let target_l = l_norm + (mapped_l - l_norm) * line_guard;
    let hl_fade = 1.0 - smoothstep(0.88, 0.98, target_l) * 0.30;
    let scale = line_guard * hl_fade;

    (target_l, ramp_a * scale, ramp_b * scale)
}

/// Applies multi-stop OKLab/OKLCH recoloring (with optional per-UV-island Ombre/Dip-Dye &
/// strand contrast) strictly inside `mask` (`0..=255`), preserving shading, line art, and alpha.
pub fn apply_oklch_recolor(img: &mut RgbaImage, mask: &[u8], params: &RecolorParams) {
    apply_oklch_recolor_with_height_map(img, mask, params, None);
}

/// Blends two OKLab colors along shortest-arc OKLCH hue/chroma when both endpoints are chromatic
/// (preventing muddy gray midpoints on complementary ombre pairs like Blue -> Yellow/Pink),
/// smoothly falling back to linear OKLab when either endpoint is neutral (Ink/Silver/White).
#[inline]
fn blend_oklab_vivid(base: (f32, f32, f32), tip: (f32, f32, f32), w: f32) -> (f32, f32, f32) {
    let l = base.0 + (tip.0 - base.0) * w;
    let lin_a = base.1 + (tip.1 - base.1) * w;
    let lin_b = base.2 + (tip.2 - base.2) * w;
    let c0 = base.1.hypot(base.2);
    let c1 = tip.1.hypot(tip.2);
    let min_c = c0.min(c1);
    if min_c <= 0.015 {
        return (l, lin_a, lin_b);
    }
    let h0 = base.2.atan2(base.1);
    let h1 = tip.2.atan2(tip.1);
    let h = h0 + wrap_hue_delta(h1, h0) * w;
    let c = c0 + (c1 - c0) * w;
    let lch_a = c * h.cos();
    let lch_b = c * h.sin();
    let lch_w = smoothstep(0.015, 0.045, min_c);
    (
        l,
        lin_a + (lch_a - lin_a) * lch_w,
        lin_b + (lch_b - lin_b) * lch_w,
    )
}

/// Extended OKLab/OKLCH recolor accepting an optional 3D-projected root-to-tip height map
/// (`0` = top crown root, `255` = bottom hair tips) that overrides 2D UV island vertical order
/// so Ombre/Dip-Dye flows physically downward even on flipped or horizontal hair UV islands.
pub fn apply_oklch_recolor_with_height_map(
    img: &mut RgbaImage,
    mask: &[u8],
    params: &RecolorParams,
    root_to_tip_map: Option<&[u8]>,
) {
    apply_oklch_recolor_with_projected_height(img, mask, params, root_to_tip_map, None);
}

/// Full-fidelity OKLab/OKLCH recolor accepting both a 3D-projected root-to-tip height map and an
/// optional projection coverage mask (`> 128` = covered by 3D hair triangles). Unprojected hair
/// islands (`cov <= 128`) or low-coverage projections automatically fall back to per-UV-island
/// vertical gradients instead of being forced to `0.0` (root-only).
pub fn apply_oklch_recolor_with_projected_height(
    img: &mut RgbaImage,
    mask: &[u8],
    params: &RecolorParams,
    root_to_tip_map: Option<&[u8]>,
    projection_coverage: Option<&[u8]>,
) {
    if params.target == RecolorTarget::Off || params.strength == 0 {
        return;
    }
    let (width, height) = img.dimensions();
    let w_usize = width as usize;
    let h_usize = height as usize;
    if mask.len() != w_usize * h_usize || w_usize == 0 || h_usize == 0 {
        return;
    }
    let ext_v_map = root_to_tip_map.filter(|m| m.len() == w_usize * h_usize);
    let ext_cov_map = projection_coverage.filter(|c| c.len() == w_usize * h_usize);

    let strength = (params.strength.min(100) as f32) / 100.0;
    let (base_stops, tip_stops_opt, eff_grad_mix) = resolve_tonal_stops(params);
    let (src_p10, src_p50, src_p90) = compute_mask_quantiles(img, mask);

    let tgt_l = base_stops.base.0;
    let tgt_c = base_stops.base.1.hypot(base_stops.base.2);
    let is_black = matches!(params.preset, RecolorPreset::Black | RecolorPreset::Ink)
        || (tgt_l < 0.24 && tgt_c < 0.04);
    let is_white = matches!(
        params.preset,
        RecolorPreset::White | RecolorPreset::Silver | RecolorPreset::Platinum
    ) || (tgt_l > 0.88 && tgt_c < 0.04);
    let use_multi_stop = params.target == RecolorTarget::Hair
        || params.shadow_hex.is_some()
        || params.highlight_hex.is_some();

    let span_lo = (src_p50 - src_p10).max(0.06);
    let span_hi = (src_p90 - src_p50).max(0.06);
    let user_contrast = (params.strand_contrast.clamp(-30, 50) as f32) / 50.0;
    let strand_amp = if params.strand_depth > 0 && params.target == RecolorTarget::Hair {
        0.055 * (params.strand_depth.min(100) as f32 / 100.0)
    } else {
        0.0
    };

    let dip_data = if let Some(tip_stops) = tip_stops_opt {
        if eff_grad_mix > 0 {
            // Inspect 3D projection coverage & active-mask height quantiles (`p05..p95`).
            // If 3D coverage is low (< 25%) or height span is flat (< 0.08), fall back cleanly to
            // per-UV-island 2D ordering; if partial (< 98%), keep `island_v` for unprojected islands.
            let (use_ext_3d, ext_v_range, need_island_fallback) = if let Some(ext) = ext_v_map {
                let total_px = w_usize * h_usize;
                let step = (total_px / 4096).max(1);
                let mut masked_samples = 0_usize;
                let mut covered_samples = 0_usize;
                let mut vals = Vec::with_capacity(2048);
                let mut i = 0_usize;
                while i < total_px {
                    if mask[i] > 128 {
                        masked_samples += 1;
                        let covered = ext_cov_map.is_none_or(|c| c[i] > 128);
                        if covered {
                            covered_samples += 1;
                            vals.push(ext[i] as f32 / 255.0);
                        }
                    }
                    i += step;
                }
                let cov_ratio = if masked_samples > 0 {
                    covered_samples as f32 / masked_samples as f32
                } else {
                    0.0
                };
                if cov_ratio >= 0.25 && vals.len() >= 24 {
                    vals.sort_by(|a, b| a.total_cmp(b));
                    let n = vals.len();
                    let lo = vals[n * 5 / 100];
                    let hi = vals[(n * 95 / 100).min(n - 1)];
                    if hi - lo >= 0.08 {
                        (true, (lo, hi), ext_cov_map.is_some() && cov_ratio < 0.98)
                    } else {
                        (false, (0.0_f32, 1.0_f32), true)
                    }
                } else {
                    (false, (0.0_f32, 1.0_f32), true)
                }
            } else {
                (false, (0.0_f32, 1.0_f32), true)
            };
            let start = (params.gradient_start.min(95) as f32) / 100.0;
            let fade = (params.gradient_fade.clamp(5, 100) as f32) / 100.0;
            let mix = (eff_grad_mix.min(100) as f32) / 100.0;
            let tip_c = tip_stops.base.1.hypot(tip_stops.base.2);
            let tip_is_black = tip_stops.base.0 < 0.24 && tip_c < 0.04;
            let tip_is_white = tip_stops.base.0 > 0.88 && tip_c < 0.04;
            Some((
                use_ext_3d,
                need_island_fallback,
                ext_v_range,
                start,
                fade,
                mix,
                tip_stops,
                tip_is_black,
                tip_is_white,
            ))
        } else {
            None
        }
    } else {
        None
    };

    let need_island_map = strand_amp > 0.0 || dip_data.as_ref().is_some_and(|d| d.1);
    let island_map = need_island_map.then(|| compute_island_vertical_map(mask, w_usize, h_usize));

    let eval_ctx = TonalEvalCtx {
        src_p10,
        src_p50,
        span_lo,
        span_hi,
        user_contrast,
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
                let l_norm = l.clamp(0.0, 1.0);

                let (mut tl, mut ta, mut tb) = eval_tonal_pixel(
                    l_norm,
                    &eval_ctx,
                    &base_stops,
                    is_black,
                    is_white,
                    use_multi_stop,
                );

                if let Some((
                    use_ext_3d,
                    _need_island_fallback,
                    ext_v_range,
                    start,
                    fade,
                    mix,
                    ref tip_stops,
                    tip_black,
                    tip_white,
                )) = dip_data
                {
                    let px_idx = row_off + x_idx;
                    let use_px_3d = use_ext_3d && ext_cov_map.is_none_or(|c| c[px_idx] > 128);
                    let v_local = if use_px_3d {
                        if let Some(ext) = ext_v_map {
                            let raw_v = ext[px_idx] as f32 / 255.0;
                            let (lo, hi) = ext_v_range;
                            ((raw_v - lo) / (hi - lo).max(1e-4)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        }
                    } else if let Some(ref imap) = island_map {
                        let gx = (x_idx / imap.step).min(imap.gw - 1);
                        let gy = (y_idx / imap.step).min(imap.gh - 1);
                        imap.v_map[gy * imap.gw + gx] as f32 / 255.0
                    } else {
                        0.0
                    };
                    let dip_w = smoothstep(start, (start + fade).min(1.05), v_local) * mix;
                    if dip_w > 1e-4 {
                        let tip_oklab = eval_tonal_pixel(
                            l_norm, &eval_ctx, tip_stops, tip_black, tip_white, true,
                        );
                        (tl, ta, tb) = blend_oklab_vivid((tl, ta, tb), tip_oklab, dip_w);
                    }
                }

                if strand_amp > 0.0 {
                    if let Some(ref imap) = island_map {
                        let gx = (x_idx / imap.step).min(imap.gw - 1);
                        let gy = (y_idx / imap.step).min(imap.gh - 1);
                        let island_id = imap.id_map[gy * imap.gw + gx];
                        if island_id > 0 {
                            let h = mix_hash(island_id.wrapping_mul(0x9E37_79B9) ^ 0x517C_C1B7);
                            let signed = (h & 0xFFFF) as f32 / 32767.5 - 1.0;
                            let line_guard = smoothstep(0.14, 0.24, l_norm);
                            tl = (tl + signed * strand_amp * line_guard).clamp(0.05, 0.96);
                        }
                    }
                }

                // Decouple chroma replacement from lightness strength so saturated opposite-hue
                // source hair (e.g. green -> Sakura, red -> Mint/Silver) never leaks residual
                // complementary pigment at default 85% strength while keeping feathered edges smooth.
                let l_eff = eff.powf(0.75);
                let c_eff = smoothstep(0.0, 0.72, eff);
                let bl_l = l + (tl - l) * l_eff;
                let bl_a = a + (ta - a) * c_eff;
                let bl_b = b + (tb - b) * c_eff;
                let (nr, ng, nb) = oklab_to_srgb(bl_l, bl_a, bl_b);
                row[p] = nr;
                row[p + 1] = ng;
                row[p + 2] = nb;
            }
        });
}

/// Applies targeted specular sheen (`Soft` / `Silk` / `Glossy`) on Hair LightMaps / MaterialMaps
/// strictly inside `hair_mask` while preserving `G` toon AO, `A` Material-ID, and ZZMI alpha slots.
pub fn apply_hair_sheen_lightmap(
    lm_img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    hair_mask: &[u8],
    sheen: HairSheenPreset,
) {
    apply_hair_sheen_lightmap_with_cutout(lm_img, target_kind, hair_mask, sheen, true);
}

/// Extended Hair sheen transform respecting `ModProfile::channel_map.zzmi_mat_r_is_cutout`.
pub fn apply_hair_sheen_lightmap_with_cutout(
    lm_img: &mut RgbaImage,
    target_kind: GlossyTargetKind,
    hair_mask: &[u8],
    sheen: HairSheenPreset,
    zzmi_mat_r_is_cutout: bool,
) {
    if sheen == HairSheenPreset::Off || target_kind.is_diffuse_only() {
        return;
    }
    let (width, height) = lm_img.dimensions();
    let w_usize = width as usize;
    if hair_mask.len() != w_usize * height as usize {
        return;
    }

    let (hoyo_r, hoyo_b, zzmi_b) = match sheen {
        HairSheenPreset::Off => return,
        HairSheenPreset::Soft => (108_u8, 64_u8, 118_u8),
        HairSheenPreset::Silk => (166_u8, 118_u8, 168_u8),
        HairSheenPreset::Glossy => (210_u8, 168_u8, 218_u8),
    };

    let raw = lm_img.as_mut();
    raw.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let row_off = y_idx * w_usize;
            for x_idx in 0..w_usize {
                let m = hair_mask[row_off + x_idx];
                if m == 0 {
                    continue;
                }
                let eff = (m as f32 / 255.0) * 0.78;
                let p = x_idx * 4;
                match target_kind {
                    GlossyTargetKind::GimiLightMap | GlossyTargetKind::HimiLightMap => {
                        row[p] = lerp_u8(row[p], hoyo_r, eff);
                        row[p + 2] = lerp_u8(row[p + 2], hoyo_b, eff);
                    }
                    GlossyTargetKind::SrmiLightMap => {
                        // Preserve HSR LightMap.R (Ambient Occlusion); boost B (specular) & subtle G.
                        let srmi_g = row[p + 1].max(hoyo_r.min(185));
                        row[p + 1] = lerp_u8(row[p + 1], srmi_g, eff * 0.45);
                        row[p + 2] = lerp_u8(row[p + 2], hoyo_b, eff);
                    }
                    GlossyTargetKind::ZzmiLightMap => {
                        row[p + 2] = lerp_u8(row[p + 2], zzmi_b, eff);
                    }
                    GlossyTargetKind::ZzmiMaterialMap => {
                        if zzmi_mat_r_is_cutout && row[p] > 16 {
                            continue;
                        }
                        row[p + 2] = lerp_u8(row[p + 2], zzmi_b, eff);
                    }
                    GlossyTargetKind::FaceDiffuse | GlossyTargetKind::BodyDiffuse => {}
                }
            }
        });
}

/// Computes the Weiszfeld L1 geometric median of OKLab samples `(L, a, b)`
/// (subsampled evenly up to `4096` points for bounded latency on 512×512 textures).
fn geo_median_oklab(points: &[(f32, f32, f32)]) -> (f32, f32, f32) {
    if points.is_empty() {
        return (0.5, 0.0, 0.0);
    }
    if points.len() <= 2 {
        return points[0];
    }
    let step = (points.len() / 4096).max(1);
    let sampled: Vec<(f32, f32, f32)> = if step > 1 {
        points.iter().step_by(step).copied().collect()
    } else {
        points.to_vec()
    };
    let inv_n = 1.0_f32 / sampled.len() as f32;
    let mut cx = 0.0_f32;
    let mut cy = 0.0_f32;
    let mut cz = 0.0_f32;
    for &(l, a, b) in &sampled {
        cx += l;
        cy += a;
        cz += b;
    }
    cx *= inv_n;
    cy *= inv_n;
    cz *= inv_n;

    const ITERS: usize = 20;
    const EPS: f32 = 1e-4;
    for _ in 0..ITERS {
        let mut wx = 0.0_f32;
        let mut wy = 0.0_f32;
        let mut wz = 0.0_f32;
        let mut w_sum = 0.0_f32;
        for &(l, a, b) in &sampled {
            let dl = l - cx;
            let da = a - cy;
            let db = b - cz;
            let d = (dl * dl + da * da + db * db).sqrt().max(EPS);
            let w = 1.0 / d;
            wx += l * w;
            wy += a * w;
            wz += b * w;
            w_sum += w;
        }
        if w_sum <= 0.0 {
            break;
        }
        let nx = wx / w_sum;
        let ny = wy / w_sum;
        let nz = wz / w_sum;
        let delta = ((nx - cx).powi(2) + (ny - cy).powi(2) + (nz - cz).powi(2)).sqrt();
        cx = nx;
        cy = ny;
        cz = nz;
        if delta < EPS {
            break;
        }
    }
    (cx, cy, cz)
}

/// Projects OKLab point `p` onto the linear tonal segment `[shade, lit]`, returning `t ∈ [0..=1]`.
#[inline]
fn seg_a(p: (f32, f32, f32), shade: (f32, f32, f32), lit: (f32, f32, f32)) -> f32 {
    let dx = lit.0 - shade.0;
    let dy = lit.1 - shade.1;
    let dz = lit.2 - shade.2;
    let denom = dx * dx + dy * dy + dz * dz;
    if denom < 1e-6 {
        return 0.5;
    }
    (((p.0 - shade.0) * dx + (p.1 - shade.1) * dy + (p.2 - shade.2) * dz) / denom).clamp(0.0, 1.0)
}

#[inline]
fn is_sky_outlier(l: f32, a: f32, b: f32, chroma: f32) -> bool {
    l > 0.72 && b < -0.03 && a < 0.015 && chroma < 0.18
}

#[inline]
fn is_skin_outlier(l: f32, a: f32, b: f32, chroma: f32) -> bool {
    if !(0.55..=0.92).contains(&l) || !(0.025..=0.14).contains(&chroma) {
        return false;
    }
    let hue = b.atan2(a);
    (0.35..=1.18).contains(&hue)
}

#[derive(Clone, Copy)]
struct PaletteSample {
    l: f32,
    a: f32,
    b: f32,
    chroma: f32,
    y_frac: f32,
}

/// Suppresses bright sky/backdrop and peach skin-tone outliers when a distinct chromatic hair
/// cluster dominates, keeping monochrome/blonde/peach hair references untouched.
fn filter_dominant_hair_cluster(non_backdrop: Vec<PaletteSample>) -> Vec<PaletteSample> {
    let total = non_backdrop.len();
    let mut no_sky: Vec<PaletteSample> = Vec::with_capacity(total);
    for &s in &non_backdrop {
        if !is_sky_outlier(s.l, s.a, s.b, s.chroma) {
            no_sky.push(s);
        }
    }
    let after_sky = if no_sky.len() >= 64 && no_sky.len() * 10 >= total * 4 {
        let non_sky_chrom: Vec<(f32, f32, f32)> = no_sky
            .iter()
            .filter(|s| s.chroma >= 0.04)
            .map(|s| (s.l, s.a, s.b))
            .collect();
        if non_sky_chrom.len() >= 48 {
            let dom = geo_median_oklab(&non_sky_chrom);
            let dom_c = dom.1.hypot(dom.2);
            let dom_h = dom.2.atan2(dom.1);
            // Keep sky-like colors only when the dominant cluster itself resembles pale sky.
            let resembles_sky =
                dom.0 > 0.68 && dom_c < 0.17 && wrap_hue_delta(dom_h, -2.0).abs() < 0.35;
            if resembles_sky {
                non_backdrop
            } else {
                no_sky
            }
        } else {
            no_sky
        }
    } else {
        non_backdrop
    };

    let sky_count = after_sky.len();
    let no_skin: Vec<PaletteSample> = after_sky
        .iter()
        .copied()
        .filter(|s| !is_skin_outlier(s.l, s.a, s.b, s.chroma))
        .collect();
    if no_skin.len() >= 64 && no_skin.len() * 20 >= sky_count * 9 {
        let chrom_no_skin: Vec<(f32, f32, f32)> = no_skin
            .iter()
            .filter(|s| s.chroma >= 0.045)
            .map(|s| (s.l, s.a, s.b))
            .collect();
        if chrom_no_skin.len() >= 48 {
            let dom = geo_median_oklab(&chrom_no_skin);
            let dom_c = dom.1.hypot(dom.2);
            let dom_h = dom.2.atan2(dom.1);
            let hair_is_skin_like =
                dom.0 >= 0.50 && dom_c <= 0.16 && wrap_hue_delta(dom_h, 0.78).abs() <= 0.45;
            if !hair_is_skin_like {
                return no_skin;
            }
        }
    }
    after_sky
}

/// Pure-Rust offline Reference-Image Hair Palette Extractor.
/// Reads a user-picked PNG/JPG/WebP/BMP/DDS reference image (bounded <= 32 MiB, <= 512px)
/// and extracts Shadow, Base, Highlight, and Tip colors plus suggested ombre & contrast.
pub fn extract_hair_palette_from_path(path: &Path) -> Result<ExtractedHairPalette, AppError> {
    let meta = std::fs::metadata(path)
        .map_err(|e| AppError::Validation(format!("Reference image not readable: {e}")))?;
    if !meta.is_file() {
        return Err(AppError::Validation(
            "Reference image path must point to a file.".to_string(),
        ));
    }
    if meta.len() > MAX_REF_IMAGE_BYTES {
        return Err(AppError::Validation(
            "Reference image exceeds 32 MiB limit.".to_string(),
        ));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "dds"
    ) {
        return Err(AppError::Validation(format!(
            "Unsupported reference image format: .{ext}"
        )));
    }

    let rgba: RgbaImage = if ext == "dds" {
        let (_, img) = decode_dds_to_image_bounded(path, MAX_REF_IMAGE_DIM)?;
        img.to_rgba8()
    } else {
        let img = crate::platform::images::decode_bounded_image_from_path(path)
            .map_err(|e| AppError::Validation(format!("Failed to decode image: {e}")))?;
        let resized = if img.width() > MAX_REF_IMAGE_DIM || img.height() > MAX_REF_IMAGE_DIM {
            img.resize(MAX_REF_IMAGE_DIM, MAX_REF_IMAGE_DIM, FilterType::Triangle)
        } else {
            img
        };
        resized.to_rgba8()
    };

    extract_hair_palette_from_rgba(&rgba)
}

/// Core statistical palette extractor (callable directly from unit tests and image picker command).
/// Uses Weiszfeld OKLab geometric median, dominant hair-cluster outlier filtering (suppressing
/// sky/backdrop/skin contamination), and linear `[shade, lit]` segment projection for ramp coherence.
pub fn extract_hair_palette_from_rgba(rgba: &RgbaImage) -> Result<ExtractedHairPalette, AppError> {
    let (w, h) = rgba.dimensions();
    if w < 4 || h < 4 {
        return Err(AppError::Validation(
            "Reference image is too small (minimum 4x4).".to_string(),
        ));
    }
    let raw = rgba.as_raw();
    let mut pixels: Vec<PaletteSample> = Vec::with_capacity((w as usize) * (h as usize) / 2);
    let mut non_backdrop: Vec<PaletteSample> = Vec::new();

    for y in 0..h as usize {
        let y_frac = y as f32 / (h.saturating_sub(1).max(1)) as f32;
        for x in 0..w as usize {
            let p = (y * w as usize + x) * 4;
            if raw[p + 3] < 128 {
                continue;
            }
            let (ok_l, ok_a, ok_b) = srgb_to_oklab(raw[p], raw[p + 1], raw[p + 2]);
            let chroma = ok_a.hypot(ok_b);
            let sample = PaletteSample {
                l: ok_l,
                a: ok_a,
                b: ok_b,
                chroma,
                y_frac,
            };
            pixels.push(sample);
            // Filter flat near-pure white/black studio backdrops when richer pixels exist.
            let is_backdrop = (ok_l > 0.96 && chroma < 0.012) || (ok_l < 0.04 && chroma < 0.012);
            if !is_backdrop {
                non_backdrop.push(sample);
            }
        }
    }

    let sample_set = if non_backdrop.len() >= 64 {
        filter_dominant_hair_cluster(non_backdrop)
    } else {
        pixels
    };
    if sample_set.len() < 16 {
        return Err(AppError::Validation(
            "Reference image does not contain enough opaque pixels.".to_string(),
        ));
    }

    let mut lums: Vec<f32> = sample_set.iter().map(|p| p.l).collect();
    lums.sort_by(|a, b| a.total_cmp(b));
    let n = lums.len();
    let p10 = lums[n / 10];
    let p45 = lums[(n * 45) / 100];
    let p82 = lums[(n * 82) / 100];
    let p97 = lums[((n * 97) / 100).min(n - 1)];

    let mut shadow_pts = Vec::new();
    let mut base_pts = Vec::new();
    let mut hi_pts = Vec::new();
    let mut tip_pts = Vec::new();

    for s in &sample_set {
        let lab = (s.l, s.a, s.b);
        if s.l <= p10 {
            shadow_pts.push(lab);
        }
        if s.l >= p45 && s.l <= p82 {
            base_pts.push(lab);
        }
        if s.l >= p97 {
            hi_pts.push(lab);
        }
        if s.y_frac >= 0.78 {
            tip_pts.push(lab);
        }
    }

    let all_pts: Vec<(f32, f32, f32)> = sample_set.iter().map(|s| (s.l, s.a, s.b)).collect();
    let raw_base_lab = if base_pts.is_empty() {
        geo_median_oklab(&all_pts)
    } else {
        geo_median_oklab(&base_pts)
    };
    let raw_base_rgb = oklab_to_srgb(raw_base_lab.0, raw_base_lab.1, raw_base_lab.2);
    let shadow_lab = if shadow_pts.is_empty() {
        derive_tonal_stops_from_rgb(raw_base_rgb).shadow
    } else {
        geo_median_oklab(&shadow_pts)
    };
    let hi_lab = if hi_pts.is_empty() {
        derive_tonal_stops_from_rgb(raw_base_rgb).highlight
    } else {
        geo_median_oklab(&hi_pts)
    };

    // Gently project base onto the `[shade, lit]` linear segment so shadow/base/highlight stay coherent.
    let base_t = seg_a(raw_base_lab, shadow_lab, hi_lab);
    let proj_base = (
        shadow_lab.0 + (hi_lab.0 - shadow_lab.0) * base_t,
        shadow_lab.1 + (hi_lab.1 - shadow_lab.1) * base_t,
        shadow_lab.2 + (hi_lab.2 - shadow_lab.2) * base_t,
    );
    let base_lab = (
        raw_base_lab.0 + (proj_base.0 - raw_base_lab.0) * 0.35,
        raw_base_lab.1 + (proj_base.1 - raw_base_lab.1) * 0.35,
        raw_base_lab.2 + (proj_base.2 - raw_base_lab.2) * 0.35,
    );

    let raw_tip_lab = if tip_pts.len() >= 12 {
        geo_median_oklab(&tip_pts)
    } else {
        base_lab
    };

    // Detect if tip color significantly differs from midtone base (indicates ombre / dip-dye).
    let tip_delta = ((base_lab.0 - raw_tip_lab.0).powi(2)
        + ((base_lab.1 - raw_tip_lab.1) * 2.0).powi(2)
        + ((base_lab.2 - raw_tip_lab.2) * 2.0).powi(2))
    .sqrt();
    let tip_lab = if tip_delta >= 0.14 {
        raw_tip_lab
    } else {
        let tip_t = seg_a(raw_tip_lab, shadow_lab, hi_lab);
        let proj_tip = (
            shadow_lab.0 + (hi_lab.0 - shadow_lab.0) * tip_t,
            shadow_lab.1 + (hi_lab.1 - shadow_lab.1) * tip_t,
            shadow_lab.2 + (hi_lab.2 - shadow_lab.2) * tip_t,
        );
        (
            raw_tip_lab.0 + (proj_tip.0 - raw_tip_lab.0) * 0.5,
            raw_tip_lab.1 + (proj_tip.1 - raw_tip_lab.1) * 0.5,
            raw_tip_lab.2 + (proj_tip.2 - raw_tip_lab.2) * 0.5,
        )
    };

    let base = oklab_to_srgb(base_lab.0, base_lab.1, base_lab.2);
    let shadow = oklab_to_srgb(shadow_lab.0, shadow_lab.1, shadow_lab.2);
    let highlight = oklab_to_srgb(hi_lab.0, hi_lab.1, hi_lab.2);
    let tip = oklab_to_srgb(tip_lab.0, tip_lab.1, tip_lab.2);

    let suggested_gradient_mix = if tip_delta >= 0.14 {
        ((tip_delta * 260.0).round() as u8).clamp(35, 78)
    } else {
        0
    };

    // Estimate strand contrast from horizontal + vertical luminance variation.
    let mut grad_sum = 0.0_f64;
    let mut grad_n = 0_usize;
    let stride_y = (h as usize / 64).max(1);
    let stride_x = (w as usize / 64).max(1);
    for y in (1..(h as usize - 1)).step_by(stride_y) {
        for x in (1..(w as usize - 1)).step_by(stride_x) {
            let p = (y * w as usize + x) * 4;
            if raw[p + 3] < 128 {
                continue;
            }
            let pr = p + 4;
            let pd = ((y + 1) * w as usize + x) * 4;
            let lc = srgb_to_oklab(raw[p], raw[p + 1], raw[p + 2]).0;
            let lr = srgb_to_oklab(raw[pr], raw[pr + 1], raw[pr + 2]).0;
            let ld = srgb_to_oklab(raw[pd], raw[pd + 1], raw[pd + 2]).0;
            grad_sum += ((lc - lr).abs() + (lc - ld).abs()) as f64;
            grad_n += 1;
        }
    }
    let avg_grad = if grad_n > 0 {
        (grad_sum / grad_n as f64) as f32
    } else {
        0.05
    };
    let span = (p97 - p10).max(0.10);
    let contrast_ratio = (avg_grad / span).clamp(0.0, 1.0);
    let suggested_contrast = (((contrast_ratio - 0.18) * 90.0).round() as i8).clamp(-10, 35);

    Ok(ExtractedHairPalette {
        base_hex: format_hex_rgb(base.0, base.1, base.2),
        shadow_hex: format_hex_rgb(shadow.0, shadow.1, shadow.2),
        highlight_hex: format_hex_rgb(highlight.0, highlight.1, highlight.2),
        tip_hex: format_hex_rgb(tip.0, tip.1, tip.2),
        suggested_gradient_mix,
        suggested_contrast,
        sampled_pixels: sample_set.len() as u32,
    })
}
