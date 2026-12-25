use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ColdStorageState {
    Compressing,
    Cold,
    Restoring,
}

impl ColdStorageState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compressing => "compressing",
            Self::Cold => "cold",
            Self::Restoring => "restoring",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "compressing" => Self::Compressing,
            "restoring" => Self::Restoring,
            _ => Self::Cold,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ColdCompressionPreset {
    #[default]
    Fast,
    Max,
    Zstd,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ColdStorageCandidateDto {
    pub mod_id: String,
    pub mod_name: String,
    pub folder_path: String,
    pub relative_path: String,
    pub is_safe: bool,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub disabled_at: Option<String>,
    pub idle_days: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ColdStorageArchiveDto {
    pub mod_id: String,
    pub game_id: String,
    pub mod_name: String,
    pub original_rel_path: String,
    pub archive_rel_path: String,
    pub is_safe: bool,
    #[specta(type = f64)]
    pub original_bytes: u64,
    #[specta(type = f64)]
    pub compressed_bytes: u64,
    pub file_count: u32,
    pub storage_state: ColdStorageState,
    pub archived_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ColdStorageOverviewDto {
    pub candidates: Vec<ColdStorageCandidateDto>,
    pub archives: Vec<ColdStorageArchiveDto>,
    #[specta(type = f64)]
    pub total_candidate_bytes: u64,
    #[specta(type = f64)]
    pub total_original_bytes: u64,
    #[specta(type = f64)]
    pub total_compressed_bytes: u64,
    #[specta(type = f64)]
    pub total_reclaimed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ColdStorageActionResultDto {
    pub processed: u32,
    pub failed: u32,
    #[specta(type = f64)]
    pub reclaimed_bytes: u64,
    pub errors: Vec<String>,
}
