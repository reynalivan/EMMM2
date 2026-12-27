//! Stage 3B: 5-Axis Weighted Evidence Texture Role Classifier + `Ambiguous` Guard.
//!
//! Replaces V1's brittle `if/continue` filename cascade with multi-evidence scoring across:
//! 1. Hardware DXGI header & dimensions (148-byte zero-decode read).
//! 2. INI GPU slot binding & same-draw-call co-occurrence (`ps-t0..t8`, `ORFix` draw membership).
//! 3. 3D geometry anatomy context (`DrawAnatomyKind` from `geometry_probe`).
//! 4. Selective 64x64 channel mathematics (`channel_math`: multi-peak alpha, RGB correlation,
//!    tangent-space unit-vector check, 1D ramp variance, Sobel energy, OKLab skin ratio).
//! 5. Word-boundary tokenized filename priors (lowest weight; immune to substring traps like
//!    `GlowSkirtDiffuse.dds` or `FaceAccessoryDiffuse.dds`).

use super::channel_math::probe_channel_stats;
use super::ini_ast::IniProfileScan;
use super::primitives::{
    expression_face_penalty, is_excluded_non_skin_diffuse, GLOSSY_BACKUP_SUFFIX,
};
use super::types::{
    DrawAnatomyKind, ModPackagingKind, RoleConfidence, TextureProfileEntry, TextureSemanticRole,
};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::mods::dds_inspector::{inspect_dds_file, DdsHeaderInfo};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;
const IGNORED_DIR_TOKENS: &[&str] = &["/toggles/", "/res_gui/", "/buttonui/", "/ui_icons/"];

/// Minimum margin (`top1 - top2`) required for a confident automated classification.
pub(super) const AMBIGUITY_MARGIN: f32 = 15.0;
/// Margin threshold below which Stage 3 triggers a 64x64 channel-math probe to disambiguate.
const CHANNEL_PROBE_MARGIN: f32 = 38.0;

#[derive(Debug, Clone)]
struct RawDdsMeta {
    rel_path: String,
    lower: String,
    source_path: PathBuf,
    header: DdsHeaderInfo,
    bound_slot: Option<String>,
    in_orfix_draw: bool,
    in_hair_ini: bool,
    three_slot_orfix_slot: Option<String>,
    ini_referenced: bool,
    anatomy: DrawAnatomyKind,
    tokens: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct RoleScoreCard {
    scores: BTreeMap<TextureSemanticRole, f32>,
    reasons: Vec<(TextureSemanticRole, f32, String)>,
}

impl RoleScoreCard {
    fn add(&mut self, role: TextureSemanticRole, delta: f32, reason: impl Into<String>) {
        *self.scores.entry(role).or_insert(0.0) += delta;
        if delta > 0.0 {
            self.reasons.push((role, delta, reason.into()));
        }
    }

    fn top_two(&self) -> ((TextureSemanticRole, f32), (TextureSemanticRole, f32)) {
        let mut pairs: Vec<(TextureSemanticRole, f32)> =
            self.scores.iter().map(|(&r, &s)| (r, s)).collect();
        pairs.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        let first = pairs
            .first()
            .copied()
            .unwrap_or((TextureSemanticRole::Unknown, 0.0));
        let second = pairs
            .get(1)
            .copied()
            .unwrap_or((TextureSemanticRole::Unknown, 0.0));
        (first, second)
    }

    fn margin(&self) -> f32 {
        let (first, second) = self.top_two();
        (first.1 - second.1.max(0.0)).max(0.0)
    }

    fn top_reasons_for(&self, winner: TextureSemanticRole) -> Vec<String> {
        let mut list: Vec<(f32, &str)> = self
            .reasons
            .iter()
            .filter(|(r, _, _)| *r == winner)
            .map(|(_, w, s)| (*w, s.as_str()))
            .collect();
        list.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut out = Vec::new();
        for (_, label) in list {
            if !out.iter().any(|s| s == label) {
                out.push(label.to_string());
                if out.len() >= 4 {
                    break;
                }
            }
        }
        out
    }
}

fn backup_source_for(path: &Path) -> PathBuf {
    let bak = crate::modules::library::application::ini::write::backup_path_with_suffix(
        path,
        GLOSSY_BACKUP_SUFFIX,
    );
    if bak.is_file() {
        bak
    } else {
        path.to_path_buf()
    }
}

fn is_ignored_rel(rel_path: &str, ini_referenced_textures: &BTreeSet<String>) -> bool {
    let norm_clean = rel_path.replace('\\', "/");
    let lower_clean = norm_clean.to_ascii_lowercase();
    let normalized = format!("/{lower_clean}");
    if normalized.ends_with(".bak") || normalized.ends_with(GLOSSY_BACKUP_SUFFIX) {
        return true;
    }
    if normalized.split('/').any(|seg| seg.starts_with('.')) {
        return true;
    }
    // Keep textures living inside `DISABLED .../` variant subfolders when an active INI
    // explicitly binds them (common in 3DMigoto merged mods like SRMI `bronya_nude_halfnude_ol_v20`).
    let in_disabled_dir = normalized
        .split('/')
        .any(|seg| seg.starts_with("disabled ") || seg.starts_with("disabled_"));
    if in_disabled_dir && !ini_referenced_textures.contains(&lower_clean) {
        return true;
    }
    IGNORED_DIR_TOKENS
        .iter()
        .any(|tok| normalized.contains(tok))
}

fn is_bc5_normal(h: &DdsHeaderInfo) -> bool {
    matches!(h.dxgi_format, Some(83 | 84))
        || matches!(h.fourcc.as_deref(), Some("BC5U" | "BC5S" | "ATI2"))
}

fn is_valid_game_texture_dim(w: u32, h: u32) -> bool {
    if w.is_power_of_two() && h.is_power_of_two() {
        return true;
    }
    // Accept 256px-aligned atlas resolutions used by high-res mods (e.g. SRMI Bronya `5120x4096`)
    // while continuing to reject UI preview cards (e.g. `904x1260`, `1920x1080`).
    w >= 256
        && h >= 256
        && w.is_multiple_of(256)
        && h.is_multiple_of(256)
        && w.max(h) <= w.min(h).saturating_mul(4)
}

/// Splits filename stem on separators (`_`, `-`, `.`, space) AND camelCase boundaries so
/// `GlowSkirtDiffuse` -> `["glow", "skirt", "diffuse"]` and `FaceAccessoryDiffuse` ->
/// `["face", "accessory", "diffuse"]`.
pub(super) fn tokenize_filename_stem(rel_path: &str) -> Vec<String> {
    let fname = rel_path.rsplit(['/', '\\']).next().unwrap_or(rel_path);
    let stem = fname
        .strip_suffix(".dds")
        .or_else(|| fname.strip_suffix(".DDS"))
        .unwrap_or(fname);
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = stem.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(cur.to_ascii_lowercase());
                cur.clear();
            }
            continue;
        }
        let prev = i.checked_sub(1).and_then(|p| chars.get(p).copied());
        let next = chars.get(i + 1).copied();
        let camel_break = ch.is_ascii_uppercase()
            && prev.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || (p.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase()))
            });
        if camel_break && !cur.is_empty() {
            tokens.push(cur.to_ascii_lowercase());
            cur.clear();
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        tokens.push(cur.to_ascii_lowercase());
    }
    tokens
}

