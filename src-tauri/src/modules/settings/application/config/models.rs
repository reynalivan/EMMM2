use crate::modules::automation::api::gamepad::{GamepadConfig, OverlayConfig};
use crate::modules::automation::api::hotkeys::{HotkeyConfig, KeyViewerConfig};
use crate::modules::games::api::domain::models::{
    LaunchMode, PreLaunchHookConfig, StandaloneLaunchTarget,
};
use crate::modules::games::api::sqlite::game;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Debug, Clone, specta::Type)]
pub struct GameConfig {
    pub id: String,
    pub name: String,
    pub game_type: crate::modules::games::api::domain::models::GameType,
    #[serde(default)]
    pub instance_path: PathBuf,
    pub mod_path: PathBuf,
    /// Optional per-game ReadyToMove inbox. When absent, the OS Downloads default is used.
    #[serde(default)]
    pub ready_to_move_path: Option<PathBuf>,
    #[serde(default)]
    pub launch_mode: LaunchMode,
    pub game_exe: Option<PathBuf>,
    pub loader_exe: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xxmi_launcher_exe: Option<PathBuf>,
    pub launch_args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub pre_launch: Option<PreLaunchHookConfig>,
    #[serde(default)]
    #[specta(optional)]
    pub standalone_launch_target: StandaloneLaunchTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub official_launcher_exe: Option<PathBuf>,
    /// Transient warnings from path validation. NOT persisted to DB.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub warnings: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, specta::Type)]
pub struct SafetyConfig {
    pub keywords: Vec<String>,
    /// Per-game Safe Mode state. Classification remains unchanged; this only
    /// controls whether runtime apply paths may activate non-safe managed mods.
    #[serde(default)]
    pub runtime_safe_mode_by_game: BTreeMap<String, bool>,
}

impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            keywords: vec!["nsfw".into(), "nude".into(), "18+".into()],
            runtime_safe_mode_by_game: BTreeMap::new(),
        }
    }
}

impl SafetyConfig {
    pub fn runtime_safe_mode_for(&self, game_id: &str) -> bool {
        self.runtime_safe_mode_by_game
            .get(game_id)
            .copied()
            .unwrap_or(false)
    }

    pub fn set_runtime_safe_mode(&mut self, game_id: String, enabled: bool) {
        if enabled {
            self.runtime_safe_mode_by_game.insert(game_id, true);
        } else {
            self.runtime_safe_mode_by_game.remove(&game_id);
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, specta::Type)]
pub struct AiConfig {
    pub enabled: bool,
    pub has_api_key: bool,
    pub base_url: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum CustomToolScope {
    #[default]
    Mod,
    Object,
    Global,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, specta::Type)]
pub struct CustomToolDefinition {
    pub id: String,
    pub name: String,
    pub executable: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub working_dir_template: Option<String>,
    #[serde(default)]
    pub scope: CustomToolScope,
    #[serde(default)]
    pub run_as_admin: bool,
    #[serde(default)]
    pub auto_reconcile_after_exit: bool,
    #[serde(default)]
    pub kill_on_exit: bool,
}

/// User-selected optional executables for integrations that EMMM does not
/// download, bundle, or manage.
#[derive(Serialize, Deserialize, Debug, Clone, Default, specta::Type)]
pub struct ExternalToolsConfig {
    #[serde(default)]
    pub mod_3d_base_assets_dir: Option<PathBuf>,
    #[serde(default)]
    pub mod_3d_auto_download_base_assets: bool,
    #[serde(default)]
    pub custom_tools: Vec<CustomToolDefinition>,
}

/// Explicit consent for the anonymous diagnostics channel. This contains no
/// endpoint, token, or user identity, all delivery configuration is build-time.
#[derive(Serialize, Deserialize, Debug, Clone, Default, specta::Type)]
pub struct DiagnosticsSettings {
    #[serde(default)]
    pub telemetry_enabled: bool,
}

/// Opt-in configuration for compressing idle `DISABLED ` mods into `.emmm-cold/`.
#[derive(Serialize, Deserialize, Debug, Clone, specta::Type)]
pub struct ColdStorageConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_cold_idle_days")]
    pub idle_days: u32,
    #[serde(default = "default_cold_sweep_minutes")]
    pub auto_sweep_minutes: u32,
}

