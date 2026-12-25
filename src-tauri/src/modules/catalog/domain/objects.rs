//! Object vocabulary shared by the repo, the services and the frontend.
//!
//! These carry `specta::Type`, so they are the TypeScript contract. Storage
//! mapping belongs to the SQLite adapter rather than these domain contracts.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::modules::games::api::domain::models::ItemStatus;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RandomizerMode {
    Default,
    Exclusive,
    Additive,
}

impl RandomizerMode {
    pub fn from_persisted(value: &str) -> Option<Self> {
        match value {
            "exclusive" => Some(Self::Exclusive),
            "additive" => Some(Self::Additive),
            _ => None,
        }
    }

    pub fn persisted(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Exclusive => Some("exclusive"),
            Self::Additive => Some("additive"),
        }
    }
}

/// `Default` is the unfiltered query. Callers spell out only
/// the axes they actually constrain — the full seven-field literal was written
/// out at twenty sites.
#[derive(Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct ObjectFilter {
    pub game_id: String,
    pub search_query: Option<String>,
    pub object_type: Option<String>,
    pub meta_filters: Option<HashMap<String, Vec<String>>>,
    pub sort_by: Option<String>,
    pub status_filter: Option<ItemStatus>,
    #[serde(default)]
    pub has_updates_only: Option<bool>,
}

#[derive(Clone, Serialize, Deserialize, specta::Type)]
pub struct GetObjectsResult {
    pub objects: Vec<ObjectSummary>,
    pub lost_objects: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, specta::Type)]
pub struct ObjectSummary {
    pub id: String,
    pub name: String,
    pub folder_path: String,
    pub matched_entry_key: Option<String>,
    pub matched_alias_name: Option<String>,
    pub matched_confidence: Option<f64>,
    pub matched_reason: Option<String>,
    pub matched_source: Option<String>,
    pub object_type: String,
    pub randomizer_mode: Option<RandomizerMode>,
    pub sub_category: Option<String>,
    pub status: ItemStatus, // 1: ENABLED, 0: DISABLED
    pub metadata: String,
    pub tags: String,
    pub hash_db: Option<crate::modules::games::api::domain::models::HashDbPayload>,
    pub custom_skins: Option<crate::modules::games::api::domain::models::CustomSkinsPayload>,
    pub is_pinned: bool,
    pub is_auto_sync: bool,
    pub thumbnail_path: Option<String>,
    pub created_at: Option<String>,
    #[specta(type = f64)]
    pub mod_count: i64,
    #[specta(type = f64)]
    pub enabled_count: i64,
    #[specta(type = f64)]
    pub safe_mod_count: i64,
    #[specta(type = f64)]
    pub unsafe_mod_count: i64,
    #[specta(type = f64)]
    pub unclassified_mod_count: i64,
    #[specta(type = f64)]
    pub available_update_count: i64,
    pub is_object_disabled: bool,
    pub has_naming_conflict: bool,
    pub active_mod_paths: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
pub struct ObjectRuntimeDescriptor {
    pub id: String,
    pub name: String,
    pub folder_path: String,
    pub folder_path_key: String,
    pub matched_entry_key: Option<String>,
    pub matched_alias_name: Option<String>,
    pub object_type: String,
    pub thumbnail_path: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, specta::Type)]
pub struct CategoryCount {
    pub object_type: String,
    #[specta(type = f64)]
    pub count: i64,
}

#[derive(Clone, Serialize, Deserialize, specta::Type)]
pub struct CreateObjectInput {
    pub game_id: String,
    pub name: String,
    pub folder_path: Option<String>,
    pub object_type: String,
    pub sub_category: Option<String>,
    pub status: Option<ItemStatus>,
    pub metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub thumbnail: Option<CreateObjectThumbnail>,
    pub thumbnail_url: Option<String>,
    pub hash_db: Option<crate::modules::games::api::domain::models::HashDbPayload>,
    pub custom_skins: Option<crate::modules::games::api::domain::models::CustomSkinsPayload>,
}

/// A user-provided thumbnail to be materialized into the new object's folder.
/// The source itself is never persisted: every variant becomes `preview_custom.png`.
#[derive(Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CreateObjectThumbnail {
    File { source_path: String },
    Clipboard { image_data: Vec<u8> },
    Url { url: String },
}

#[derive(Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct UpdateObjectInput {
    pub name: Option<String>,
    pub object_type: Option<String>,
    /// `Default` clears the nullable database override.
    pub randomizer_mode: Option<RandomizerMode>,
    pub sub_category: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub hash_db: Option<crate::modules::games::api::domain::models::HashDbPayload>,
    pub custom_skins: Option<crate::modules::games::api::domain::models::CustomSkinsPayload>,
    pub thumbnail_path: Option<String>,
    pub is_auto_sync: Option<bool>,
    pub is_pinned: Option<bool>,
    pub tags: Option<Vec<String>>,
}

/// Where the object being synced was identified.
///
/// Replaces `db_thumbnail.is_some()`, which the sync used as a stand-in for
/// "MasterDB matched this, so trust its name and type" — a rule that silently
/// changed meaning for any MasterDB entry without a thumbnail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSource {
    /// Matched against the bundled MasterDB; its name and type are canonical.
    MasterDb,
    /// Discovered by walking the mods folder; the folder name is all we have.
    Disk,
}

impl MatchSource {
    /// Whether this source's `object_type` should overwrite what the row holds.
    ///
    /// This is a merge rule, not a column: it lives with the vocabulary rather
    /// than in the repo, which only knows how to run the UPDATE.
    pub fn type_is_authoritative(self) -> bool {
        matches!(self, Self::MasterDb)
    }
}

/// One folder on disk, as offered to identity resolution.
pub struct EnsureObjectInput<'a> {
    pub game_id: &'a str,
    pub folder_path: &'a str,
    pub obj_name: &'a str,
    pub obj_type: &'a str,
    pub db_thumbnail: Option<&'a str>,
    pub db_tags_json: &'a str,
    pub db_metadata_json: &'a str,
    pub db_hash_db_json: Option<&'a str>,
    pub db_custom_skins_json: Option<&'a str>,
    pub source: MatchSource,
}
