//! Public data types for GameBanana enrichment.

// ── Game-Specific IDs ────────────────────────────────────────────────

/// Known GameBanana game IDs for supported mod loaders.
///
/// Used to scope API queries by game when the caller knows which game
/// the mod folder belongs to, improving enrichment relevance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameBananaGame {
    /// GIMI
    Genshin,
    /// SRMI — Honkai: Star Rail
    StarRail,
    /// ZZMI
    ZenlessZoneZero,
    /// WWMI
    WutheringWaves,
    /// EFMI — Arknights: Endfield
    ArknightsEndfield,
    /// HIMI — Honkai Impact 3rd
    HonkaiImpact3rd,
}

impl GameBananaGame {
    /// Maps an EMMM2 [`GameType`] to its corresponding GameBanana game ID.
    pub fn from_game_type(game_type: crate::modules::games::api::domain::models::GameType) -> Self {
        use crate::modules::games::api::domain::models::GameType;
        match game_type {
            GameType::Gimi => Self::Genshin,
            GameType::Srmi => Self::StarRail,
            GameType::Wwmi => Self::WutheringWaves,
            GameType::Zzmi => Self::ZenlessZoneZero,
            GameType::Efmi => Self::ArknightsEndfield,
            GameType::Himi => Self::HonkaiImpact3rd,
        }
    }

    /// Returns the numeric GameBanana game ID.
    pub fn game_id(self) -> u64 {
        match self {
            Self::Genshin => 8552,
            Self::StarRail => 18366,
            Self::ZenlessZoneZero => 19567,
            Self::WutheringWaves => 20357,
            Self::ArknightsEndfield => 21842,
            Self::HonkaiImpact3rd => 10349,
        }
    }

    /// Returns the GameBanana game slug for URL construction.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Genshin => "genshin-impact",
            Self::StarRail => "honkai-star-rail",
            Self::ZenlessZoneZero => "zenless-zone-zero",
            Self::WutheringWaves => "wuthering-waves",
            Self::ArknightsEndfield => "arknights-endfield",
            Self::HonkaiImpact3rd => "honkai-impact-3rd",
        }
    }

    /// Returns the GameBanana game name string.
    pub fn name(self) -> &'static str {
        match self {
            Self::Genshin => "Genshin Impact",
            Self::StarRail => "Honkai: Star Rail",
            Self::ZenlessZoneZero => "Zenless Zone Zero",
            Self::WutheringWaves => "Wuthering Waves",
            Self::ArknightsEndfield => "Arknights: Endfield",
            Self::HonkaiImpact3rd => "Honkai Impact 3rd",
        }
    }
}

// ── Types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GameBananaRef {
    pub item_type: String,
    pub item_id: u64,
}

impl GameBananaRef {
    /// Canonical public submission URL, without tracking parameters or fragments.
    pub fn canonical_page_url(&self) -> Option<String> {
        let resource_type = match self.item_type.as_str() {
            "Mod" => "mods",
            "Tool" => "tools",
            "Script" => "scripts",
            "Skin" => "skins",
            _ => return None,
        };
        Some(format!(
            "https://gamebanana.com/{resource_type}/{}",
            self.item_id
        ))
    }
}

#[derive(Debug, Clone, Default)]
pub struct GameBananaConfig {
    pub enabled: bool,
    /// When set, scopes API queries to this game's GameBanana section.
    pub game: Option<GameBananaGame>,
}

#[derive(Debug, Clone, Default)]
pub struct GameBananaResult {
    /// Normalized file stems from the mod's _aFiles (e.g. "ultimate_dimentio").
    pub file_stems: Vec<String>,
    /// Optional mod name from the API.
    pub mod_name: Option<String>,
    /// Root category name (e.g. "Skins", "Other/Misc") for type validation.
    pub root_category: Option<String>,
    /// Keywords extracted from the description.
    pub description_keywords: Vec<String>,
}