fn default_cold_idle_days() -> u32 {
    30
}

fn default_cold_sweep_minutes() -> u32 {
    60
}

impl Default for ColdStorageConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_days: default_cold_idle_days(),
            auto_sweep_minutes: default_cold_sweep_minutes(),
        }
    }
}

/// Display & motion comfort overrides applied immediately across theme runtime and QuickLiquid.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, specta::Type)]
#[serde(default)]
pub struct DisplayComfortConfig {
    pub ui_scale: f32,
    pub glass_blur_intensity: f32,
    pub reduce_motion_override: bool,
}

impl Default for DisplayComfortConfig {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            glass_blur_intensity: 1.0,
            reduce_motion_override: false,
        }
    }
}

impl DisplayComfortConfig {
    pub fn clamped(self) -> Self {
        Self {
            ui_scale: if self.ui_scale.is_finite() {
                self.ui_scale.clamp(0.85, 1.25)
            } else {
                1.0
            },
            glass_blur_intensity: if self.glass_blur_intensity.is_finite() {
                self.glass_blur_intensity.clamp(0.0, 1.5)
            } else {
                1.0
            },
            reduce_motion_override: self.reduce_motion_override,
        }
    }
}

/// Opt-in calendar-day GameBanana update check schedule.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, specta::Type)]
pub struct DiscoverAutoUpdateConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_discover_update_interval_days")]
    pub interval_days: u32,
    #[serde(default)]
    pub last_run_utc_date: Option<String>,
    #[serde(default = "default_true")]
    pub check_all_games: bool,
}

fn default_discover_update_interval_days() -> u32 {
    7
}

fn default_true() -> bool {
    true
}

impl Default for DiscoverAutoUpdateConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_days: default_discover_update_interval_days(),
            last_run_utc_date: None,
            check_all_games: true,
        }
    }
}

impl DiscoverAutoUpdateConfig {
    pub fn clamped(mut self) -> Self {
        self.interval_days = self.interval_days.clamp(1, 365);
        self.last_run_utc_date = self
            .last_run_utc_date
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self
    }
}

/// Portable Discover author/keyword blacklist persisted inside AppSettings.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq, specta::Type)]
pub struct DiscoverBlacklistConfig {
    #[serde(default)]
    pub blocked_authors: Vec<String>,
    #[serde(default)]
    pub blocked_keywords: Vec<String>,
}

const MAX_BLACKLIST_ENTRIES: usize = 200;
const MAX_BLACKLIST_ENTRY_CHARS: usize = 80;

fn sanitize_blacklist_vec(items: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let bounded: String = trimmed.chars().take(MAX_BLACKLIST_ENTRY_CHARS).collect();
        let key = bounded.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(bounded);
            if out.len() >= MAX_BLACKLIST_ENTRIES {
                break;
            }
        }
    }
    out
}

impl DiscoverBlacklistConfig {
    pub fn sanitized(self) -> Self {
        Self {
            blocked_authors: sanitize_blacklist_vec(self.blocked_authors),
            blocked_keywords: sanitize_blacklist_vec(self.blocked_keywords),
        }
    }
}

/// Retention and checkpoint settings for unified Action History.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, specta::Type)]
pub struct HistorySettings {
    #[serde(default = "default_history_toggle_cap")]
    pub max_single_toggles: u32,
    #[serde(default = "default_history_structural_cap")]
    pub max_structural_entries: u32,
    #[serde(default = "default_history_retention_days")]
    pub retention_days: u32,
    #[serde(default = "default_history_checkpoint_cap")]
    pub max_auto_checkpoints: u32,
    #[serde(default = "default_checkpoint_batch_threshold")]
    pub checkpoint_batch_threshold: u32,
}