fn token_base(tok: &str) -> &str {
    tok.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn has_token(tokens: &[String], needle: &str) -> bool {
    tokens.iter().any(|t| token_base(t) == needle)
}

fn has_adjacent(tokens: &[String], a: &str, b: &str) -> bool {
    tokens
        .windows(2)
        .any(|w| token_base(&w[0]) == a && token_base(&w[1]) == b)
}

fn has_face_accessory_modifier(tokens: &[String]) -> bool {
    tokens.iter().any(|t| {
        matches!(
            t.as_str(),
            "accessory"
                | "accessories"
                | "acc"
                | "mask"
                | "glasses"
                | "goggles"
                | "hat"
                | "ribbon"
                | "veil"
                | "scarf"
                | "earring"
                | "earrings"
                | "visor"
                | "ornament"
                | "prop"
        )
    })
}

fn has_face_delete_modifier(tokens: &[String]) -> bool {
    tokens.iter().any(|t| {
        matches!(
            token_base(t),
            "delete"
                | "blank"
                | "empty"
                | "hide"
                | "transparent"
                | "none"
                | "clear"
                | "remove"
                | "outline"
                | "sdf"
        )
    })
}

fn has_raw_face_word(tokens: &[String]) -> bool {
    tokens
        .iter()
        .any(|t| matches!(token_base(t), "face" | "facehead" | "facediffuse"))
}

fn has_weapon_or_prop_token(tokens: &[String]) -> bool {
    tokens.iter().any(|t| {
        matches!(
            token_base(t),
            "weapon"
                | "axe"
                | "guitar"
                | "sword"
                | "claymore"
                | "polearm"
                | "lance"
                | "spear"
                | "catalyst"
                | "gun"
                | "saw"
                | "blade"
                | "scythe"
                | "staff"
                | "shield"
                | "wing"
                | "wings"
                | "glider"
                | "halo"
                | "prop"
        )
    })
}

fn has_srmi_face_head_a_token(tokens: &[String], game_type: GameType) -> bool {
    if game_type != GameType::Srmi
        || has_face_accessory_modifier(tokens)
        || has_face_delete_modifier(tokens)
    {
        return false;
    }
    has_token(tokens, "heada") || has_adjacent(tokens, "head", "a")
}

fn has_srmi_eye_head_b_token(tokens: &[String], game_type: GameType) -> bool {
    game_type == GameType::Srmi && (has_token(tokens, "headb") || has_adjacent(tokens, "head", "b"))
}

fn has_stocking_map_token(tokens: &[String]) -> bool {
    has_token(tokens, "stockingmap")
        || has_adjacent(tokens, "stocking", "map")
        || has_token(tokens, "silklightmap")
        || has_adjacent(tokens, "silk", "lightmap")
}

fn has_point_or_ramp_token(tokens: &[String]) -> bool {
    has_token(tokens, "pointmap")
        || has_adjacent(tokens, "point", "map")
        || has_token(tokens, "noisemap")
        || has_adjacent(tokens, "noise", "map")
        || has_token(tokens, "rgbmap")
        || has_adjacent(tokens, "rgb", "map")
        || has_token(tokens, "environmentmap")
        || has_adjacent(tokens, "environment", "map")
        || has_token(tokens, "envmap")
        || has_token(tokens, "starryskymask")
        || (has_token(tokens, "starry") && has_token(tokens, "mask"))
}

fn has_eye_or_feature_token(tokens: &[String], game_type: GameType) -> bool {
    if has_srmi_eye_head_b_token(tokens, game_type) {
        return true;
    }
    tokens.iter().any(|t| {
        matches!(
            token_base(t),
            "eye" | "eyes" | "iris" | "pupil" | "sclera" | "lash" | "lashes" | "brow" | "brows"
        )
    })
}

fn has_face_token(tokens: &[String]) -> bool {
    if has_face_accessory_modifier(tokens) || has_face_delete_modifier(tokens) {
        return false;
    }
    has_raw_face_word(tokens)
}

fn has_hair_token(tokens: &[String], game_type: GameType) -> bool {
    if has_face_token(tokens)
        || has_raw_face_word(tokens)
        || has_srmi_face_head_a_token(tokens, game_type)
        || has_srmi_eye_head_b_token(tokens, game_type)
        || has_weapon_or_prop_token(tokens)
    {
        return false;
    }
    if tokens
        .iter()
        .any(|t| matches!(t.as_str(), "hair" | "bang" | "bangs" | "ponytail" | "ahoge"))
    {
        return true;
    }
    // On GIMI, `*Head*` diffuse/lightmap sheets carry hair (face is `*FaceHead*`).
    game_type == GameType::Gimi && has_token(tokens, "head")
}

fn preferred_diffuse_role(m: &RawDdsMeta, game_type: GameType) -> TextureSemanticRole {
    if has_eye_or_feature_token(&m.tokens, game_type) {
        TextureSemanticRole::EyeOrFeatureMap
    } else if has_face_token(&m.tokens)
        || has_srmi_face_head_a_token(&m.tokens, game_type)
        || (m.anatomy == DrawAnatomyKind::Face
            && !has_face_accessory_modifier(&m.tokens)
            && !has_face_delete_modifier(&m.tokens))
    {
        TextureSemanticRole::FaceDiffuse
    } else if has_weapon_or_prop_token(&m.tokens) || m.anatomy == DrawAnatomyKind::Weapon {
        TextureSemanticRole::BodyDiffuse
    } else if has_hair_token(&m.tokens, game_type)
        || (m.anatomy == DrawAnatomyKind::HeadHair && game_type != GameType::Efmi)
    {
        TextureSemanticRole::HairDiffuse
    } else {
        TextureSemanticRole::BodyDiffuse
    }
}

pub(super) fn variant_group_of(rel_path: &str, packaging: ModPackagingKind) -> String {
    if packaging != ModPackagingKind::MultiVariantSubdirs {
        return "root".to_string();
    }
    let norm = rel_path.replace('\\', "/");
    let Some((first_dir, _rest)) = norm.split_once('/') else {
        return "root".to_string();
    };
    let low = first_dir.trim().to_ascii_lowercase();
    if low.is_empty()
        || matches!(
            low.as_str(),
            "textures"
                | "texture"
                | "tex"
                | "maps"
                | "dds"
                | "meshes"
                | "mesh"
                | "buffer"
                | "buffers"
                | "assets"
                | "files"
                | "resources"
                | "res"
                | "body"
                | "head"
                | "face"
                | "hair"
                | "dress"
                | "extra"
                | "component"
                | "components"
        )
    {
        "root".to_string()
    } else {
        first_dir.to_string()
    }
}

fn has_diffuse_role_token(tokens: &[String]) -> bool {
    if has_token(tokens, "diffuse")
        || has_token(tokens, "diffusemap")
        || has_token(tokens, "basecolor")
        || has_adjacent(tokens, "base", "color")
        || tokens.last().is_some_and(|t| token_base(t) == "color")
    {
        return true;
    }
    // `albedo` at token index 0 (e.g. Genshin character `AlbedoBodyLightMap.dds`) is a character
    // name, NOT a diffuse role token — only treat `albedo` as role when standalone or trailing.
    tokens.len() == 1 && token_base(&tokens[0]) == "albedo"
        || (tokens.len() >= 2 && tokens[1..].iter().any(|t| token_base(t) == "albedo"))
}

fn has_lightmap_role_token(tokens: &[String]) -> bool {
    (has_token(tokens, "lightmap") || has_adjacent(tokens, "light", "map"))
        && !has_adjacent(tokens, "high", "light")
}

fn has_materialmap_role_token(tokens: &[String]) -> bool {
    has_token(tokens, "materialmap")
        || has_adjacent(tokens, "material", "map")
        || has_token(tokens, "highlightmap")
        || (has_adjacent(tokens, "high", "light") && has_token(tokens, "map"))
        || has_token(tokens, "mmap")
}

fn has_normal_role_token(tokens: &[String]) -> bool {
    has_token(tokens, "normalmap")
        || has_token(tokens, "nomalmap")
        || has_adjacent(tokens, "normal", "map")
        || has_adjacent(tokens, "nomal", "map")
        || tokens
            .last()
            .is_some_and(|t| matches!(token_base(t), "normal" | "nomal"))
}

fn has_gimi_shadow_token(tokens: &[String]) -> bool {
    has_token(tokens, "shadow") && !has_token(tokens, "ramp") && !has_token(tokens, "shadowramp")
}

fn has_shadow_ramp_token(tokens: &[String]) -> bool {
    has_token(tokens, "shadowramp")
        || has_adjacent(tokens, "shadow", "ramp")
        || has_token(tokens, "rampmap")
        || has_adjacent(tokens, "ramp", "map")
        || (has_token(tokens, "metalmap") && has_token(tokens, "ramp"))
}

fn has_metal_map_token(tokens: &[String]) -> bool {
    has_token(tokens, "metalmap") || has_adjacent(tokens, "metal", "map")
}

fn has_transparency_mask_token(tokens: &[String]) -> bool {
    has_token(tokens, "transparencymask")
        || has_adjacent(tokens, "transparency", "mask")
        || has_token(tokens, "alphamask")
        || has_adjacent(tokens, "alpha", "mask")
        || has_token(tokens, "idmap")
}

fn has_emission_role_token(tokens: &[String]) -> bool {
    has_token(tokens, "fxmap")
        || has_token(tokens, "effectmap")
        || has_adjacent(tokens, "effect", "map")
        || has_token(tokens, "glowmap")
        || has_token(tokens, "glowmask")
        || has_adjacent(tokens, "glow", "map")
        || has_adjacent(tokens, "glow", "mask")
        || has_token(tokens, "emission")
        || has_token(tokens, "emissive")
        || has_token(tokens, "lightmask")
        || has_adjacent(tokens, "light", "mask")
        || has_token(tokens, "eyestar")
}

fn strip_role_key(rel_path: &str) -> (String, String) {
    let norm = rel_path.replace('\\', "/");
    let (dir, fname) = norm
        .rsplit_once('/')
        .map(|(d, f)| (d.to_ascii_lowercase(), f.to_ascii_lowercase()))
        .unwrap_or_else(|| (String::new(), norm.to_ascii_lowercase()));
    let mut stem = fname.strip_suffix(".dds").unwrap_or(&fname).to_string();
    for tok in [
        "transparencymask",
        "transparency_mask",
        "highlightmap",
        "materialmap",
        "material_map",
        "shadowramp",
        "normalmap",
        "normal_map",
        "nomalmap",
        "nomal_map",
        "lightmap",
        "light_map",
        "metalmap",
        "metal_map",
        "alphamask",
        "alpha_mask",
        "diffusemap",
        "diffuse_map",
        "basecolor",
        "base_color",
        "diffuse",
        "albedo",
        "shadow",
        "normal",
        "mmap",
    ] {
        if stem.contains(tok) {
            stem = stem.replace(tok, "");
        }
    }
    let clean = stem.replace(['_', '-', ' '], "");
    (dir, clean)
}

/// Applies Axes 1 (Hardware DXGI), 2 (INI GPU Slot), 3 (3D Draw Anatomy), and 5 (Word Tokens).
fn score_base_axes(m: &RawDdsMeta, game_type: GameType, has_mod_orfix: bool) -> RoleScoreCard {
    let mut card = RoleScoreCard::default();
    let diff_role = preferred_diffuse_role(m, game_type);

    // Dedicated non-albedo auxiliary map tokens take priority before tiny-LUT heuristics.
    if has_stocking_map_token(&m.tokens) {
        card.add(
            TextureSemanticRole::StockingMap,
            105.0,
            "token:stocking_map",
        );
        return card;
    }
    if has_point_or_ramp_token(&m.tokens) {
        card.add(
            TextureSemanticRole::PointOrRampMap,
            105.0,
            "token:point_or_ramp_map",
        );
        return card;
    }

    // Axis 1: Unconditional hardware formats & dimensions.
    if m.header.width <= 16
        && m.header.height <= 16
        && !has_diffuse_role_token(&m.tokens)
        && !has_lightmap_role_token(&m.tokens)
        && !has_materialmap_role_token(&m.tokens)
        && !has_normal_role_token(&m.tokens)
        && !has_metal_map_token(&m.tokens)
        && !has_transparency_mask_token(&m.tokens)
        && !has_gimi_shadow_token(&m.tokens)
        && !has_shadow_ramp_token(&m.tokens)
    {
        // Tiny shader constant / numeric LUT textures (e.g. GIMI `BufferValues/int_opacity/0..255.dds`).
        card.add(
            TextureSemanticRole::UiOrPreview,
            115.0,
            format!("dim:tiny-lut({}x{})", m.header.width, m.header.height),
        );
        return card;
    }
    if !is_valid_game_texture_dim(m.header.width, m.header.height) && !m.ini_referenced {
        card.add(
            TextureSemanticRole::UiOrPreview,
            120.0,
            format!("dim:non-POT({}x{})", m.header.width, m.header.height),
        );
        return card;
    }
    if is_bc5_normal(&m.header) {
        card.add(TextureSemanticRole::NormalMap, 120.0, "DXGI:BC5");
        return card;
    }
    if m.header.height <= 32
        && m.header.width >= 128
        && m.header.width >= m.header.height.saturating_mul(4)
    {
        card.add(
            TextureSemanticRole::ShadowRamp,
            115.0,
            format!("dim:1D-ramp({}x{})", m.header.width, m.header.height),
        );
        return card;
    }
    // Known Endfield shared face SDF texture hash (`9750205d`) — never treat as skin/body albedo.
    if game_type == GameType::Efmi && m.lower.contains("9750205d") {
        card.add(
            TextureSemanticRole::ShadowRamp,
            115.0,
            "EFMI:face_sdf_9750205d",
        );
        return card;
    }

    // Axis 1B: sRGB vs Linear DXGI color-space priors.
    if m.header.is_srgb {
        card.add(diff_role, 26.0, "DXGI:sRGB");
        card.add(
            TextureSemanticRole::NormalMap,
            -22.0,
            "DXGI:sRGB-anti-normal",
        );
    } else {
        card.add(TextureSemanticRole::LightMap, 12.0, "DXGI:linear");
        card.add(TextureSemanticRole::MaterialMap, 10.0, "DXGI:linear");
        card.add(TextureSemanticRole::NormalMap, 12.0, "DXGI:linear");
    }

    // Axis 2: INI GPU slot binding (per-game shader slot convention).
    if let Some(ref slot) = m.bound_slot {
        let orfix_ctx = m.in_orfix_draw || (game_type == GameType::Gimi && has_mod_orfix);
        let three_slot = m.three_slot_orfix_slot.as_deref();
        match game_type {
            GameType::Gimi => match three_slot {
                // Canonical GIMI 3-slot ORFix contract (`run = CommandList\global\ORFix\ORFix`):
                // ps-t0 = NormalMap (linear), ps-t1 = Diffuse (sRGB), ps-t2 = LightMap (linear).
                Some("ps-t0") => {
                    if !m.header.is_srgb || has_normal_role_token(&m.tokens) {
                        card.add(
                            TextureSemanticRole::NormalMap,
                            58.0,
                            "slot:ORFix-3slot-t0(normal)",
                        );
                    } else {
                        card.add(TextureSemanticRole::NormalMap, 24.0, "slot:ORFix-3slot-t0");
                        card.add(diff_role, 26.0, "slot:ORFix-3slot-t0(sRGB)");
                    }
                }
                Some("ps-t1") => {
                    if m.header.is_srgb {
                        card.add(diff_role, 64.0, "slot:ORFix-3slot-t1(albedo)");
                    } else {
                        card.add(diff_role, 28.0, "slot:ORFix-3slot-t1");
                        card.add(
                            TextureSemanticRole::LightMap,
                            26.0,
                            "slot:ORFix-3slot-t1(lin)",
                        );
                    }
                }
                Some("ps-t2") => {
                    card.add(
                        TextureSemanticRole::LightMap,
                        60.0,
                        "slot:ORFix-3slot-t2(lightmap)",
                    );
                }
                _ => match slot.as_str() {
                    "ps-t0" | "this" => {
                        if orfix_ctx && !m.header.is_srgb {
                            card.add(
                                TextureSemanticRole::NormalMap,
                                44.0,
                                "slot:ps-t0(ORFix-lin)",
                            );
                        } else {
                            card.add(diff_role, 46.0, format!("slot:{slot}"));
                        }
                    }
                    "ps-t1" => {
                        if orfix_ctx && m.header.is_srgb && !has_diffuse_role_token(&m.tokens) {
                            card.add(TextureSemanticRole::LightMap, 34.0, "slot:ps-t1");
                            card.add(diff_role, 24.0, "slot:ps-t1(ORFix-sRGB)");
                        } else {
                            card.add(TextureSemanticRole::LightMap, 46.0, "slot:ps-t1");
                        }
                    }
                    "ps-t2" => {
                        if orfix_ctx && !m.header.is_srgb && has_gimi_shadow_token(&m.tokens) {
                            card.add(
                                TextureSemanticRole::LightMap,
                                50.0,
                                "slot:ps-t2(ORFix-Shadow)",
                            );
                        } else if !m.header.is_srgb {
                            card.add(TextureSemanticRole::LightMap, 26.0, "slot:ps-t2");
                            card.add(TextureSemanticRole::ShadowRamp, 22.0, "slot:ps-t2");
                        }
                    }
                    _ => {}
                },
            },
            GameType::Srmi | GameType::Himi => match slot.as_str() {
                "ps-t0" | "this" => card.add(diff_role, 48.0, format!("slot:{slot}")),
                "ps-t1" => card.add(TextureSemanticRole::LightMap, 48.0, "slot:ps-t1"),
                _ => {}
            },
            GameType::Zzmi => match slot.as_str() {
                "ps-t3" => card.add(diff_role, 54.0, "slot:ps-t3"),
                "ps-t4" => card.add(TextureSemanticRole::NormalMap, 54.0, "slot:ps-t4"),
                "ps-t5" => card.add(TextureSemanticRole::LightMap, 54.0, "slot:ps-t5"),
                "ps-t6" => card.add(TextureSemanticRole::MaterialMap, 54.0, "slot:ps-t6"),
                _ => {}
            },
            GameType::Efmi | GameType::Wwmi => match slot.as_str() {
                "ps-t0" | "this" if m.header.is_srgb => {
                    card.add(diff_role, 44.0, format!("slot:{slot}"))
                }
                "ps-t1" if !m.header.is_srgb => {
                    card.add(TextureSemanticRole::NormalMap, 34.0, "slot:ps-t1");
                    card.add(TextureSemanticRole::LightMap, 28.0, "slot:ps-t1");
                }
                _ => {}
            },
        }
    }

    // Axis 3: 3D Geometry anatomy context boosts the matching diffuse subtype.
    match m.anatomy {
        DrawAnatomyKind::Face
            if !has_face_accessory_modifier(&m.tokens) && !has_face_delete_modifier(&m.tokens) =>
        {
            card.add(TextureSemanticRole::FaceDiffuse, 18.0, "3d:face");
        }
        DrawAnatomyKind::HeadHair if !has_weapon_or_prop_token(&m.tokens) => {
            // For EFMI/ZZMI hash/component textures, defer HairDiffuse vs Face/BodyDiffuse to
            // the OKLab skin-ratio gate below so faces (`Perlica`, `Chen Qianyu`, `Ardelia`)
            // never get blindly promoted to HairDiffuse.
            if !matches!(game_type, GameType::Efmi | GameType::Zzmi) {
                card.add(TextureSemanticRole::HairDiffuse, 14.0, "3d:head_hair");
            }
        }
        DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs => {
            if m.header.is_srgb && m.bound_slot.is_some() {
                card.add(TextureSemanticRole::BodyDiffuse, 8.0, "3d:body");
            }
        }
        DrawAnatomyKind::Face
        | DrawAnatomyKind::HeadHair
        | DrawAnatomyKind::Weapon
        | DrawAnatomyKind::Accessory
        | DrawAnatomyKind::Unknown => {}
    }

    // Face delete / blank / SDF masks (`Xinyan/FaceDelete.dds`, `FaceBlank.dds`, `FaceOutline.dds`)
    // must NEVER be promoted to FaceDiffuse or BodyDiffuse.
    if has_raw_face_word(&m.tokens) && has_face_delete_modifier(&m.tokens) {
        card.add(
            TextureSemanticRole::TransparencyMask,
            92.0,
            "token:face_delete_mask",
        );
        card.add(TextureSemanticRole::FaceDiffuse, -80.0, "anti:face_delete");
        card.add(TextureSemanticRole::BodyDiffuse, -40.0, "anti:face_delete");
    }

    // Dedicated non-albedo auxiliary map tokens (SRMI StockingMap, ZZMI PointMap, Eye/HeadB).
    if has_stocking_map_token(&m.tokens) {
        card.add(
            TextureSemanticRole::StockingMap,
            105.0,
            "token:stocking_map",
        );
        return card;
    }
    if has_point_or_ramp_token(&m.tokens) {
        card.add(
            TextureSemanticRole::PointOrRampMap,
            105.0,
            "token:point_or_ramp_map",
        );
        return card;
    }
    if has_eye_or_feature_token(&m.tokens, game_type)
        && !has_lightmap_role_token(&m.tokens)
        && !has_normal_role_token(&m.tokens)
    {
        card.add(
            TextureSemanticRole::EyeOrFeatureMap,
            92.0,
            "token:eye_or_feature",
        );
    }

    // Axis 5: Word-boundary filename tokens (lowest weight; immune to substring traps).
    let tok_diffuse = has_diffuse_role_token(&m.tokens);
    let tok_lightmap = has_lightmap_role_token(&m.tokens);
    let tok_material = has_materialmap_role_token(&m.tokens);
    let tok_normal = has_normal_role_token(&m.tokens);

    if has_shadow_ramp_token(&m.tokens) {
        card.add(TextureSemanticRole::ShadowRamp, 58.0, "token:shadow_ramp");
    }
    if has_metal_map_token(&m.tokens) {
        card.add(TextureSemanticRole::MetalMap, 52.0, "token:metal_map");
    }
    if has_transparency_mask_token(&m.tokens) {
        card.add(
            TextureSemanticRole::TransparencyMask,
            52.0,
            "token:transparency_mask",
        );
    }
    if has_emission_role_token(&m.tokens) {
        card.add(TextureSemanticRole::EmissionOrFx, 52.0, "token:emission_fx");
    } else if has_token(&m.tokens, "glow") && !tok_diffuse && !tok_lightmap && !tok_normal {
        // Standalone `Glow.dds` is FX, whereas `GlowSkirtDiffuse.dds` keeps `BodyDiffuse`!
        card.add(TextureSemanticRole::EmissionOrFx, 38.0, "token:glow");
    }

    if game_type == GameType::Gimi && has_face_token(&m.tokens) && tok_normal && m.header.is_srgb {
        // GIMI 4.x/5.x swapped-slot sRGB `*Face*NormalMap.dds` (e.g. Charlotte).
        card.add(
            TextureSemanticRole::FaceDiffuse,
            68.0,
            "GIMI:sRGB-face-normalmap",
        );
    } else if game_type == GameType::Gimi
        && m.three_slot_orfix_slot.as_deref() == Some("ps-t1")
        && tok_normal
        && m.header.is_srgb
    {
        // GIMI 5.x/6.x reverse-swapped ORFix (`Jahoda`): sRGB `*NormalMap.dds` bound on `ps-t1`
        // is actually the real character Diffuse albedo!
        card.add(diff_role, 44.0, "GIMI:ORFix-t1-sRGB-normalmap-is-albedo");
    } else if tok_normal {
        card.add(TextureSemanticRole::NormalMap, 34.0, "token:normal_map");
    }

    if tok_material {
        card.add(TextureSemanticRole::MaterialMap, 44.0, "token:material_map");
    }
    if tok_lightmap {
        if game_type == GameType::Gimi
            && m.three_slot_orfix_slot.as_deref() == Some("ps-t0")
            && !m.header.is_srgb
        {
            // Reverse-swapped ORFix (`Jahoda`): linear `*LightMap.dds` on `ps-t0` is NormalMap.
            card.add(
                TextureSemanticRole::NormalMap,
                30.0,
                "GIMI:ORFix-t0-lin-lightmap-is-normal",
            );
        } else {
            card.add(TextureSemanticRole::LightMap, 36.0, "token:light_map");
        }
    }
    if tok_diffuse {
        if game_type == GameType::Gimi
            && m.three_slot_orfix_slot.as_deref() == Some("ps-t2")
            && !m.header.is_srgb
        {
            // Reverse-swapped ORFix (`Jahoda`): linear `*Diffuse.dds` on `ps-t2` is LightMap!
            card.add(
                TextureSemanticRole::LightMap,
                42.0,
                "GIMI:ORFix-t2-lin-diffuse-is-lm",
            );
        } else {
            card.add(diff_role, 36.0, "token:diffuse");
        }
    }
    if game_type == GameType::Gimi && has_gimi_shadow_token(&m.tokens) && !m.header.is_srgb {
        card.add(TextureSemanticRole::LightMap, 28.0, "token:gimi_shadow");
    }
    // Dedicated `*hair*.ini` sRGB albedo (`ZZMI Nicole` `Head/hair 6847bbbd.ini` ->
    // `Head/6847bbbd-1-DiffuseMap.dds`): golden-blonde hair must stay `HairDiffuse` so skin tan
    // never turns blonde hair brown and Hair Ombre colors the full hair cascade cleanly.
    if m.in_hair_ini
        && m.header.is_srgb
        && !tok_normal
        && !tok_lightmap
        && !tok_material
        && !has_face_token(&m.tokens)
        && !is_excluded_non_skin_diffuse(&m.lower)
    {
        card.add(
            TextureSemanticRole::HairDiffuse,
            135.0,
            "ini:dedicated-hair-ini-albedo",
        );
        card.add(
            TextureSemanticRole::BodyDiffuse,
            -85.0,
            "ini:anti-body-hair-ini",
        );
        card.add(
            TextureSemanticRole::FaceDiffuse,
            -85.0,
            "ini:anti-face-hair-ini",
        );
    }

    if matches!(game_type, GameType::Efmi | GameType::Zzmi)
        && m.header.is_srgb
        && m.header.width >= 512
        && m.header.height >= 512
        && !is_excluded_non_skin_diffuse(&m.lower)
        && !tok_normal
        && !tok_lightmap
        && !tok_material
    {
        if m.anatomy == DrawAnatomyKind::HeadHair
            && !has_face_token(&m.tokens)
            && !has_weapon_or_prop_token(&m.tokens)
        {
            // Distinguish EFMI/ZZMI head-height Face/Body sheets (`Perlica Components-0`,
            // `Chen Qianyu Components-1`, `Ardelia 278e343e`, `Gilberta c6ea4a5e`) from truly
            // pure Hair sheets (`Ellen 7f89a2b3`, `Nicole Head`) via strict `< 1.5%` OKLab skin
            // ratio so faces get tanned + eye-guarded and never flood with Hair Recolor.
            let skin_ratio = probe_channel_stats(&m.source_path)
                .map(|s| s.oklab_skin_ratio)
                .unwrap_or(0.0);
            let efmi_hash_hair_sheet = game_type == GameType::Efmi
                && m.lower.contains("components-")
                && m.header.width.max(m.header.height) >= 2048
                && skin_ratio < 0.08;
            if game_type == GameType::Efmi && skin_ratio >= 0.12 {
                card.add(
                    TextureSemanticRole::FaceDiffuse,
                    64.0,
                    format!("EFMI:sRGB-head-face-skin({:.2})", skin_ratio),
                );
                card.add(
                    TextureSemanticRole::HairDiffuse,
                    -45.0,
                    "EFMI:anti-hair-face",
                );
            } else if efmi_hash_hair_sheet {
                card.add(
                    TextureSemanticRole::HairDiffuse,
                    130.0,
                    "EFMI:sRGB-hash-hair-component",
                );
                card.add(
                    TextureSemanticRole::BodyDiffuse,
                    -80.0,
                    "EFMI:anti-body-hash-hair",
                );
                card.add(
                    TextureSemanticRole::FaceDiffuse,
                    -80.0,
                    "EFMI:anti-face-hash-hair",
                );
            } else if skin_ratio < 0.015 {
                card.add(
                    TextureSemanticRole::HairDiffuse,
                    58.0,
                    format!("{game_type:?}:sRGB-pure-hair-component"),
                );
            } else {
                card.add(
                    TextureSemanticRole::BodyDiffuse,
                    56.0,
                    "sRGB-head-mixed-albedo",
                );
                card.add(
                    TextureSemanticRole::HairDiffuse,
                    -45.0,
                    "anti-hair-mixed-skin",
                );
            }
        } else if game_type == GameType::Efmi {
            card.add(diff_role, 32.0, "EFMI:sRGB-albedo");
        }
    }

    card
}

/// Applies Axis 4 (64x64 channel math) selectively to resolve tight margins or header/slot conflicts.
fn apply_channel_math_axis(card: &mut RoleScoreCard, m: &RawDdsMeta, game_type: GameType) -> bool {
    let Some(stats) = probe_channel_stats(&m.source_path) else {
        return false;
    };
    let diff_role = preferred_diffuse_role(m, game_type);
    let explicit_diffuse_name = has_diffuse_role_token(&m.tokens);
    let explicit_lm_name =
        has_lightmap_role_token(&m.tokens) || has_materialmap_role_token(&m.tokens);

    // Blank / nearly-empty masks (`active_px_ratio < 0.04`, e.g. `FaceDelete.dds` or empty
    // cutout sheets) must never steal FaceDiffuse/BodyDiffuse/HairDiffuse roles.
    if stats.active_px_ratio < 0.04 && !explicit_lm_name {
        card.add(
            TextureSemanticRole::TransparencyMask,
            72.0,
            format!("math:blank_mask({:.2}%)", stats.active_px_ratio * 100.0),
        );
        card.add(TextureSemanticRole::FaceDiffuse, -50.0, "math:anti_blank");
        card.add(TextureSemanticRole::BodyDiffuse, -30.0, "math:anti_blank");
        card.add(TextureSemanticRole::HairDiffuse, -30.0, "math:anti_blank");
        return true;
    }

    if stats.is_1d_ramp {
        card.add(TextureSemanticRole::ShadowRamp, 64.0, "math:1d_ramp");
        return true;
    }
    if stats.looks_like_tangent_normal() {
        card.add(TextureSemanticRole::NormalMap, 92.0, "math:unit_normal");
        card.add(diff_role, -68.0, "math:anti_diffuse");
        return true;
    }
    // Endfield (EFMI) uses Unity PBR roughness/metallic/AO maps, NOT HoYo LightMaps: never let
    // unnamed linear `Components-*` maps (`Perlica` `0681184e`/`ad53c86f`/`81d42fb3`, `Chen`
    // `a9426510`) get misclassified as HoYo LightMap or BodyDiffuse (which causes cow-print leg
    // blotches & solid-blue bare legs). Keep explicit `*LightMap.dds` (`Ardelia`/`Gilberta`) intact.
    if game_type == GameType::Efmi
        && !m.header.is_srgb
        && !explicit_diffuse_name
        && !explicit_lm_name
    {
        card.add(
            TextureSemanticRole::MaterialMap,
            84.0,
            "EFMI:linear-pbr-material-strict",
        );
        card.add(TextureSemanticRole::LightMap, -65.0, "EFMI:anti-hoyo-lm");
        card.add(
            TextureSemanticRole::BodyDiffuse,
            -65.0,
            "EFMI:anti-lin-diff",
        );
        return true;
    }

    // Never flip an explicitly-named `*Diffuse.dds` (often saved linear by older modders) into a
    // LightMap unless it has multi-peak Material-ID alpha OR unmistakable green-AO LightMap pixels!
    if stats.looks_like_hoyo_lightmap()
        && (!explicit_diffuse_name
            || stats.distinct_alpha_peaks >= 2
            || stats.is_strong_green_lightmap())
    {
        let lm_boost = if stats.is_strong_green_lightmap() {
            86.0
        } else {
            46.0
        };
        card.add(
            TextureSemanticRole::LightMap,
            lm_boost,
            format!(
                "math:lm(peaks={},r_g={:.2})",
                stats.distinct_alpha_peaks, stats.corr_rg
            ),
        );
        if has_materialmap_role_token(&m.tokens) || m.bound_slot.as_deref() == Some("ps-t6") {
            card.add(TextureSemanticRole::MaterialMap, 50.0, "math:pbr_material");
        }
        if !explicit_diffuse_name || stats.is_strong_green_lightmap() {
            card.add(
                diff_role,
                if stats.is_strong_green_lightmap() {
                    -66.0
                } else {
                    -18.0
                },
                "math:anti_diffuse",
            );
        }
        return true;
    }
    // Never flip an explicitly-named linear `*LightMap.dds` into Diffuse unless it is sRGB!
    if stats.looks_like_natural_diffuse() && (!explicit_lm_name || m.header.is_srgb) {
        card.add(
            diff_role,
            46.0,
            format!("math:diffuse(r_g={:.2})", stats.corr_rg),
        );
        if !explicit_lm_name {
            card.add(TextureSemanticRole::LightMap, -18.0, "math:anti_lm");
        }
        card.add(TextureSemanticRole::NormalMap, -18.0, "math:anti_normal");
        return true;
    }
    if stats.sobel_mean_edge > 18.0 && stats.oklab_skin_ratio >= 0.03 && !explicit_lm_name {
        card.add(diff_role, 22.0, "math:oklab_skin");
        return true;
    }
    // EFMI/WWMI linear non-BC5 component textures that are neither tangent normals nor natural
    // albedos are PBR roughness/metallic/AO/mask maps (`MaterialMap`).
    if matches!(game_type, GameType::Efmi | GameType::Wwmi)
        && !m.header.is_srgb
        && !stats.looks_like_tangent_normal()
        && !explicit_diffuse_name
    {
        card.add(
            TextureSemanticRole::MaterialMap,
            34.0,
            "EFMI:linear-pbr-material",
        );
        return true;
    }
    true
}

pub(super) fn classify_mod_textures(
    canonical_root: &Path,
    game_type: GameType,
    packaging: ModPackagingKind,
    ini_scan: &IniProfileScan,
    texture_anatomies: &BTreeMap<String, DrawAnatomyKind>,
) -> (Vec<TextureProfileEntry>, Option<String>, Vec<String>) {
    // Collect candidate DDS files once, bounded by depth & count.
    let mut raw_paths: Vec<(String, PathBuf)> = WalkDir::new(canonical_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let p = e.path();
            let is_dds = p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("dds"));
            if !is_dds {
                return None;
            }
            let rel = p
                .strip_prefix(canonical_root)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            if is_ignored_rel(&rel, &ini_scan.ini_referenced_textures) {
                return None;
            }
            Some((rel, p.to_path_buf()))
        })
        .collect();
    // Ensure INI-referenced DDS files (including deep or `DISABLED .../` variant subdirs)
    // are always present even if `MAX_SCAN_FILES` truncated the directory walk.
    let mut seen_low: BTreeSet<String> = raw_paths
        .iter()
        .map(|(r, _)| r.to_ascii_lowercase())
        .collect();
    for (low, cased_rel) in &ini_scan.ini_referenced_textures_cased {
        if !low.ends_with(".dds") || seen_low.contains(low) {
            continue;
        }
        let abs = canonical_root.join(cased_rel);
        if abs.is_file() {
            seen_low.insert(low.clone());
            raw_paths.push((cased_rel.clone(), abs));
        }
    }

    // Parallel zero-decode 148-byte DDS header inspection.
    let mut raw_metas: Vec<RawDdsMeta> = raw_paths
        .into_par_iter()
        .filter_map(|(rel_path, abs_path)| {
            let source_path = backup_source_for(&abs_path);
            let header = inspect_dds_file(&source_path).ok()?;
            let lower = rel_path.to_ascii_lowercase();
            let bound_slot = ini_scan.texture_slots.get(&lower).cloned();
            let in_orfix_draw = ini_scan.texture_in_orfix_draw.contains(&lower);
            let in_hair_ini = ini_scan.texture_in_hair_ini.contains(&lower);
            let three_slot_orfix_slot = ini_scan.texture_three_slot_orfix.get(&lower).cloned();
            let ini_referenced = ini_scan.ini_referenced_textures.contains(&lower);
            let anatomy = texture_anatomies
                .get(&lower)
                .copied()
                .unwrap_or(DrawAnatomyKind::Unknown);
            let tokens = tokenize_filename_stem(&rel_path);
            Some(RawDdsMeta {
                rel_path,
                lower,
                source_path,
                header,
                bound_slot,
                in_orfix_draw,
                in_hair_ini,
                three_slot_orfix_slot,
                ini_referenced,
                anatomy,
                tokens,
            })
        })
        .collect();
    raw_metas.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

    let path_to_idx: BTreeMap<String, usize> = raw_metas
        .iter()
        .enumerate()
        .map(|(i, m)| (m.lower.clone(), i))
        .collect();

    // Build co-occurrence groups:
    // 1. Draw-call co-occurrence groups (same `[TextureOverride*]` / `CommandList` draw call).
    // 2. Fallback sibling groups `(dir, strip_role_key)`.
    let mut draw_groups: Vec<Vec<usize>> = Vec::new();
    for draw in &ini_scan.draw_calls {
        let mut idxs: Vec<usize> = draw
            .slot_textures
            .values()
            .filter_map(|rel| path_to_idx.get(rel).copied())
            .collect();
        idxs.sort_unstable();
        idxs.dedup();
        if idxs.len() >= 2 {
            draw_groups.push(idxs);
        }
    }
    let mut sibling_groups: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (idx, meta) in raw_metas.iter().enumerate() {
        let (dir, key) = strip_role_key(&meta.rel_path);
        // Strip trailing variant digits (`BodyLightMap2` -> `body`) so numbered LightMaps pair
        // cleanly with their base Diffuse/NormalMap/MetalMap siblings.
        let base_key = key
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .to_string();
        let group_key = if base_key.len() >= 3 { base_key } else { key };
        sibling_groups
            .entry((dir, group_key))
            .or_default()
            .push(idx);
    }

    // Pass 1: Score base axes (DXGI + Slot + 3D Anatomy + Word Tokens).
    let mut cards: Vec<RoleScoreCard> = raw_metas
        .iter()
        .map(|m| score_base_axes(m, game_type, ini_scan.has_orfix))
        .collect();
    let mut srgb_mismatch = vec![false; raw_metas.len()];
    let mut channel_probed = vec![false; raw_metas.len()];

    // Pass 2: Sibling-tuple & Draw-Call Co-Occurrence Disambiguation (GIMI ORFix swapped slots vs
    // accidental sRGB LightMap re-saves on SRMI/ZZMI/GIMI).
    let all_tuple_groups: Vec<Vec<usize>> = draw_groups
        .iter()
        .cloned()
        .chain(sibling_groups.values().cloned())
        .collect();
    let mut resolved_srgb_lms: BTreeSet<usize> = BTreeSet::new();

    for indices in &all_tuple_groups {
        let srgb_lms: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| {
                !resolved_srgb_lms.contains(&i)
                    && raw_metas[i].header.is_srgb
                    && has_lightmap_role_token(&raw_metas[i].tokens)
            })
            .collect();
        if srgb_lms.is_empty() {
            continue;
        }
        let linear_diffs: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| {
                !raw_metas[i].header.is_srgb && has_diffuse_role_token(&raw_metas[i].tokens)
            })
            .collect();
        let srgb_diffs: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| {
                raw_metas[i].header.is_srgb && has_diffuse_role_token(&raw_metas[i].tokens)
            })
            .collect();
        let linear_shadows: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| {
                !raw_metas[i].header.is_srgb && has_gimi_shadow_token(&raw_metas[i].tokens)
            })
            .collect();

        let is_true_swapped_tuple = game_type == GameType::Gimi
            && srgb_diffs.is_empty()
            && (!linear_diffs.is_empty() || !linear_shadows.is_empty() || ini_scan.has_orfix);

        if is_true_swapped_tuple {
            let mut confirmed = !linear_diffs.is_empty() || !linear_shadows.is_empty();
            if !confirmed {
                // Ambiguous standalone sRGB `*LightMap.dds` on GIMI: verify via 64x64 channel math.
                confirmed = probe_channel_stats(&raw_metas[srgb_lms[0]].source_path)
                    .is_none_or(|st| !st.looks_like_hoyo_lightmap());
                channel_probed[srgb_lms[0]] = true;
            }
            if confirmed {
                for &di in &linear_diffs {
                    let normal_ok =
                        probe_channel_stats(&raw_metas[di].source_path).is_none_or(|st| {
                            st.looks_like_tangent_normal() || !st.looks_like_natural_diffuse()
                        });
                    channel_probed[di] = true;
                    if normal_ok {
                        cards[di].add(
                            TextureSemanticRole::NormalMap,
                            72.0,
                            "tuple:ORFix-swapped-normal",
                        );
                    }
                }
                for &li in &srgb_lms {
                    let diff_role = preferred_diffuse_role(&raw_metas[li], game_type);
                    cards[li].add(diff_role, 72.0, "tuple:ORFix-swapped-albedo");
                    resolved_srgb_lms.insert(li);
                }
                for &si in &linear_shadows {
                    cards[si].add(
                        TextureSemanticRole::LightMap,
                        70.0,
                        "tuple:ORFix-swapped-shadow-lm",
                    );
                }
                continue;
            }
        }

        // Accidental sRGB LightMap re-save (both Diffuse and LightMap are sRGB, e.g. SRMI/ZZMI).
        for &li in &srgb_lms {
            cards[li].add(
                TextureSemanticRole::LightMap,
                54.0,
                "tuple:sRGB-resaved-lightmap",
            );
            srgb_mismatch[li] = true;
            resolved_srgb_lms.insert(li);
        }
    }

    // Mark sRGB MaterialMaps with mismatch warning cleanly.
    for (i, m) in raw_metas.iter().enumerate() {
        if m.header.is_srgb && has_materialmap_role_token(&m.tokens) {
            srgb_mismatch[i] = true;
        }
    }

    // EFMI Canonical Component-0 (Hair) vs Component-1 (Face paired with shared `9750205d` Face SDF):
    // Prevents warm blonde hair (`Perlica Components-0`) from being misclassified as skin/face by
    // Pass 1 or Pass 3 channel math while guaranteeing `Components-1` face sheets stay `FaceDiffuse`.
    let mut efmi_locked_c0_c1 = vec![false; raw_metas.len()];
    if game_type == GameType::Efmi {
        let has_c1_face_sdf = raw_metas
            .iter()
            .any(|m| m.lower.contains("components-1") && m.lower.contains("9750205d"));
        if has_c1_face_sdf {
            for (i, m) in raw_metas.iter().enumerate() {
                if !m.header.is_srgb
                    || m.lower.contains("9750205d")
                    || has_normal_role_token(&m.tokens)
                    || has_lightmap_role_token(&m.tokens)
                    || has_materialmap_role_token(&m.tokens)
                {
                    continue;
                }
                if m.lower.contains("components-1") && m.anatomy == DrawAnatomyKind::HeadHair {
                    cards[i].add(
                        TextureSemanticRole::FaceDiffuse,
                        140.0,
                        "EFMI:c1-paired-face-sdf",
                    );
                    cards[i].add(
                        TextureSemanticRole::HairDiffuse,
                        -110.0,
                        "EFMI:anti-hair-c1-sdf",
                    );
                    cards[i].add(
                        TextureSemanticRole::BodyDiffuse,
                        -80.0,
                        "EFMI:anti-body-c1-sdf",
                    );
                    efmi_locked_c0_c1[i] = true;
                } else if m.lower.contains("components-0")
                    && !m.lower.contains("components-0-")
                    && !has_face_token(&m.tokens)
                    && m.header.width.max(m.header.height) >= 2048
                {
                    cards[i].add(
                        TextureSemanticRole::HairDiffuse,
                        160.0,
                        "EFMI:c0-hair-with-c1-sdf",
                    );
                    cards[i].add(
                        TextureSemanticRole::FaceDiffuse,
                        -120.0,
                        "EFMI:anti-face-c0-hair",
                    );
                    cards[i].add(
                        TextureSemanticRole::BodyDiffuse,
                        -120.0,
                        "EFMI:anti-body-c0-hair",
                    );
                    efmi_locked_c0_c1[i] = true;
                }
            }
        }
    }

    // Pass 3: Selective 64x64 Channel Math Disambiguation (Axis 4) ONLY on low-margin or
    // header-vs-filename conflict textures so clean mods pay 0 pixel-decode cost.
    let probe_indices: Vec<usize> = (0..raw_metas.len())
        .filter(|&i| {
            if channel_probed[i] || efmi_locked_c0_c1[i] {
                return false;
            }
            let ((top_role, top_score), _) = cards[i].top_two();
            if matches!(
                top_role,
                TextureSemanticRole::UiOrPreview | TextureSemanticRole::ShadowRamp
            ) && top_score >= 100.0
            {
                return false;
            }
            let low_margin = cards[i].margin() < CHANNEL_PROBE_MARGIN || top_score < 32.0;
            let header_conflict = (top_role == TextureSemanticRole::NormalMap
                && raw_metas[i].header.is_srgb)
                || (top_role.is_diffuse() && !raw_metas[i].header.is_srgb)
                || (has_normal_role_token(&raw_metas[i].tokens) && raw_metas[i].header.is_srgb)
                || (has_lightmap_role_token(&raw_metas[i].tokens) && raw_metas[i].header.is_srgb);
            let orfix_srgb_collision = game_type == GameType::Gimi
                && (ini_scan.has_orfix || raw_metas[i].three_slot_orfix_slot.is_some())
                && raw_metas[i].header.is_srgb
                && (has_normal_role_token(&raw_metas[i].tokens)
                    || has_diffuse_role_token(&raw_metas[i].tokens));
            let unverified_face = top_role == TextureSemanticRole::FaceDiffuse
                && !has_diffuse_role_token(&raw_metas[i].tokens);
            low_margin || header_conflict || orfix_srgb_collision || unverified_face
        })
        .collect();

    if !probe_indices.is_empty() {
        let probed_updates: Vec<(usize, RoleScoreCard, bool)> = probe_indices
            .into_par_iter()
            .map(|i| {
                let mut c = cards[i].clone();
                let did_decode = apply_channel_math_axis(&mut c, &raw_metas[i], game_type);
                (i, c, did_decode)
            })
            .collect();
        for (i, next_card, did_decode) in probed_updates {
            cards[i] = next_card;
            channel_probed[i] = did_decode;
        }
    }

    // Pass 4: Finalize roles, confidence (`Ambiguous` safety valve), margins, and evidence tags.
    let mut entries: Vec<TextureProfileEntry> = Vec::with_capacity(raw_metas.len());
    for (i, m) in raw_metas.iter().enumerate() {
        let ((best_role, best_score), _) = cards[i].top_two();
        let margin = cards[i].margin();
        let (role, confidence) = if best_score < 20.0 {
            (TextureSemanticRole::Unknown, RoleConfidence::Ambiguous)
        } else if margin < AMBIGUITY_MARGIN {
            (best_role, RoleConfidence::Ambiguous)
        } else if channel_probed[i] {
            (best_role, RoleConfidence::VerifiedChannelStats)
        } else if m.bound_slot.is_some()
            || is_bc5_normal(&m.header)
            || best_role == TextureSemanticRole::UiOrPreview
            || (best_role.is_diffuse() && m.header.is_srgb)
            || (best_role.is_light_or_material() && !m.header.is_srgb)
            || (best_role == TextureSemanticRole::NormalMap && !m.header.is_srgb)
        {
            (best_role, RoleConfidence::VerifiedHeaderAndSlot)
        } else {
            (best_role, RoleConfidence::InferredFilename)
        };

        let mut reasons = cards[i].top_reasons_for(role);
        if confidence == RoleConfidence::Ambiguous {
            reasons.push(format!("margin:{margin:.1}<{AMBIGUITY_MARGIN:.0}"));
        }

        entries.push(TextureProfileEntry {
            rel_path: m.rel_path.clone(),
            role,
            confidence,
            dxgi_format: m.header.dxgi_format,
            fourcc: m.header.fourcc.clone(),
            is_srgb: m.header.is_srgb,
            width: m.header.width,
            height: m.header.height,
            bound_slot: m.bound_slot.clone(),
            paired_diffuse_rel: None,
            paired_diffuse_rels: Vec::new(),
            paired_lightmap_rel: None,
            paired_normal_rel: None,
            paired_metal_rel: None,
            paired_transparency_rel: None,
            has_srgb_mismatch_warning: srgb_mismatch[i],
            score_margin: (margin * 10.0).round() / 10.0,
            evidence_reasons: reasons,
            variant_group: variant_group_of(&m.rel_path, packaging),
        });
    }

    // Pass 5: Co-Occurrence Pairing FIRST (same draw call / CommandList — works across subfolders
    // and opaque names like `tex_01.dds` + `tex_02.dds`), then sibling-stem fallback.
    // Supports 1-to-N Diffuse pairing (`BodyDiffuse.dds` + `BodyDiffuseA.dds`) while preferring
    // the shortest/primary Diffuse as `paired_diffuse_rel`.
    let pair_group = |indices: &[usize], entries: &mut [TextureProfileEntry]| {
        let mut diffs: Vec<String> = indices
            .iter()
            .copied()
            .filter(|&i| entries[i].role.is_diffuse())
            .map(|i| entries[i].rel_path.clone())
            .collect();
        diffs.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        diffs.dedup();
        let diff = diffs.first().cloned();
        let lm = indices
            .iter()
            .copied()
            .find(|&i| entries[i].role.is_light_or_material())
            .map(|i| entries[i].rel_path.clone());
        let nm = indices
            .iter()
            .copied()
            .find(|&i| entries[i].role == TextureSemanticRole::NormalMap)
            .map(|i| entries[i].rel_path.clone());
        let metal = indices
            .iter()
            .copied()
            .find(|&i| entries[i].role == TextureSemanticRole::MetalMap)
            .map(|i| entries[i].rel_path.clone());
        let trans = indices
            .iter()
            .copied()
            .find(|&i| {
                let e = &entries[i];
                if e.role != TextureSemanticRole::TransparencyMask {
                    return false;
                }
                // Never pair TexFx outline/stroke/delete control maps (`ps-t70 = ResourceOutline`,
                // `outline.dds`, `FaceDelete.dds`, tiny 64x64 dummies) as UV lace transparency masks.
                if e.width < 128 || e.height < 128 {
                    return false;
                }
                if e.bound_slot
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("ps-t70"))
                {
                    return false;
                }
                let low = e.rel_path.to_ascii_lowercase();
                !(low.contains("outline")
                    || low.contains("stroke")
                    || low.contains("delete")
                    || low.contains("blank")
                    || low.contains("empty")
                    || low.contains("clear"))
            })
            .map(|i| entries[i].rel_path.clone());

        for &i in indices {
            if entries[i].role.is_light_or_material() {
                if entries[i].paired_diffuse_rel.is_none() {
                    entries[i].paired_diffuse_rel = diff.clone();
                }
                for d in &diffs {
                    if !entries[i]
                        .paired_diffuse_rels
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(d))
                    {
                        entries[i].paired_diffuse_rels.push(d.clone());
                    }
                }
                if entries[i].paired_normal_rel.is_none() {
                    entries[i].paired_normal_rel = nm.clone();
                }
                if entries[i].paired_metal_rel.is_none() {
                    entries[i].paired_metal_rel = metal.clone();
                }
                if entries[i].paired_transparency_rel.is_none() {
                    entries[i].paired_transparency_rel = trans.clone();
                }
            } else if entries[i].role.is_diffuse() {
                if entries[i].paired_lightmap_rel.is_none() {
                    entries[i].paired_lightmap_rel = lm.clone();
                }
                if entries[i].paired_normal_rel.is_none() {
                    entries[i].paired_normal_rel = nm.clone();
                }
                if entries[i].paired_metal_rel.is_none() {
                    entries[i].paired_metal_rel = metal.clone();
                }
                if entries[i].paired_transparency_rel.is_none() {
                    entries[i].paired_transparency_rel = trans.clone();
                }
            }
        }
    };

    for idxs in &draw_groups {
        pair_group(idxs, &mut entries);
    }
    for idxs in sibling_groups.values() {
        pair_group(idxs, &mut entries);
    }

    // Resolve single canonical `own_face_diffuse_rel` shared by BOTH `glossy_skin` AND `mod3d/base_assets`.
    let own_face_diffuse_rel = entries
        .iter()
        .filter(|e| {
            e.role == TextureSemanticRole::FaceDiffuse && e.confidence != RoleConfidence::Ambiguous
        })
        .min_by_key(|e| {
            let lower = e.rel_path.to_ascii_lowercase();
            let prio = if lower.contains("diffuse") {
                0_u8
            } else {
                1_u8
            };
            let expr_pen = expression_face_penalty(&lower);
            (prio, expr_pen, lower.len())
        })
        .map(|e| e.rel_path.clone());

    let mut warnings: Vec<String> = Vec::new();
    let mismatch_count = entries
        .iter()
        .filter(|e| e.has_srgb_mismatch_warning)
        .count();
    if mismatch_count > 0 {
        warnings.push(format!(
            "{mismatch_count} LightMap/MaterialMap texture(s) saved as sRGB (DXGI_99) — preserved as linear-role maps without false diffuse swap."
        ));
    }
    let ambiguous_count = entries
        .iter()
        .filter(|e| e.confidence == RoleConfidence::Ambiguous)
        .count();
    if ambiguous_count > 0 {
        warnings.push(format!(
            "{ambiguous_count} texture(s) have low multi-evidence margin (< {AMBIGUITY_MARGIN:.0}) and were marked Ambiguous to prevent false detection."
        ));
    }

    (entries, own_face_diffuse_rel, warnings)
}
