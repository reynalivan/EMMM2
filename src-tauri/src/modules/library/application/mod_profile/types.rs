//! Canonical `ModProfile` V3 data structures shared across 3D Viewer, Face Sync,
//! Material Studio (`glossy_skin`), and Body Shape.

use crate::modules::games::api::domain::models::GameType;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Top-level folder packaging layout discovered inside a mod root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModPackagingKind {
    SingleMod,
    MultiVariantSubdirs,
    /// Early ZZMI 1.0 split-hash folders (e.g. `Ellen/2024_07_15/{7f89a2b3, a72cfb34}`).
    SplitHashParts,
    /// Component-indexed mods (EFMI / WWMI `Component0..N`).
    ComponentBased,
}

/// Detected shader/slot convention guiding texture pairing and preview rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ShaderConvention {
    GimiClassic,
    /// Genshin 4.x/5.x ORFix swapped slots (`*Diffuse` linear NormalMap, `*LightMap` sRGB Albedo,
    /// `*Shadow` linear LightMap, `*Face*NormalMap` sRGB Face Diffuse).
    GimiOrfixSwapped,
    SrmiStandard,
    ZzmiModern,
    /// Early ZZMI 1.0 with `Resource_<8hex>` typos and `HighLightMap` synonym.
    ZzmiLegacySplitHash,
    EfmiComponent,
    WwmiComponent,
    Generic,
}

/// High-level 3D anatomy classification for face alignment and deformation routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum BodyArchetype {
    FullWithHair,
    FullHeadless,
    FloatingHairCap,
    WeaponAttached,
    BodyPartOnly,
    TextureOverrideOnly,
}

/// First-class semantic entity classification separating humanoid characters from
/// 3D partners/summons, creatures/centaurs, weapons, standalone hair caps, props, and LODs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModEntityKind {
    #[default]
    HumanoidFull,
    HumanoidHeadless,
    HumanoidPartialBody,
    HairOnly,
    WeaponOnly,
    PartnerOrSummon,
    CreatureOrCentaur,
    PropOrAccessory,
    LodCompanion,
    TextureOverrideOnly,
}

impl ModEntityKind {
    /// Only full or headless humanoids may receive synthetic 3D fallback face injection.
    pub fn allows_face_injection(self) -> bool {
        matches!(self, Self::HumanoidFull | Self::HumanoidHeadless)
    }

    /// Humanoid character rigs (including partial body or LOD companion) support Body Shape.
    pub fn allows_body_shape(self) -> bool {
        matches!(
            self,
            Self::HumanoidFull
                | Self::HumanoidHeadless
                | Self::HumanoidPartialBody
                | Self::LodCompanion
        )
    }

    /// Non-humanoid weapons, props, hair-only caps, and 3D partners never receive skin tan.
    pub fn allows_skin_tan(self) -> bool {
        !matches!(
            self,
            Self::WeaponOnly | Self::PropOrAccessory | Self::HairOnly | Self::PartnerOrSummon
        )
    }

    pub fn diagnostic_badge(self) -> Option<&'static str> {
        match self {
            Self::HumanoidFull | Self::HumanoidHeadless => None,
            Self::HumanoidPartialBody => Some("Partial Body"),
            Self::HairOnly => Some("Hair Only"),
            Self::WeaponOnly => Some("Weapon Only"),
            Self::PartnerOrSummon => Some("Partner / Summon"),
            Self::CreatureOrCentaur => Some("Creature Form"),
            Self::PropOrAccessory => Some("Prop / Accessory"),
            Self::LodCompanion => Some("LOD Companion"),
            Self::TextureOverrideOnly => Some("Texture Only"),
        }
    }
}

/// Geometry-verified 3D anatomical category for an individual draw call or bound texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DrawAnatomyKind {
    HeadHair,
    Face,
    TorsoBody,
    Legs,
    Weapon,
    Accessory,
    Unknown,
}

/// Physical semantic meaning of a single RGBA channel in a game's LightMap / MaterialMap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ChannelSemantic {
    SpecularIntensity,
    SpecularSharpness,
    AmbientOcclusion,
    Metallic,
    TransparencyCutout,
    RoughnessOrGloss,
    MaterialId,
    Unused,
}

