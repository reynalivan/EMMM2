use serde::{Deserialize, Serialize};
use serde_repr::{Deserialize_repr, Serialize_repr};
use std::fmt;
use std::str::FromStr;

/// Supported game types (3DMigoto modding frameworks)
#[derive(Debug, Clone, Copy, Serialize_repr, Deserialize_repr, PartialEq, Eq)]
#[repr(u8)]
pub enum GameType {
    Gimi = 0,
    Srmi = 1,
    Wwmi = 2,
    Zzmi = 3,
    Efmi = 4,
    Himi = 5,
}

// serde_repr serializes this enum as its numeric discriminant, but the specta
// derive would export the variant *names* ("Gimi" | ...) — a wire-format lie.
// Delegate to u8 so the generated TS sees `number`, matching serde_repr.
impl specta::Type for GameType {
    fn inline(
        type_map: &mut specta::TypeCollection,
        generics: specta::Generics,
    ) -> specta::DataType {
        <u8 as specta::Type>::inline(type_map, generics)
    }
}

/// Status of an object or mod
#[derive(Debug, Clone, Copy, Serialize_repr, Deserialize_repr, PartialEq, Eq)]
#[repr(i64)]
#[derive(Default)]
pub enum ItemStatus {
    Disabled = 0,
    #[default]
    Enabled = 1,
}

// Same serde_repr/specta mismatch as GameType above: export as `number`.
impl specta::Type for ItemStatus {
    fn inline(
        type_map: &mut specta::TypeCollection,
        generics: specta::Generics,
    ) -> specta::DataType {
        <i64 as specta::Type>::inline(type_map, generics)
    }
}

impl ItemStatus {
    pub fn is_enabled(&self) -> bool {
        *self == ItemStatus::Enabled
    }

    pub fn from_is_disabled(disabled: bool) -> Self {
        if disabled {
            ItemStatus::Disabled
        } else {
            ItemStatus::Enabled
        }
    }
}

impl FromStr for ItemStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "active" | "enabled" | "1" => Ok(ItemStatus::Enabled),
            "disabled" | "0" => Ok(ItemStatus::Disabled),
            _ => Err(format!("Unknown status: {s}")),
        }
    }
}

impl fmt::Display for GameType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GameType::Gimi => write!(f, "GIMI"),
            GameType::Srmi => write!(f, "SRMI"),
            GameType::Wwmi => write!(f, "WWMI"),
            GameType::Zzmi => write!(f, "ZZMI"),
            GameType::Efmi => write!(f, "EFMI"),
            GameType::Himi => write!(f, "HIMI"),
        }
    }
}

impl FromStr for GameType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_uppercase().as_str() {
            "GIMI" => Ok(GameType::Gimi),
            "SRMI" => Ok(GameType::Srmi),
            "WWMI" => Ok(GameType::Wwmi),
            "ZZMI" => Ok(GameType::Zzmi),
            "EFMI" => Ok(GameType::Efmi),
            "HIMI" => Ok(GameType::Himi),
            _ => Err(format!("Unknown game type: {s}")),
        }
    }
}

impl GameType {
    /// Every supported game, in discriminant order. The single roster — callers
    /// that need "all games" must iterate this rather than restate the list.
    pub const ALL: [GameType; 6] = [
        GameType::Gimi,
        GameType::Srmi,
        GameType::Wwmi,
        GameType::Zzmi,
        GameType::Efmi,
        GameType::Himi,
    ];

    pub fn display_name(&self) -> &'static str {
        match self {
            GameType::Gimi => "GIMI",
            GameType::Srmi => "SRMI",
            GameType::Wwmi => "WWMI",
            GameType::Zzmi => "ZZMI",
            GameType::Efmi => "EFMI",
            GameType::Himi => "HIMI",
        }
    }

    /// The lowercase code used to name bundled resource files (schemas, MasterDB).
    pub fn resource_code(&self) -> &'static str {
        match self {
            GameType::Gimi => "gimi",
            GameType::Srmi => "srmi",
            GameType::Wwmi => "wwmi",
            GameType::Zzmi => "zzmi",
            GameType::Efmi => "efmi",
            GameType::Himi => "himi",
        }
    }

    /// Recover a `GameType` from the `Serialize_repr` discriminant the frontend
    /// round-trips. Returns `None` for a value outside the enum.
    pub fn from_repr(raw: i32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|game_type| *game_type as i32 == raw)
    }
}

