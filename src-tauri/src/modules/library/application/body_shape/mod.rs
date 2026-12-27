//! Pure-Rust non-destructive Body Shape deformer (Chest, Waist/Belly, Hips/Glutes, Thighs)
//! for 3DMigoto/XXMI `Position.buf` (stride 40) + `Blend.buf` (stride 32) and EFMI
//! `VB0`/`Position` (stride 16) + `VB2`/`Blend` (stride 12) meshes.

pub mod bone_analyzer;
pub mod buffer_validator;
pub mod deformer;
pub mod detector;
pub mod jiggle_weights;
pub(crate) mod laplacian;

#[cfg(test)]
mod tests;

pub use deformer::{apply_body_shape, preview_body_shape_meshes, revert_body_shape};
pub use detector::{preview_body_shape, read_body_shape_active_state};

use crate::modules::games::api::domain::models::GameType;
use serde::{Deserialize, Serialize};

pub const BODY_SHAPE_BACKUP_SUFFIX: &str = ".bodyshape.bak";
pub const BODY_SHAPE_META_FILENAME: &str = ".bodyshape.meta.json";
pub const BODY_SHAPE_VARIANT_INI: &str = ".emmm_bodyshape_variant.ini";
pub const BODY_SHAPE_VARIANT_DIR: &str = ".emmm_bodyshape_variant";
pub const DEFAULT_BODY_SHAPE_HOTKEY: &str = "ctrl alt b";
pub const POSITION_STRIDE: usize = 40;
pub const BLEND_STRIDE: usize = 32;
pub const EFMI_POSITION_STRIDE: usize = 16;
pub const EFMI_BLEND_STRIDE: usize = 12;
/// Combined DrawVB strides observed across GIMI/ZZMI mods (`Pos40 + TC(12|20|24|28) + Blend32`).
pub const COMBINED_DRAW_VB_STRIDES: &[usize] = &[84, 92, 96, 100];

pub(crate) fn is_combined_draw_vb_stride(stride: usize) -> bool {
    COMBINED_DRAW_VB_STRIDES.contains(&stride)
}