/// Explicit per-game / per-mod LightMap & MaterialMap RGBA channel contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct MaterialChannelMap {
    pub r: ChannelSemantic,
    pub g: ChannelSemantic,
    pub b: ChannelSemantic,
    pub a: ChannelSemantic,
    /// On ZZMI MaterialMaps, `true` only when `R > 16` is sparse (`< 50%`) and truly acts as a
    /// transparency cutout; `false` when `R` carries whole-body roughness/ID data.
    pub zzmi_mat_r_is_cutout: bool,
}

impl MaterialChannelMap {
    pub fn for_game(game_type: GameType, zzmi_mat_r_is_cutout: bool) -> Self {
        match game_type {
            GameType::Gimi | GameType::Himi => Self {
                r: ChannelSemantic::SpecularIntensity,
                g: ChannelSemantic::AmbientOcclusion,
                b: ChannelSemantic::SpecularSharpness,
                a: ChannelSemantic::MaterialId,
                zzmi_mat_r_is_cutout: false,
            },
            GameType::Srmi => Self {
                r: ChannelSemantic::AmbientOcclusion,
                g: ChannelSemantic::SpecularSharpness,
                b: ChannelSemantic::SpecularIntensity,
                a: ChannelSemantic::MaterialId,
                zzmi_mat_r_is_cutout: false,
            },
            GameType::Zzmi => Self {
                r: if zzmi_mat_r_is_cutout {
                    ChannelSemantic::TransparencyCutout
                } else {
                    ChannelSemantic::RoughnessOrGloss
                },
                g: ChannelSemantic::Metallic,
                b: ChannelSemantic::SpecularSharpness,
                a: ChannelSemantic::Unused,
                zzmi_mat_r_is_cutout,
            },
            GameType::Efmi | GameType::Wwmi => Self {
                r: ChannelSemantic::RoughnessOrGloss,
                g: ChannelSemantic::Metallic,
                b: ChannelSemantic::AmbientOcclusion,
                a: ChannelSemantic::Unused,
                zzmi_mat_r_is_cutout: false,
            },
        }
    }
}

/// Measured baseline skin lightness & tone from the mod's primary body diffuse (64x64 probe),
/// used to calibrate Skin Tan & Highlight without double-darkening naturally dark-skinned characters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct SkinBaselineProfile {
    /// Mean OKLab lightness `L` (`0.0..=1.0`) of detected baseline skin pixels.
    pub base_skin_l: f32,
    /// Mean OKLab chroma `C` of detected baseline skin pixels.
    pub base_skin_chroma: f32,
    /// True when the character's original skin is naturally tanned/dark (`base_skin_l < 0.73`,
    /// empirically calibrated on Candace, Dehya, Xilonen, Kaeya, Iansan, and Xinyan vs pale >= 0.80).
    pub is_naturally_dark_skin: bool,
    /// Number of sampled skin pixels contributing to this baseline.
    pub sampled_skin_px: u32,
}

/// Isolated variant subgroup inside a merged / multi-subdir mod pack (`0 - Variant1`, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct VariantGroup {
    pub id: String,
    pub texture_rels: Vec<String>,
    pub vb0_rels: Vec<String>,
}

/// Content-verified semantic role of a texture inside a mod folder.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, specta::Type,
)]
#[serde(rename_all = "snake_case")]
pub enum TextureSemanticRole {
    BodyDiffuse,
    HairDiffuse,
    FaceDiffuse,
    NormalMap,
    LightMap,
    MaterialMap,
    MetalMap,
    TransparencyMask,
    StockingMap,
    PointOrRampMap,
    EyeOrFeatureMap,
    EmissionOrFx,
    ShadowRamp,
    /// Non-power-of-two portrait/card DDS (e.g. SRMI 904x1260), blank masks, or icon sheets.
    UiOrPreview,
    Unknown,
}

impl TextureSemanticRole {
    pub fn is_diffuse(self) -> bool {
        matches!(
            self,
            Self::BodyDiffuse | Self::HairDiffuse | Self::FaceDiffuse
        )
    }

