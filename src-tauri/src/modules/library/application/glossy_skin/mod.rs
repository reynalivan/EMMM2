//! Automated, non-destructive Glossy Skin & OKLCH Skin Tanning for GIMI, SRMI,
//! ZZMI, and HIMI mods with BC7 Linear/sRGB encoding and 1-click revert.

pub(crate) mod color_math;
pub mod detector;
pub(crate) mod eye_guard;
pub mod face_sync;
pub mod material_segment;
pub mod outfit_finish;
pub mod processor;
pub mod recolor;
pub mod skin_mask;
pub mod variant_ini;
pub mod variants;
pub mod wet_fx;

#[cfg(test)]
mod tests;

pub use detector::{preview_glossy_skin, read_glossy_active_state};
pub use material_segment::{
    MaterialClusterInfo, MaterialClusterLabel, MaterialSegmentResult, UvPickResult,
};
pub use outfit_finish::OutfitFinishPreset;
pub use processor::{apply_glossy_skin, preview_transformed_lightmaps, revert_glossy_skin};
pub use recolor::{
    extract_hair_palette_from_path, extract_hair_palette_from_rgba, ExtractedHairPalette,
    HairSheenPreset, RecolorParams, RecolorPreset, RecolorTarget,
};
pub use wet_fx::{WetFxParams, WetPreset};

use crate::modules::games::api::domain::models::GameType;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use crate::modules::library::application::mod_profile::primitives::GLOSSY_BACKUP_SUFFIX;
pub(crate) use crate::modules::library::application::mod_profile::primitives::{
    expression_face_penalty, is_excluded_non_skin_diffuse,
};
pub const GLOSSY_META_FILENAME: &str = ".glossy.meta.json";
pub const GLOSSY_FACE_SIDECAR_INI: &str = ".emmm_glossy_face.ini";
pub const GLOSSY_FACE_SIDECAR_DDS: &str = ".emmm_glossy_face.dds";
pub const AUTO_FACE_PREVIEW_KEY: &str = "__emmm_auto_face__";

fn default_true() -> bool {
    true
}

