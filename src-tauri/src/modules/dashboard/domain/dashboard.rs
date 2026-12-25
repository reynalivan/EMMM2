//! Dashboard read-model shapes.
//!
//! Query results rather than table rows — the field names are SQL aliases,
//! not columns — but they cross IPC, so they belong here rather than in the
//! repo that computes them.

use serde::Serialize;

/// Overview statistics scoped to the selected game.
#[derive(Debug, Clone, Serialize, serde::Deserialize, specta::Type)]
pub struct DashboardStats {
    #[specta(type = f64)]
    pub total_mods: i64,
    #[specta(type = f64)]
    pub enabled_mods: i64,
    #[specta(type = f64)]
    pub disabled_mods: i64,
    #[specta(type = f64)]
    pub favorite_mods: i64,
    #[specta(type = f64)]
    pub total_games: i64,
    #[specta(type = f64)]
    pub total_collections: i64,
    #[specta(type = f64)]
    pub pinned_objects: i64,
}

/// A named object's mod count for the selected game.
#[derive(Debug, Clone, Serialize, serde::Deserialize, specta::Type)]
pub struct ObjectModCount {
    pub object_name: String,
    pub thumbnail_path: Option<String>,
    pub folder_path: Option<String>,
    #[specta(type = f64)]
    pub count: i64,
}

/// A single slice of the category distribution pie chart.
#[derive(Debug, Clone, Serialize, serde::Deserialize, specta::Type)]
pub struct CategorySlice {
    pub category: String,
    #[specta(type = f64)]
    pub count: i64,
}

/// A single bar of the game distribution bar chart.
#[derive(Debug, Clone, Serialize, serde::Deserialize, specta::Type)]
#[allow(dead_code)]
pub struct GameSlice {
    pub game_id: String,
    pub game_name: String,
    #[specta(type = f64)]
    pub count: i64,
}

/// A recently indexed mod for the activity widget.
#[derive(Debug, Clone, Serialize, serde::Deserialize, specta::Type)]
pub struct RecentMod {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub game_name: String,
    pub object_name: Option<String>,
    pub folder_path: String,
    pub indexed_at: Option<String>,
}
