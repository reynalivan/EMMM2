use crate::modules::games::api::sqlite::game;
use crate::modules::system::api::sqlite::settings;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;

use super::models::{
    config_to_game_row, game_row_to_config, AiConfig, AppSettings, ColdStorageConfig,
    DiagnosticsSettings, DiscoverAutoUpdateConfig, DiscoverBlacklistConfig, DisplayComfortConfig,
    ExternalToolsConfig, HistorySettings, McpSettings, SafetyConfig, TrayConfig,
};
use super::ConfigService;
use crate::modules::automation::api::gamepad::{GamepadConfig, OverlayConfig};

const HOTKEY_DEFAULTS_VERSION_KEY: &str = "hotkey_defaults_version";
const HOTKEY_DEFAULTS_VERSION: &str = "2";

fn migrate_legacy_hotkey_defaults(
    hotkeys: &mut crate::modules::automation::api::hotkeys::HotkeyConfig,
) {
    if hotkeys.next_preset == "Ctrl+F6" {
        hotkeys.next_preset = "Ctrl+F5".to_string();
    }
    if hotkeys.prev_preset == "Shift+F6" {
        hotkeys.prev_preset = "Shift+F5".to_string();
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct PersistedAiConfig {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    base_url: Option<String>,
}

fn parse_kv_json<T: serde::de::DeserializeOwned + Default>(
    kv: &std::collections::HashMap<String, String>,
    key: &str,
) -> T {
    let Some(raw) = kv.get(key) else {
        return T::default();
    };
    match serde_json::from_str::<T>(raw) {
        Ok(value) => value,
        Err(error) => {
            log::warn!(
                "Settings key '{key}' contains malformed JSON and fell back to default: {error}"
            );
            T::default()
        }
    }
}

impl ConfigService {
    /// Load AppSettings from the SQLite database.
    pub(crate) async fn load_from_db(pool: &SqlitePool) -> Result<AppSettings, AppError> {
        let kv = settings::get_all_settings(pool).await?;
        let games = game::get_all_games(pool)
            .await?
            .into_iter()
            .map(game_row_to_config)
            .collect();

        let theme = kv.get("theme").cloned().unwrap_or_else(|| "onyx".into());
        let language = kv.get("language").cloned().unwrap_or_else(|| "en".into());
        let active_game_id = kv.get("active_game_id").cloned();
        let revision = kv
            .get("settings_revision")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);

        let safety: SafetyConfig = parse_kv_json(&kv, "safety_classification");

        let persisted_ai: PersistedAiConfig = parse_kv_json(&kv, "ai");
        let ai = AiConfig {
            enabled: persisted_ai.enabled,
            has_api_key: false,
            base_url: persisted_ai.base_url,
        };

        let auto_close_launcher = kv
            .get("auto_close_launcher")
            .and_then(|v| v.parse().ok())
            .unwrap_or(false);

        let persisted_hotkeys = kv.get("hotkeys").and_then(|value| {
            serde_json::from_str(value)
                .map_err(|error| {
                    log::warn!("Settings key 'hotkeys' contains malformed JSON: {error}");
                    error
                })
                .ok()
        });
        let mut hotkeys = persisted_hotkeys.clone().unwrap_or_default();
        if kv.get(HOTKEY_DEFAULTS_VERSION_KEY).map(String::as_str) != Some(HOTKEY_DEFAULTS_VERSION)
        {
            if persisted_hotkeys.is_some() {
                migrate_legacy_hotkey_defaults(&mut hotkeys);
            }
            let migration_result = async {
                let mut tx = pool.begin().await?;
                if persisted_hotkeys.is_some() {
                    let hotkeys_json = serde_json::to_string(&hotkeys)?;
                    settings::set_setting(&mut *tx, "hotkeys", &hotkeys_json).await?;
                }
                settings::set_setting(
                    &mut *tx,
                    HOTKEY_DEFAULTS_VERSION_KEY,
                    HOTKEY_DEFAULTS_VERSION,
                )
                .await?;
                tx.commit().await?;
                Ok::<(), AppError>(())
            }
            .await;
            if let Err(error) = migration_result {
                log::warn!("Could not persist hotkey F5 default migration: {error}");
            }
        }

        let keyviewer = parse_kv_json(&kv, "keyviewer");
        let external_tools: ExternalToolsConfig = parse_kv_json(&kv, "external_tools");
        let diagnostics: DiagnosticsSettings = parse_kv_json(&kv, "diagnostics");
        let cold_storage: ColdStorageConfig = parse_kv_json(&kv, "cold_storage");
        let display_comfort: DisplayComfortConfig =
            parse_kv_json::<DisplayComfortConfig>(&kv, "display_comfort").clamped();
        let overlay = parse_kv_json::<OverlayConfig>(&kv, "overlay").clamped();
        let gamepad = parse_kv_json::<GamepadConfig>(&kv, "gamepad").clamped();
        let screenshot_capture_dir = kv
            .get("screenshot_capture_dir")
            .cloned()
            .filter(|s| !s.trim().is_empty());
        let discover_auto_update =
            parse_kv_json::<DiscoverAutoUpdateConfig>(&kv, "discover_auto_update").clamped();
        let discover_blacklist =
            parse_kv_json::<DiscoverBlacklistConfig>(&kv, "discover_blacklist").sanitized();
        let tray: TrayConfig = parse_kv_json(&kv, "tray");
        let download_bandwidth_limit_bps = kv
            .get("download_bandwidth_limit_bps")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let history: HistorySettings = parse_kv_json(&kv, "history");
        let mcp: McpSettings = parse_kv_json::<McpSettings>(&kv, "mcp").clamped();

        Ok(AppSettings {
            revision,
            theme,
            language,
            games,
            active_game_id,
            safety,
            ai,
            auto_close_launcher,
            hotkeys,
            keyviewer,
            external_tools,
            diagnostics,
            cold_storage,
            display_comfort,
            overlay,
            gamepad,
            screenshot_capture_dir,
            discover_auto_update,
            discover_blacklist,
            tray,
            download_bandwidth_limit_bps,
            history,
            mcp,
        })
    }

    /// Write the full AppSettings to the database in a single transaction.
    pub(crate) async fn write_settings_to_db(
        pool: &SqlitePool,
        settings: &AppSettings,
        removed_game_ids: &[String],
    ) -> Result<(), AppError> {
        let mut tx = pool.begin().await?;
        settings::set_setting(
            &mut *tx,
            "settings_revision",
            &settings.revision.to_string(),
        )
        .await?;
        settings::set_setting(&mut *tx, "theme", &settings.theme).await?;
        settings::set_setting(&mut *tx, "language", &settings.language).await?;

        if let Some(ref id) = settings.active_game_id {
            settings::set_setting(&mut *tx, "active_game_id", id).await?;
        } else {
            settings::delete_setting(&mut *tx, "active_game_id").await?;
        }

        settings::set_setting(
            &mut *tx,
            "auto_close_launcher",
            &settings.auto_close_launcher.to_string(),
        )
        .await?;

        let safety_json = serde_json::to_string(&settings.safety)?;
        settings::set_setting(&mut *tx, "safety_classification", &safety_json).await?;

        let ai_json = serde_json::to_string(&PersistedAiConfig {
            enabled: settings.ai.enabled,
            base_url: settings.ai.base_url.clone(),
        })?;
        settings::set_setting(&mut *tx, "ai", &ai_json).await?;

        let hotkeys_json = serde_json::to_string(&settings.hotkeys)?;
        settings::set_setting(&mut *tx, "hotkeys", &hotkeys_json).await?;

        let keyviewer_json = serde_json::to_string(&settings.keyviewer)?;
        settings::set_setting(&mut *tx, "keyviewer", &keyviewer_json).await?;

        let external_tools_json = serde_json::to_string(&settings.external_tools)?;
        settings::set_setting(&mut *tx, "external_tools", &external_tools_json).await?;

        let diagnostics_json = serde_json::to_string(&settings.diagnostics)?;
        settings::set_setting(&mut *tx, "diagnostics", &diagnostics_json).await?;

        let cold_storage_json = serde_json::to_string(&settings.cold_storage)?;
        settings::set_setting(&mut *tx, "cold_storage", &cold_storage_json).await?;

        let comfort_json = serde_json::to_string(&settings.display_comfort.clone().clamped())?;
        settings::set_setting(&mut *tx, "display_comfort", &comfort_json).await?;

        let overlay_json = serde_json::to_string(&settings.overlay.clone().clamped())?;
        settings::set_setting(&mut *tx, "overlay", &overlay_json).await?;

        let gamepad_json = serde_json::to_string(&settings.gamepad.clone().clamped())?;
        settings::set_setting(&mut *tx, "gamepad", &gamepad_json).await?;

        if let Some(ref dir) = settings.screenshot_capture_dir {
            if !dir.trim().is_empty() {
                settings::set_setting(&mut *tx, "screenshot_capture_dir", dir.trim()).await?;
            } else {
                settings::delete_setting(&mut *tx, "screenshot_capture_dir").await?;
            }
        } else {
            settings::delete_setting(&mut *tx, "screenshot_capture_dir").await?;
        }
        let discover_auto_update_json =
            serde_json::to_string(&settings.discover_auto_update.clone().clamped())?;
        settings::set_setting(&mut *tx, "discover_auto_update", &discover_auto_update_json).await?;

        let discover_blacklist_json =
            serde_json::to_string(&settings.discover_blacklist.clone().sanitized())?;
        settings::set_setting(&mut *tx, "discover_blacklist", &discover_blacklist_json).await?;

        let tray_json = serde_json::to_string(&settings.tray)?;
        settings::set_setting(&mut *tx, "tray", &tray_json).await?;

        settings::set_setting(
            &mut *tx,
            "download_bandwidth_limit_bps",
            &settings.download_bandwidth_limit_bps.to_string(),
        )
        .await?;
        let history_json = serde_json::to_string(&settings.history)?;
        settings::set_setting(&mut *tx, "history", &history_json).await?;
        let mcp_json = serde_json::to_string(&settings.mcp.clone().clamped())?;
        settings::set_setting(&mut *tx, "mcp", &mcp_json).await?;

        // Persist games
        for game in &settings.games {
            let row = config_to_game_row(game);
            game::upsert_game(&mut *tx, &row).await?;
        }
        game::delete_games_by_ids(&mut tx, removed_game_ids).await?;

        tx.commit().await?;
        Ok(())
    }
}