/// Optional base-assets roots used by Auto Sync Face when a mod lacks its own Face Diffuse.
#[derive(Debug, Clone, Default)]
pub struct FaceSyncContext {
    pub app_data_dir: Option<PathBuf>,
    pub local_base_assets_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum GlossyPreset {
    None,
    #[serde(rename = "level_1", alias = "level1")]
    Level1,
    #[serde(rename = "level_2", alias = "level2")]
    Level2,
    #[serde(rename = "level_3", alias = "level3")]
    Level3,
    #[serde(rename = "level_4", alias = "level4")]
    Level4,
    #[serde(rename = "level_5", alias = "level5")]
    Level5,
    Custom,
}

pub(crate) fn game_type_cache_key(game_type: GameType) -> u8 {
    match game_type {
        GameType::Gimi => 1,
        GameType::Srmi => 2,
        GameType::Zzmi => 3,
        GameType::Wwmi => 4,
        GameType::Himi => 5,
        GameType::Efmi => 6,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum GlossyScope {
    AutoSkin,
    WholeTexture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum GlossyTargetKind {
    GimiLightMap,
    SrmiLightMap,
    HimiLightMap,
    ZzmiLightMap,
    ZzmiMaterialMap,
    FaceDiffuse,
    BodyDiffuse,
}

impl GlossyTargetKind {
    /// Returns `true` for standalone Diffuse textures (Tan-Only targets).
    pub fn is_diffuse_only(self) -> bool {
        matches!(self, Self::FaceDiffuse | Self::BodyDiffuse)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum BlackEdgeSuppression {
    Off,
    #[default]
    AutoHigh,
    Always,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SkinTanUndertone {
    #[default]
    Warm,
    Neutral,
    Cool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SkinHighlightTone {
    #[default]
    Auto,
    WarmGold,
    Neutral,
    CrispWet,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum StockingTargetMode {
    #[default]
    Auto,
    LegSkin,
    LegCloth,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GlossyActiveState {
    pub preset: GlossyPreset,
    pub grainy: bool,
    pub red_intensity: u8,
    pub blue_sharpness: u8,
    #[serde(default)]
    pub black_edge_suppression: BlackEdgeSuppression,
    #[serde(default)]
    pub skin_texture_overlay: bool,
    #[serde(default)]
    pub skin_tan_amount: u8,
    #[serde(default)]
    pub skin_tan_undertone: SkinTanUndertone,
    #[serde(default = "default_true")]
    pub auto_sync_face: bool,
    #[serde(default = "default_true")]
    pub preserve_blush: bool,
    #[serde(default)]
    pub subtle_face_gloss: bool,
    #[serde(default)]
    pub skin_brighten_amount: u8,
    #[serde(default)]
    pub skin_contour_amount: u8,
    #[serde(default)]
    pub skin_highlight_intensity: Option<u8>,
    #[serde(default)]
    pub skin_highlight_tone: SkinHighlightTone,
    #[serde(default)]
    pub outfit_finish: OutfitFinishPreset,
    #[serde(default)]
    pub wet_fx: WetFxParams,
    #[serde(default)]
    pub recolor: RecolorParams,
    #[serde(default)]
    pub recolor_layers: Vec<RecolorParams>,
    #[serde(default)]
    pub custom_uv_seed: Option<CustomUvSeed>,
    #[serde(default)]
    pub selected_cluster_id: Option<u8>,
    #[serde(default)]
    pub cluster_k: Option<u8>,
    #[serde(default)]
    pub selected_cluster_ids: Vec<u8>,
    #[serde(default)]
    pub stocking_tint_hex: Option<String>,
    #[serde(default)]
    pub stocking_sheer: u8,
    #[serde(default)]
    pub stocking_target: StockingTargetMode,
    #[serde(default)]
    pub variant_mode: bool,
    #[serde(default)]
    pub variant_hotkey: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct CustomUvSeed {
    pub u: f32,
    pub v: f32,
    pub tolerance: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GlossySkinParams {
    pub preset: GlossyPreset,
    pub scope: GlossyScope,
    pub preserve_shadows: bool,
    pub grainy: bool,
    pub red_intensity: u8,
    pub blue_sharpness: u8,
    pub grain_spread: u8,
    pub generate_mipmaps: bool,
    #[serde(default)]
    pub black_edge_suppression: BlackEdgeSuppression,
    #[serde(default)]
    pub skin_texture_overlay: bool,
    #[serde(default)]
    pub skin_tan_amount: u8,
    #[serde(default)]
    pub skin_tan_undertone: SkinTanUndertone,
    #[serde(default = "default_true")]
    pub auto_sync_face: bool,
    #[serde(default = "default_true")]
    pub preserve_blush: bool,
    #[serde(default)]
    pub subtle_face_gloss: bool,
    #[serde(default)]
    pub skin_brighten_amount: u8,
    #[serde(default)]
    pub skin_contour_amount: u8,
    #[serde(default)]
    pub skin_highlight_intensity: Option<u8>,
    #[serde(default)]
    pub skin_highlight_tone: SkinHighlightTone,
    #[serde(default)]
    pub outfit_finish: OutfitFinishPreset,
    #[serde(default)]
    pub wet_fx: WetFxParams,
    #[serde(default)]
    pub recolor: RecolorParams,
    #[serde(default)]
    pub recolor_layers: Vec<RecolorParams>,
    #[serde(default)]
    pub custom_uv_seed: Option<CustomUvSeed>,
    #[serde(default)]
    pub selected_cluster_id: Option<u8>,
    #[serde(default)]
    pub cluster_k: Option<u8>,
    #[serde(default)]
    pub selected_cluster_ids: Vec<u8>,
    #[serde(default)]
    pub stocking_tint_hex: Option<String>,
    #[serde(default)]
    pub stocking_sheer: u8,
    #[serde(default)]
    pub stocking_target: StockingTargetMode,
    #[serde(default)]
    pub variant_mode: bool,
    #[serde(default)]
    pub variant_hotkey: Option<String>,
}

impl GlossySkinParams {
    /// Resolves level defaults into concrete per-channel parameters while preserving
    /// independent `grainy`, `skin_tan_amount` (`0..=100`), and `skin_tan_undertone`.
    pub fn resolved(&self, game_type: GameType) -> ResolvedGlossyParams {
        let explicit_hl = self.skin_highlight_intensity.map(|v| v.min(100));
        let apply_gloss = self.preset != GlossyPreset::None || explicit_hl.is_some_and(|v| v > 0);
        let grain_spread = if self.grainy && apply_gloss {
            if self.grain_spread == 0 {
                24
            } else {
                self.grain_spread.clamp(4, 60)
            }
        } else {
            0
        };

        let (mut red_intensity, mut blue_sharpness) = match (self.preset, game_type) {
            (GlossyPreset::None, GameType::Zzmi) => match explicit_hl {
                Some(v) if v > 0 => (0, (95.0 + (v as f32 / 100.0) * 150.0).round() as u8),
                _ => (0, 0),
            },
            (GlossyPreset::None, _) => match explicit_hl {
                Some(v) if v > 0 => (
                    (115.0 + (v as f32 / 100.0) * 110.0).round().min(225.0) as u8,
                    (45.0 + (v as f32 / 100.0) * 85.0).round().min(255.0) as u8,
                ),
                _ => (0, 0),
            },
            (GlossyPreset::Level1, GameType::Gimi | GameType::Srmi | GameType::Himi) => (135, 55),
            (GlossyPreset::Level2, GameType::Gimi | GameType::Srmi | GameType::Himi) => (165, 75),
            (GlossyPreset::Level3, GameType::Gimi | GameType::Srmi | GameType::Himi) => (190, 90),
            (GlossyPreset::Level4, GameType::Gimi | GameType::Srmi | GameType::Himi) => (210, 105),
            (GlossyPreset::Level5, GameType::Gimi | GameType::Srmi | GameType::Himi) => (224, 120),
            (GlossyPreset::Level1, GameType::Zzmi) => (0, 125),
            (GlossyPreset::Level2, GameType::Zzmi) => (0, 160),
            (GlossyPreset::Level3, GameType::Zzmi) => (0, 190),
            (GlossyPreset::Level4, GameType::Zzmi) => (0, 220),
            (GlossyPreset::Level5, GameType::Zzmi) => (0, 245),
            // Cap GIMI R at 225 to avoid turning skin metallic.
            _ => (self.red_intensity.min(225), self.blue_sharpness),
        };

        if self.preset != GlossyPreset::None {
            if let Some(hl) = explicit_hl {
                // Fine-tune LightMap highlight intensity around 50% neutral without losing preset balance.
                let scale = 0.55 + (hl as f32 / 100.0) * 0.75;
                red_intensity = ((red_intensity as f32) * scale).round().clamp(0.0, 225.0) as u8;
                blue_sharpness = ((blue_sharpness as f32) * scale).round().clamp(0.0, 255.0) as u8;
            }
        }

        let suppress_black_edges = match self.black_edge_suppression {
            BlackEdgeSuppression::Always => true,
            BlackEdgeSuppression::Off => false,
            BlackEdgeSuppression::AutoHigh => red_intensity >= 200 || blue_sharpness >= 210,
        };

        ResolvedGlossyParams {
            apply_gloss,
            red_intensity,
            blue_sharpness,
            preserve_shadows: self.preserve_shadows,
            grainy: self.grainy && apply_gloss,
            grain_spread,
            scope: self.scope,
            generate_mipmaps: self.generate_mipmaps,
            suppress_black_edges,
            skin_texture_overlay: self.skin_texture_overlay && apply_gloss,
            skin_tan_amount: self.skin_tan_amount.min(100),
            skin_tan_undertone: self.skin_tan_undertone,
            auto_sync_face: self.auto_sync_face,
            preserve_blush: self.preserve_blush,
            subtle_face_gloss: self.subtle_face_gloss,
            skin_brighten_amount: self.skin_brighten_amount.min(100),
            skin_contour_amount: self.skin_contour_amount.min(100),
            skin_highlight_intensity: explicit_hl,
            skin_highlight_tone: self.skin_highlight_tone,
            outfit_finish: self.outfit_finish,
            wet_fx: self.wet_fx.clone(),
            recolor: self.recolor.clone(),
            recolor_layers: self.recolor_layers.clone(),
            custom_uv_seed: self.custom_uv_seed.clone(),
            selected_cluster_id: self.selected_cluster_id,
            cluster_k: self.cluster_k.unwrap_or(4).clamp(3, 6),
            selected_cluster_ids: if !self.selected_cluster_ids.is_empty() {
                self.selected_cluster_ids.clone()
            } else {
                self.selected_cluster_id.into_iter().collect()
            },
            stocking_tint_hex: self.stocking_tint_hex.clone(),
            stocking_sheer: self.stocking_sheer.min(100),
            stocking_target: self.stocking_target,
            variant_mode: self.variant_mode,
            variant_hotkey: self.variant_hotkey.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedGlossyParams {
    pub apply_gloss: bool,
    pub red_intensity: u8,
    pub blue_sharpness: u8,
    pub preserve_shadows: bool,
    pub grainy: bool,
    pub grain_spread: u8,
    pub scope: GlossyScope,
    pub generate_mipmaps: bool,
    pub suppress_black_edges: bool,
    pub skin_texture_overlay: bool,
    pub skin_tan_amount: u8,
    pub skin_tan_undertone: SkinTanUndertone,
    pub auto_sync_face: bool,
    pub preserve_blush: bool,
    pub subtle_face_gloss: bool,
    pub skin_brighten_amount: u8,
    pub skin_contour_amount: u8,
    pub skin_highlight_intensity: Option<u8>,
    pub skin_highlight_tone: SkinHighlightTone,
    pub outfit_finish: OutfitFinishPreset,
    pub wet_fx: WetFxParams,
    pub recolor: RecolorParams,
    pub recolor_layers: Vec<RecolorParams>,
    pub custom_uv_seed: Option<CustomUvSeed>,
    pub selected_cluster_id: Option<u8>,
    pub cluster_k: u8,
    pub selected_cluster_ids: Vec<u8>,
    pub stocking_tint_hex: Option<String>,
    pub stocking_sheer: u8,
    pub stocking_target: StockingTargetMode,
    pub variant_mode: bool,
    pub variant_hotkey: Option<String>,
}

impl ResolvedGlossyParams {
    /// Resolves effective diffuse skin highlight intensity (`0..=100`).
    /// Explicit slider always wins; otherwise dark/tanned skin or diffuse-only EFMI
    /// automatically receives tuned satin sheen when Glossy is enabled.
    pub fn effective_skin_highlight_intensity(&self, auto_enable_diffuse_sheen: bool) -> u8 {
        if let Some(v) = self.skin_highlight_intensity {
            return v.min(100);
        }
        if self.apply_gloss && (auto_enable_diffuse_sheen || self.skin_tan_amount >= 25) {
            let spec = self.red_intensity.max(self.blue_sharpness) as f32;
            ((spec / 245.0) * 76.0).round().clamp(18.0, 76.0) as u8
        } else {
            0
        }
    }

    /// Returns active multi-target recolor layers, falling back to legacy single `recolor`.
    pub fn effective_recolor_layers(&self) -> Vec<&RecolorParams> {
        let mut layers = Vec::new();
        if !self.recolor_layers.is_empty() {
            for layer in &self.recolor_layers {
                if layer.target != RecolorTarget::Off
                    && layer.strength > 0
                    && (layer.target != RecolorTarget::CustomUv
                        || layer.custom_uv_seed.is_some()
                        || self.custom_uv_seed.is_some())
                {
                    layers.push(layer);
                }
            }
            return layers;
        }
        if self.recolor.target != RecolorTarget::Off
            && self.recolor.strength > 0
            && (self.recolor.target != RecolorTarget::CustomUv
                || self.recolor.custom_uv_seed.is_some()
                || self.custom_uv_seed.is_some())
        {
            layers.push(&self.recolor);
        }
        layers
    }

    pub fn has_diffuse_fx(&self) -> bool {
        let has_recolor = !self.effective_recolor_layers().is_empty();
        self.skin_tan_amount > 0
            || self.skin_brighten_amount > 0
            || self.skin_contour_amount > 0
            || self.skin_highlight_intensity.is_some_and(|v| v > 0)
            || self.outfit_finish != OutfitFinishPreset::Off
            || self.stocking_sheer > 0
            || self.wet_fx.resolved().2
            || has_recolor
    }

    pub fn has_skin_tone_fx(&self) -> bool {
        self.skin_tan_amount > 0
            || self.skin_brighten_amount > 0
            || self.skin_contour_amount > 0
            || (self.subtle_face_gloss && self.skin_highlight_intensity.is_some_and(|v| v > 0))
    }

    pub fn has_lightmap_fx(&self) -> bool {
        let has_hair_sheen = self
            .effective_recolor_layers()
            .iter()
            .any(|l| l.target == RecolorTarget::Hair && l.hair_sheen != HairSheenPreset::Off);
        self.apply_gloss
            || self.outfit_finish != OutfitFinishPreset::Off
            || self.stocking_sheer > 0
            || self.wet_fx.preset != WetPreset::Off
            || has_hair_sheen
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GlossyTargetEntry {
    pub rel_path: String,
    pub target_kind: GlossyTargetKind,
    pub paired_diffuse_rel_path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub skin_coverage_pct: f32,
    pub has_backup: bool,
    pub recommended: bool,
    pub mask_preview_data_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GlossyPreviewPlan {
    pub game_type: GameType,
    pub supported: bool,
    pub unsupported_reason: Option<String>,
    pub has_any_backup: bool,
    pub has_own_face_diffuse: bool,
    pub auto_face_available: bool,
    pub auto_face_source: Option<String>,
    pub auto_face_hash: Option<String>,
    #[serde(default)]
    pub face_hash_conflicts: Vec<String>,
    #[serde(default)]
    pub has_zzmi_slotfix: bool,
    #[serde(default)]
    pub has_unmatched_normal_map: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_profile: Option<crate::modules::library::application::mod_profile::ModProfileSummary>,
    pub active_state: Option<GlossyActiveState>,
    pub entries: Vec<GlossyTargetEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GlossyApplyResult {
    pub applied: u32,
    pub skipped: u32,
    pub failed: u32,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GlossyRevertResult {
    pub restored: u32,
    pub failed: u32,
    pub errors: Vec<String>,
}