#[inline]
pub(super) fn read_f32(buf: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

/// Wendland C2 compactly-supported radial basis kernel (`0` for `r >= 1`, `1` at `r = 0`).
#[inline]
pub(super) fn wendland_c2(r: f32) -> f32 {
    if r >= 1.0 {
        return 0.0;
    }
    let t = (1.0 - r).max(0.0);
    let t2 = t * t;
    t2 * t2 * (4.0 * r + 1.0)
}

#[inline]
pub(super) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return 0.0;
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn default_true() -> bool {
    true
}

fn default_chest_multiplier() -> u8 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum BodyShapeDetectMode {
    BoneGuided,
    SpatialFallback,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapeParams {
    /// Chest / bust expand (`-30..=60` normal, `-30..=120` when `extreme_mode` is true).
    #[serde(default)]
    pub chest: i8,
    /// Waist / belly morph (`-35..=45`; negative = slimmer waist, positive = fuller belly).
    #[serde(default)]
    pub waist_belly: i8,
    /// Hips / glutes expand (`-25..=60`).
    #[serde(default)]
    pub hips: i8,
    /// Thighs expand (`-25..=60`).
    #[serde(default)]
    pub thighs: i8,
    /// Blend smooth Wendland C2 volumetric falloff so tight outfits conform without clipping.
    #[serde(default = "default_true")]
    pub anti_clip_conform: bool,
    /// Recompute smooth area-weighted vertex normals from paired `.ib` triangles.
    #[serde(default = "default_true")]
    pub recompute_normals: bool,
    /// When `true`, writes deformed `Position*.buf` into `.emmm_bodyshape_variant/` + toggle INI.
    #[serde(default)]
    pub variant_mode: bool,
    #[serde(default)]
    pub variant_hotkey: Option<String>,
    /// Legacy extreme toggle (treated as `2x` if `chest_multiplier <= 1`).
    #[serde(default)]
    pub extreme_mode: bool,
    /// Chest expansion multiplier (`1`, `2`, or `4`). Values `> 1` unlock `-30..=120`
    /// while keeping all arm/hand/back guards active.
    #[serde(default = "default_chest_multiplier")]
    pub chest_multiplier: u8,
    /// Chest jiggle bone weight boost (`0..=100`, shifts torso weights toward chest bones).
    #[serde(default)]
    pub chest_jiggle: u8,
}

impl Default for BodyShapeParams {
    fn default() -> Self {
        Self {
            chest: 0,
            waist_belly: 0,
            hips: 0,
            thighs: 0,
            anti_clip_conform: true,
            recompute_normals: true,
            variant_mode: false,
            variant_hotkey: None,
            extreme_mode: false,
            chest_multiplier: 1,
            chest_jiggle: 0,
        }
    }
}

impl BodyShapeParams {
    pub fn effective_chest_multiplier(&self) -> u8 {
        match self.chest_multiplier {
            4 => 4,
            2 => 2,
            _ if self.extreme_mode => 2,
            _ => 1,
        }
    }

    pub fn clamped(&self) -> Self {
        let mult = self.effective_chest_multiplier();
        let chest_max = if mult > 1 { 120 } else { 60 };
        Self {
            chest: self.chest.clamp(-30, chest_max),
            waist_belly: self.waist_belly.clamp(-35, 45),
            hips: self.hips.clamp(-25, 60),
            thighs: self.thighs.clamp(-25, 60),
            anti_clip_conform: self.anti_clip_conform,
            recompute_normals: self.recompute_normals,
            variant_mode: self.variant_mode,
            variant_hotkey: self.variant_hotkey.clone(),
            extreme_mode: mult > 1,
            chest_multiplier: mult,
            chest_jiggle: self.chest_jiggle.min(100),
        }
    }

    pub fn is_neutral(&self) -> bool {
        self.chest == 0
            && self.waist_belly == 0
            && self.hips == 0
            && self.thighs == 0
            && self.chest_jiggle == 0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapeActiveState {
    pub chest: i8,
    pub waist_belly: i8,
    pub hips: i8,
    pub thighs: i8,
    #[serde(default = "default_true")]
    pub anti_clip_conform: bool,
    #[serde(default = "default_true")]
    pub recompute_normals: bool,
    #[serde(default)]
    pub variant_mode: bool,
    #[serde(default)]
    pub variant_hotkey: Option<String>,
    #[serde(default)]
    pub extreme_mode: bool,
    #[serde(default = "default_chest_multiplier")]
    pub chest_multiplier: u8,
    #[serde(default)]
    pub chest_jiggle: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapeRegionInfo {
    pub detected_mode: BodyShapeDetectMode,
    pub chest_bones: Vec<i32>,
    pub waist_bones: Vec<i32>,
    pub hips_bones: Vec<i32>,
    pub thigh_bones: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapeTargetEntry {
    pub rel_path: String,
    pub paired_blend_rel_path: Option<String>,
    pub paired_ib_rel_path: Option<String>,
    #[serde(default)]
    pub paired_ib_rel_paths: Vec<String>,
    pub vertex_count: u32,
    pub stride: u32,
    pub has_backup: bool,
    pub recommended: bool,
    pub regions: BodyShapeRegionInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapePreviewPlan {
    pub game_type: GameType,
    pub supported: bool,
    pub unsupported_reason: Option<String>,
    pub has_any_backup: bool,
    pub active_state: Option<BodyShapeActiveState>,
    pub entries: Vec<BodyShapeTargetEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapePreviewMesh {
    pub rel_path: String,
    pub vertex_count: u32,
    /// Little-endian `f32` triples (`vertex_count * 3 * 4` bytes) encoded as standard base64.
    pub positions_b64: String,
    /// Little-endian `f32` triples (`vertex_count * 3 * 4` bytes) encoded as standard base64.
    pub normals_b64: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapeApplyResult {
    pub applied: u32,
    pub skipped: u32,
    pub failed: u32,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BodyShapeRevertResult {
    pub restored: u32,
    pub failed: u32,
    pub errors: Vec<String>,
}