/// Determines which executable owns a game's launch flow.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum LaunchMode {
    #[default]
    Standalone,
    XxmiManaged,
}

impl LaunchMode {
    pub fn from_persisted(value: &str) -> Self {
        match value {
            "xxmi_managed" => Self::XxmiManaged,
            _ => Self::Standalone,
        }
    }

    pub fn as_persisted(self) -> &'static str {
        match self {
            Self::Standalone => "standalone",
            Self::XxmiManaged => "xxmi_managed",
        }
    }
}

/// Determines what happens after starting a standalone loader (e.g., 3DMigoto).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum StandaloneLaunchTarget {
    #[default]
    DirectExe,
    OfficialLauncher,
    LoaderOnly,
}

impl StandaloneLaunchTarget {
    pub fn from_persisted(value: &str) -> Self {
        match value {
            "official_launcher" => Self::OfficialLauncher,
            "loader_only" => Self::LoaderOnly,
            _ => Self::DirectExe,
        }
    }

    pub fn as_persisted(self) -> &'static str {
        match self {
            Self::DirectExe => "direct_exe",
            Self::OfficialLauncher => "official_launcher",
            Self::LoaderOnly => "loader_only",
        }
    }
}

/// Result of a successful folder validation
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct GameInfo {
    pub path: String,
    pub launcher_path: Option<String>,
    pub mods_path: String,
}

fn default_prelaunch_true() -> bool {
    true
}

fn default_prelaunch_timeout_secs() -> u32 {
    30
}

/// Optional per-game pre-launch utility hook executed before XXMI or standalone game binaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PreLaunchHookConfig {
    pub enabled: bool,
    pub executable_path: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub working_dir: Option<String>,
    #[serde(default = "default_prelaunch_true")]
    pub wait_for_exit: bool,
    #[serde(default = "default_prelaunch_timeout_secs")]
    pub timeout_secs: u32,
    #[serde(default = "default_prelaunch_true")]
    pub abort_launch_on_failure: bool,
    #[serde(default)]
    pub run_as_admin: bool,
}

impl PreLaunchHookConfig {
    pub fn normalized(mut self) -> Self {
        self.timeout_secs = self.timeout_secs.clamp(5, 120);
        self.executable_path = self.executable_path.trim().to_string();
        self.args = self
            .args
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        self.working_dir = self
            .working_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        self
    }
}

/// Startup config status returned to frontend
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, specta::Type)]
pub enum ConfigStatus {
    FreshInstall,
    HasConfig,
}

/// Strongly-typed payload for an object's known hashed files
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default)]
pub struct HashDbPayload(pub std::collections::HashMap<String, Vec<String>>);

/// One custom skin/outfit stored on an object.
///
/// Object rows use the same array shape as the MasterDB. Keeping this DTO in
/// the domain layer lets object reads expose that persisted shape without
/// depending on the matching application module.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct StoredCustomSkin {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub thumbnail_skin_path: Option<String>,
    #[serde(default)]
    pub rarity: Option<String>,
}

/// Strongly-typed payload for custom skins attached to an object.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default)]
pub struct CustomSkinsPayload(pub Vec<StoredCustomSkin>);

#[cfg(test)]
#[path = "models_test.rs"]
mod tests;

/// Represents a row in the `objects` table.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct GameObject {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub folder_path: String,
    pub folder_path_key: String,
    pub status: ItemStatus,
    pub object_type: String,
    pub randomizer_mode: Option<crate::modules::catalog::api::domain::objects::RandomizerMode>,
    pub sub_category: Option<String>,
    pub tags: String,
    pub metadata: String,
    pub hash_db: Option<HashDbPayload>,
    pub custom_skins: Option<CustomSkinsPayload>,
    pub thumbnail_path: Option<String>,
    pub is_pinned: bool,
    pub is_auto_sync: bool,
    pub created_at: String,
}
