//! Browser download DTOs crossing IPC.

/// DTO for the frontend download list.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct BrowserDownloadDto {
    pub id: String,
    pub game_id: String,
    pub session_id: Option<String>,
    pub filename: String,
    pub file_path: Option<String>,
    pub source_url: Option<String>,
    pub status: String,
    #[specta(type = Option<f64>)]
    pub bytes_total: Option<i64>,
    #[specta(type = f64)]
    pub bytes_received: i64,
    pub error_msg: Option<String>,
    pub can_resume: Option<bool>,
    pub tab_label: Option<String>,
    pub queue_order: i64,
    pub started_at: String,
    pub finished_at: Option<String>,
    #[specta(type = Option<f64>)]
    pub gamebanana_item_id: Option<i64>,
    pub thumbnail_path: Option<String>,
    pub category_name: Option<String>,
    #[serde(default)]
    pub file_missing: bool,
}

/// Optional Discover catalog metadata persisted alongside a GameBanana download.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DiscoverDownloadMeta {
    pub mod_name: Option<String>,
    pub author: Option<String>,
    pub gb_category_name: Option<String>,
    pub mapped_category: Option<String>,
    pub preferred_object_id: Option<String>,
    pub thumbnail_url: Option<String>,
    pub local_thumbnail_path: Option<String>,
    #[serde(default)]
    pub gb_file_id: Option<u64>,
    #[serde(default)]
    pub gb_file_md5: Option<String>,
    #[serde(default)]
    pub gb_date_added: Option<u64>,
    #[serde(default)]
    pub gb_date_modified: Option<u64>,
    #[serde(default)]
    pub gb_version: Option<String>,
    #[serde(default)]
    pub replaces_mod_id: Option<String>,
    #[serde(default)]
    pub expected_file_size: Option<u64>,
}

/// A verified GameBanana page that initiated a Discover download.
///
/// This is intentionally unavailable for ordinary download URLs: a CDN or
/// signed asset URL is not reliable submission identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserGameBananaProvenance {
    pub origin_page_url: String,
    pub item_type: String,
    pub item_id: u64,
    pub discover_meta_json: Option<String>,
}