fn default_history_toggle_cap() -> u32 {
    200
}
fn default_history_structural_cap() -> u32 {
    500
}
fn default_history_retention_days() -> u32 {
    90
}
fn default_history_checkpoint_cap() -> u32 {
    30
}
fn default_checkpoint_batch_threshold() -> u32 {
    5
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            max_single_toggles: default_history_toggle_cap(),
            max_structural_entries: default_history_structural_cap(),
            retention_days: default_history_retention_days(),
            max_auto_checkpoints: default_history_checkpoint_cap(),
            checkpoint_batch_threshold: default_checkpoint_batch_threshold(),
        }
    }
}

/// Opt-in Windows system tray icon and hide-on-minimize/close preferences.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, specta::Type)]
pub struct TrayConfig {
    #[serde(default)]
    pub show_tray_icon: bool,
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub close_to_tray: bool,
    #[serde(default = "default_true")]
    pub os_notifications_enabled: bool,
}

impl Default for TrayConfig {
    fn default() -> Self {
        Self {
            show_tray_icon: false,
            minimize_to_tray: false,
            close_to_tray: false,
            os_notifications_enabled: true,
        }
    }
}

impl TrayConfig {
    /// Keep the tray icon visible whenever either hide-to-tray behavior is enabled
    /// so the user always retains a discoverable restore path.
    pub fn should_show_tray(&self) -> bool {
        self.show_tray_icon || self.minimize_to_tray || self.close_to_tray
    }
}

/// Opt-in configuration for the Local AI MCP Server (`emmm-mcp`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, specta::Type)]
pub struct McpSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allow_mutations: bool,
    #[serde(default)]
    pub allow_ini_mutations: bool,
    #[serde(default = "default_mcp_startup_timeout_sec")]
    pub startup_timeout_sec: u32,
    #[serde(default = "default_mcp_tool_timeout_sec")]
    pub tool_timeout_sec: u32,
    #[serde(default)]
    pub custom_executable_path: Option<String>,
    #[serde(default)]
    pub custom_workspace_path: Option<String>,
}

fn default_mcp_startup_timeout_sec() -> u32 {
    20
}

fn default_mcp_tool_timeout_sec() -> u32 {
    90
}

impl Default for McpSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_mutations: false,
            allow_ini_mutations: false,
            startup_timeout_sec: default_mcp_startup_timeout_sec(),
            tool_timeout_sec: default_mcp_tool_timeout_sec(),
            custom_executable_path: None,
            custom_workspace_path: None,
        }
    }
}

impl McpSettings {
    pub fn clamped(mut self) -> Self {
        self.startup_timeout_sec = self.startup_timeout_sec.clamp(5, 120);
        self.tool_timeout_sec = self.tool_timeout_sec.clamp(10, 600);
        self.custom_executable_path = self
            .custom_executable_path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.custom_workspace_path = self
            .custom_workspace_path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, specta::Type)]
pub struct AppSettings {
    /// Optimistic-concurrency token for whole-settings IPC saves.
    #[serde(default)]
    #[specta(type = f64)]
    pub revision: u64,
    pub theme: String,
    pub language: String,
    pub games: Vec<GameConfig>,
    pub active_game_id: Option<String>,
    pub safety: SafetyConfig,
    pub ai: AiConfig,
    pub auto_close_launcher: bool,
    #[serde(default)]
    pub hotkeys: HotkeyConfig,
    #[serde(default)]
    pub keyviewer: KeyViewerConfig,
    #[serde(default)]
    pub external_tools: ExternalToolsConfig,
    #[serde(default)]
    pub diagnostics: DiagnosticsSettings,
    #[serde(default)]
    pub cold_storage: ColdStorageConfig,
    #[serde(default)]
    #[specta(optional)]
    pub display_comfort: DisplayComfortConfig,
    #[serde(default)]
    #[specta(optional)]
    pub overlay: OverlayConfig,
    #[serde(default)]
    #[specta(optional)]
    pub gamepad: GamepadConfig,
    #[serde(default)]
    #[specta(optional)]
    pub screenshot_capture_dir: Option<String>,
    #[serde(default)]
    #[specta(optional)]
    pub discover_auto_update: DiscoverAutoUpdateConfig,
    #[serde(default)]
    #[specta(optional)]
    pub discover_blacklist: DiscoverBlacklistConfig,
    #[serde(default)]
    #[specta(optional)]
    pub tray: TrayConfig,
    #[serde(default)]
    #[specta(type = f64)]
    pub download_bandwidth_limit_bps: u64,
    #[serde(default)]
    #[specta(optional)]
    pub history: HistorySettings,
    #[serde(default)]
    #[specta(optional)]
    pub mcp: McpSettings,
}