    /// Strictly gates which texture roles may ever bind as Diffuse albedo in the 3D previewer.
    pub fn is_albedo_renderable(self) -> bool {
        self.is_diffuse() || matches!(self, Self::EyeOrFeatureMap)
    }

    pub fn is_light_or_material(self) -> bool {
        matches!(self, Self::LightMap | Self::MaterialMap)
    }
}

/// Provenance confidence for a texture's classified semantic role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RoleConfidence {
    /// DXGI header, INI GPU slot, and sibling/draw-call structure agree with strong margin.
    VerifiedHeaderAndSlot,
    /// 64x64 pixel/channel statistics disambiguated an ambiguous filename/DXGI tuple.
    VerifiedChannelStats,
    /// Inferred from word-boundary filename/path conventions (e.g. unreferenced disk texture).
    InferredFilename,
    /// Top-1 vs top-2 multi-evidence score margin is below threshold (`< 15.0`); never auto-swapped
    /// or auto-selected without explicit user action.
    Ambiguous,
}

/// Profiled metadata for a single texture file inside the mod root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct TextureProfileEntry {
    pub rel_path: String,
    pub role: TextureSemanticRole,
    pub confidence: RoleConfidence,
    pub dxgi_format: Option<u32>,
    pub fourcc: Option<String>,
    pub is_srgb: bool,
    pub width: u32,
    pub height: u32,
    pub bound_slot: Option<String>,
    pub paired_diffuse_rel: Option<String>,
    /// All sibling variant Diffuses sharing this LightMap/MaterialMap inside the same variant group
    /// (e.g. `BodyDiffuse.dds` + `BodyDiffuseA.dds`).
    #[serde(default)]
    pub paired_diffuse_rels: Vec<String>,
    pub paired_lightmap_rel: Option<String>,
    pub paired_normal_rel: Option<String>,
    pub paired_metal_rel: Option<String>,
    pub paired_transparency_rel: Option<String>,
    /// True when a genuine linear LightMap/MaterialMap was saved as sRGB (`DXGI_99`) by a modder.
    pub has_srgb_mismatch_warning: bool,
    /// Multi-evidence score margin (`top1 - top2`) from the 5-axis classifier.
    #[serde(default)]
    pub score_margin: f32,
    /// Concise provenance tags explaining why this role was assigned (shown in Health tab).
    #[serde(default)]
    pub evidence_reasons: Vec<String>,
    /// Variant group identifier (`"root"` or top-level variant subdirectory).
    #[serde(default)]
    pub variant_group: String,
}

/// Compact summary attached to `GlossyPreviewPlan` and `Mod3dManifest` for UI badges/tooltips.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModProfileSummary {
    pub fingerprint: String,
    pub packaging: ModPackagingKind,
    pub shader_convention: ShaderConvention,
    pub body_archetype: BodyArchetype,
    #[serde(default)]
    pub entity_kind: ModEntityKind,
    pub has_orfix: bool,
    pub has_srgb_lightmap_mismatch: bool,
    #[serde(default)]
    pub ambiguous_texture_count: u32,
    #[serde(default)]
    pub is_naturally_dark_skin: bool,
    #[serde(default)]
    pub variant_count: u32,
    pub diagnostic_badges: Vec<String>,
}

/// Resolved draw-call binding extracted from `[TextureOverride*]` + transitive `run = CommandList*`.
#[derive(Debug, Clone, Default)]
pub struct DrawCallBinding {
    pub section_name: String,
    pub hash: Option<String>,
    pub vb0_rel: Option<String>,
    pub texcoord_rel: Option<String>,
    pub blend_rel: Option<String>,
    pub ib_rels: Vec<String>,
    /// GPU slot (e.g. `ps-t0`, `ps-t1`, `ps-t3`, `this`) -> lowercase normalized texture rel_path.
    pub slot_textures: BTreeMap<String, String>,
    pub has_orfix_run: bool,
    pub has_draw: bool,
}

