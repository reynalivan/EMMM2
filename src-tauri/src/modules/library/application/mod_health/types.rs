use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModHealthSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModHealthSupportLevel {
    Basic,
    Supported,
    Experimental,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModHealthIssue {
    pub severity: ModHealthSeverity,
    pub code: String,
    pub message: String,
    pub file_path: Option<String>,
    pub section: Option<String>,
    #[specta(type = Option<f64>)]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub library_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModFileManifestEntry {
    pub relative_path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModAssetEntry {
    pub relative_path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub source_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub asset_role: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct ModAssetManifestCounts {
    #[specta(type = f64)]
    pub referenced: u64,
    #[specta(type = f64)]
    pub inactive_only: u64,
    #[specta(type = f64)]
    pub orphan: u64,
    #[specta(type = f64)]
    pub external_reference: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct ModAssetManifest {
    pub referenced: Vec<ModAssetEntry>,
    pub inactive_only: Vec<ModAssetEntry>,
    pub orphan: Vec<ModAssetEntry>,
    pub external_reference: Vec<ModAssetEntry>,
    pub counts: ModAssetManifestCounts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModControlKind {
    KeyToggle,
    MenuToggle,
    Present,
    ShapeVariable,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModControl {
    pub kind: ModControlKind,
    pub section: String,
    pub file_path: String,
    pub key: Option<String>,
    pub back: Option<String>,
    pub variable: Option<String>,
    pub values: Vec<String>,
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModPerfTier {
    Light,
    Medium,
    Heavy,
    Overkill,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModPerfProfile {
    pub tier: ModPerfTier,
    #[specta(type = f64)]
    pub est_vram_bytes: u64,
    #[specta(type = f64)]
    pub mesh_buffer_bytes: u64,
    pub texture_count: u32,
    pub large_texture_count: u32,
    pub missing_mipmap_count: u32,
    pub peak_texture_dim: u32,
    pub ini_hook_count: u32,
    pub can_optimize_textures: bool,
    pub recommended_max_dim: Option<u32>,
    #[specta(type = f64)]
    pub est_savable_vram_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModHealthReport {
    pub support_level: ModHealthSupportLevel,
    pub issues: Vec<ModHealthIssue>,
    pub manifest: ModAssetManifest,
    pub file_manifest: Vec<ModFileManifestEntry>,
    pub controls: Vec<ModControl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub perf_profile: Option<ModPerfProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct GameModDiagnosticsReport {
    #[specta(type = f64)]
    pub scanned_ini_count: u64,
    pub issues: Vec<ModHealthIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct HeavyModSummaryDto {
    pub relative_path: String,
    pub name: String,
    pub profile: ModPerfProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GameHeavyModsReportDto {
    pub scanned_mod_count: u32,
    pub heavy_count: u32,
    pub overkill_count: u32,
    pub medium_count: u32,
    #[specta(type = f64)]
    pub total_est_vram_bytes: u64,
    #[specta(type = f64)]
    pub total_savable_vram_bytes: u64,
    pub heavy_mods: Vec<HeavyModSummaryDto>,
}