impl AppSettings {
    /// The game `active_game_id` points at, if it is still configured.
    /// The id and the games list can drift, so every caller must handle `None`.
    pub fn active_game(&self) -> Option<&GameConfig> {
        let active_game_id = self.active_game_id.as_ref()?;
        self.games.iter().find(|game| &game.id == active_game_id)
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            revision: 0,
            theme: "onyx".into(),
            language: "en".into(),
            games: Vec::new(),
            active_game_id: None,
            safety: SafetyConfig::default(),
            ai: AiConfig::default(),
            auto_close_launcher: false,
            hotkeys: HotkeyConfig::default(),
            keyviewer: KeyViewerConfig::default(),
            external_tools: ExternalToolsConfig::default(),
            diagnostics: DiagnosticsSettings::default(),
            cold_storage: ColdStorageConfig::default(),
            display_comfort: DisplayComfortConfig::default(),
            overlay: OverlayConfig::default(),
            gamepad: GamepadConfig::default(),
            screenshot_capture_dir: None,
            discover_auto_update: DiscoverAutoUpdateConfig::default(),
            discover_blacklist: DiscoverBlacklistConfig::default(),
            tray: TrayConfig::default(),
            download_bandwidth_limit_bps: 0,
            history: HistorySettings::default(),
            mcp: McpSettings::default(),
        }
    }
}

pub fn game_row_to_config(row: game::GameRow) -> GameConfig {
    GameConfig {
        id: row.id,
        name: row.name,
        game_type: row.game_type,
        instance_path: PathBuf::from(row.path.clone()),
        mod_path: PathBuf::from(row.mods_path.unwrap_or_else(|| row.path.clone())),
        ready_to_move_path: row.ready_to_move_path.map(PathBuf::from),
        launch_mode: LaunchMode::from_persisted(&row.launch_mode),
        game_exe: row.game_exe.map(PathBuf::from),
        loader_exe: row.loader_exe.or(row.launcher_path).map(PathBuf::from),
        xxmi_launcher_exe: row.xxmi_launcher_exe.map(PathBuf::from),
        launch_args: row.launch_args,
        pre_launch: row
            .pre_launch_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<PreLaunchHookConfig>(raw).ok())
            .map(PreLaunchHookConfig::normalized),
        standalone_launch_target: StandaloneLaunchTarget::from_persisted(
            &row.standalone_launch_target,
        ),
        official_launcher_exe: row.official_launcher_exe.map(PathBuf::from),
        warnings: Vec::new(), // transient, never from DB
    }
}

pub fn config_to_game_row(config: &GameConfig) -> game::GameRow {
    let instance_path = if config.instance_path.as_os_str().is_empty() {
        &config.mod_path
    } else {
        &config.instance_path
    };
    let pre_launch_json = config
        .pre_launch
        .clone()
        .map(PreLaunchHookConfig::normalized)
        .and_then(|hook| serde_json::to_string(&hook).ok());

    game::GameRow {
        id: config.id.clone(),
        name: config.name.clone(),
        game_type: config.game_type,
        path: instance_path.to_string_lossy().to_string(),
        mods_path: Some(config.mod_path.to_string_lossy().to_string()),
        ready_to_move_path: config
            .ready_to_move_path
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        game_exe: config
            .game_exe
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        launcher_path: config
            .loader_exe
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        loader_exe: config
            .loader_exe
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        launch_mode: config.launch_mode.as_persisted().to_string(),
        xxmi_launcher_exe: config
            .xxmi_launcher_exe
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        launch_args: config.launch_args.clone(),
        pre_launch_json,
        standalone_launch_target: config.standalone_launch_target.as_persisted().to_string(),
        official_launcher_exe: config
            .official_launcher_exe
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
    }
}