/// Internal INI buffer graph extracted once during Stage 1 and reused by Body Shape & 3D.
#[derive(Debug, Clone, Default)]
pub struct ProfileIniBufferGraph {
    /// Lowercase rel_path -> declared stride
    pub strides: BTreeMap<String, usize>,
    /// Lowercase rel_path -> declared IB format (`R16_UINT` / `R32_UINT`)
    pub ib_formats: BTreeMap<String, String>,
    /// Lowercase vb0 rel_path -> paired blend rel_path
    pub vb0_to_blend: BTreeMap<String, String>,
    /// Lowercase vb0 rel_path -> paired IB rel_paths
    pub vb0_to_ibs: BTreeMap<String, Vec<String>>,
    /// Lowercase rel_paths bound to `vb0`
    pub vb0_rels: BTreeSet<String>,
    /// Lowercase rel_paths bound to blend slot
    pub blend_rels: BTreeSet<String>,
}

/// Unified, fingerprint-cached profile produced once per mod folder before 3D / Studio ops.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModProfile {
    pub fingerprint: String,
    pub game_type: GameType,
    pub packaging: ModPackagingKind,
    pub shader_convention: ShaderConvention,
    pub body_archetype: BodyArchetype,
    #[serde(default)]
    pub entity_kind: ModEntityKind,
    pub up_axis: String,
    pub has_orfix: bool,
    pub has_slotfix: bool,
    pub has_draw_type_guards: bool,
    pub has_lod_duplicates: bool,
    pub has_empty_default_swapvar: bool,
    pub has_resource_underscore_typo: bool,
    pub own_face_diffuse_rel: Option<String>,
    pub channel_map: MaterialChannelMap,
    pub skin_baseline: Option<SkinBaselineProfile>,
    pub variant_groups: Vec<VariantGroup>,
    pub textures: Vec<TextureProfileEntry>,
    pub diagnostic_badges: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(skip)]
    #[specta(skip)]
    pub buffer_graph: ProfileIniBufferGraph,
    #[serde(skip)]
    #[specta(skip)]
    pub draw_calls: Vec<DrawCallBinding>,
    #[serde(skip)]
    #[specta(skip)]
    pub texture_anatomies: BTreeMap<String, DrawAnatomyKind>,
    #[serde(skip)]
    #[specta(skip)]
    pub vb0_anatomies: BTreeMap<String, DrawAnatomyKind>,
}

impl ModProfile {
    pub fn to_summary(&self) -> ModProfileSummary {
        let ambiguous_texture_count = self
            .textures
            .iter()
            .filter(|t| t.confidence == RoleConfidence::Ambiguous)
            .count() as u32;
        ModProfileSummary {
            fingerprint: self.fingerprint.clone(),
            packaging: self.packaging,
            shader_convention: self.shader_convention,
            body_archetype: self.body_archetype,
            entity_kind: self.entity_kind,
            has_orfix: self.has_orfix,
            has_srgb_lightmap_mismatch: self.textures.iter().any(|t| t.has_srgb_mismatch_warning),
            ambiguous_texture_count,
            is_naturally_dark_skin: self.skin_baseline.is_some_and(|s| s.is_naturally_dark_skin),
            variant_count: self.variant_groups.len() as u32,
            diagnostic_badges: self.diagnostic_badges.clone(),
        }
    }

    pub fn find_texture(&self, rel_path: &str) -> Option<&TextureProfileEntry> {
        let target = rel_path.replace('\\', "/").to_ascii_lowercase();
        self.textures
            .iter()
            .find(|t| t.rel_path.to_ascii_lowercase() == target)
    }

    pub fn texture_anatomy(&self, rel_path: &str) -> DrawAnatomyKind {
        let target = rel_path.replace('\\', "/").to_ascii_lowercase();
        self.texture_anatomies
            .get(&target)
            .copied()
            .unwrap_or(DrawAnatomyKind::Unknown)
    }

    pub fn vb0_anatomy(&self, rel_path: &str) -> DrawAnatomyKind {
        let target = rel_path.replace('\\', "/").to_ascii_lowercase();
        self.vb0_anatomies
            .get(&target)
            .copied()
            .unwrap_or(DrawAnatomyKind::Unknown)
    }
}
