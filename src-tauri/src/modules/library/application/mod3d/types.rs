use crate::modules::library::application::mod_profile::ModProfileSummary;
use serde::{Deserialize, Serialize};

/// Structural shading profile ID (decoupled from game-name branching in shaders).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Mod3dProfileId {
    GimiToon,
    SrmiToon,
    ZzmiPacked,
    WwmiNormalData,
    GenericUnlit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Mod3dTextureRole {
    Diffuse,
    NormalMap,
    NormalData,
    LightMap,
    MaterialMap,
    EmissionMap,
    OpacityMap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Mod3dTextureBinding {
    pub role: Mod3dTextureRole,
    pub rel_path: String,
    pub abs_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Mod3dBufferRef {
    pub resource_name: String,
    pub rel_path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub stride: Option<u32>,
    pub format: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Mod3dToggleOption {
    pub var_name: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub values: Vec<f64>,
    pub default_value: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Mod3dMeshDraw {
    pub id: String,
    pub ini_rel_path: String,
    pub section_name: String,
    pub vertex_buffer: Option<Mod3dBufferRef>,
    pub texcoord_buffer: Option<Mod3dBufferRef>,
    pub blend_buffer: Option<Mod3dBufferRef>,
    pub index_buffer: Option<Mod3dBufferRef>,
    pub index_count: Option<u32>,
    pub start_index: u32,
    pub base_vertex: i32,
    pub is_auto_draw: bool,
    pub textures: Vec<Mod3dTextureBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Mod3dFbxFaceFill {
    pub fbx_rel_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diffuse_rel_path: Option<String>,
    pub character_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Mod3dHeadAnchorSource {
    BlendBone,
    BodyNeckLoop,
    CavitySilhouette,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Mod3dHeadAnchor {
    pub neck_center: [f32; 3],
    pub neck_radius: f32,
    pub head_center: [f32; 3],
    pub crown_y: f32,
    pub face_width_w: f32,
    pub has_built_in_face: bool,
    pub source: Mod3dHeadAnchorSource,
    pub confidence: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Mod3dManifest {
    pub folder_path: String,
    pub profile_id: Mod3dProfileId,
    pub fingerprint: String,
    pub draws: Vec<Mod3dMeshDraw>,
    pub textures: Vec<Mod3dTextureBinding>,
    pub has_emission_map: bool,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub up_axis: String,
    #[serde(default)]
    pub reconstruct_normal_z: bool,
    #[serde(default)]
    pub toggles: Vec<Mod3dToggleOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_face_fbx: Option<Mod3dFbxFaceFill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_anchor: Option<Mod3dHeadAnchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_profile: Option<ModProfileSummary>,
}
