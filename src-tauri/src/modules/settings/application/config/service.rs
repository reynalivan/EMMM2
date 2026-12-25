use crate::platform::fs::file_utils::{
    is_reparse_or_symlink as is_symlink_or_reparse, is_unc_or_device_path,
};
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use sqlx::SqlitePool;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use tauri::AppHandle;

use super::models::{AppSettings, CustomToolDefinition};
use crate::modules::automation::api::hotkeys::{HotkeyConfig, KeyViewerConfig};

pub struct ConfigService {
    pub(super) pool: SqlitePool,
    pub(super) settings: std::sync::RwLock<AppSettings>,
    pub(super) write_lock: Mutex<()>,
    pub(super) settings_authoritative: AtomicBool,
}

impl ConfigService {
    fn read_settings(&self) -> std::sync::RwLockReadGuard<'_, AppSettings> {
        self.settings
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn write_settings(&self) -> std::sync::RwLockWriteGuard<'_, AppSettings> {
        self.settings
            .write()
            .unwrap_or_else(|poison| poison.into_inner())
    }
    /// Run an async future from a synchronous context.
    /// Use the async constructors from current-thread `#[tokio::test]`.
    pub(super) fn run_async<F: std::future::Future>(f: F) -> F::Output {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(f)),
            Err(_) => tauri::async_runtime::block_on(f),
        }
    }

    /// Initialize from Tauri AppHandle. The pool is already migrated by
    /// `app::bootstrap::init_pool`, so this only loads current settings.
    pub fn init(_app_handle: &AppHandle, pool: SqlitePool) -> Self {
        let (settings, settings_authoritative) =
            match Self::run_async(async { Self::load_from_db(&pool).await }) {
                Ok(settings) => (settings, true),
                Err(error) => {
                    log::error!("Failed to load settings from DB: {error}");
                    (AppSettings::default(), false)
                }
            };

        Self {
            pool,
            settings: std::sync::RwLock::new(settings),
            write_lock: Mutex::new(()),
            settings_authoritative: AtomicBool::new(settings_authoritative),
        }
    }

    /// Constructor for tests: takes an already-migrated pool directly.
    pub fn new_for_test(pool: SqlitePool) -> Self {
        let (settings, settings_authoritative) =
            match Self::run_async(async { Self::load_from_db(&pool).await }) {
                Ok(settings) => (settings, true),
                Err(error) => {
                    log::error!("Failed to load test settings from DB: {error}");
                    (AppSettings::default(), false)
                }
            };

        Self {
            pool,
            settings: std::sync::RwLock::new(settings),
            write_lock: Mutex::new(()),
            settings_authoritative: AtomicBool::new(settings_authoritative),
        }
    }

    /// Async test constructor for current-thread tokio tests that cannot use block_in_place.
    pub async fn new_for_test_async(pool: SqlitePool) -> Self {
        let (settings, settings_authoritative) = match Self::load_from_db(&pool).await {
            Ok(settings) => (settings, true),
            Err(error) => {
                log::error!("Failed to load async test settings from DB: {error}");
                (AppSettings::default(), false)
            }
        };

        Self {
            pool,
            settings: std::sync::RwLock::new(settings),
            write_lock: Mutex::new(()),
            settings_authoritative: AtomicBool::new(settings_authoritative),
        }
    }

    pub fn is_authoritative(&self) -> bool {
        self.settings_authoritative.load(Ordering::Acquire)
    }

    pub fn ensure_authoritative(&self) -> Result<(), AppError> {
        if self.is_authoritative() {
            return Ok(());
        }
        let _writer = lock(&self.write_lock);
        if self.is_authoritative() {
            return Ok(());
        }
        let pool = self.pool.clone();
        let reloaded =
            Self::run_async(async { Self::load_from_db(&pool).await }).map_err(|error| {
                AppError::Db(format!("Settings database could not be loaded: {error}"))
            })?;
        let has_api_key = self.read_settings().ai.has_api_key;
        let mut next = reloaded;
        next.ai.has_api_key = has_api_key;
        *self.write_settings() = next;
        self.settings_authoritative.store(true, Ordering::Release);
        Ok(())
    }

    pub async fn reload_from_db(&self, pool: &SqlitePool) -> Result<AppSettings, AppError> {
        let loaded = Self::load_from_db(pool).await?;
        let _writer = lock(&self.write_lock);
        let has_api_key = self.read_settings().ai.has_api_key;
        let mut next = loaded;
        next.ai.has_api_key = has_api_key;
        *self.write_settings() = next.clone();
        self.settings_authoritative.store(true, Ordering::Release);
        Ok(next)
    }

    /// Reset persistent and in-memory settings under the same writer lock.
    pub fn reset_database(&self, app_data_dir: &std::path::Path) -> Result<(), AppError> {
        let _writer = lock(&self.write_lock);
        let next_revision = self
            .read_settings()
            .revision
            .checked_add(1)
            .ok_or_else(|| {
                AppError::Internal("Settings revision counter overflowed during reset".to_string())
            })?;
        let pool = self.pool.clone();
        Self::run_async(async {
            crate::modules::system::api::app::app_service::reset_database_service(
                &pool,
                app_data_dir,
                Some(next_revision),
            )
            .await
        })?;
        let defaults = AppSettings {
            revision: next_revision,
            ..AppSettings::default()
        };
        *self.write_settings() = defaults;
        self.settings_authoritative.store(true, Ordering::Release);
        Ok(())
    }

    pub fn get_settings(&self) -> AppSettings {
        self.read_settings().clone()
    }

    pub fn set_ai_key_status(&self, has_api_key: bool) {
        let _writer = lock(&self.write_lock);
        self.write_settings().ai.has_api_key = has_api_key;
    }

    /// Persist and update the managed download bandwidth cap (`0` = unlimited).
    pub fn set_download_bandwidth_limit_bps(&self, limit_bps: u64) -> Result<(), AppError> {
        let _writer = lock(&self.write_lock);
        let pool = self.pool.clone();
        Self::run_async(async {
            let mut tx = pool.begin().await?;
            crate::modules::system::api::sqlite::settings::set_setting(
                &mut *tx,
                "download_bandwidth_limit_bps",
                &limit_bps.to_string(),
            )
            .await?;
            tx.commit().await?;
            Ok::<(), AppError>(())
        })?;
        self.write_settings().download_bandwidth_limit_bps = limit_bps;
        Ok(())
    }

    /// Read a projection of the settings without cloning the whole struct.
    ///
    /// `get_settings` deep-clones every `GameConfig`, keyword list, and hotkey
    /// binding — fine once per operation, wasteful when a caller only needs one
    /// field and runs per grid card or per bulk item.
    pub fn with_settings<R>(&self, read: impl FnOnce(&AppSettings) -> R) -> R {
        read(&self.read_settings())
    }

    /// The configured game whose mods root contains `path`, if any. Used by
    /// import/restore flows that receive a directory rather than a game id
    /// but must reconcile that game afterwards.
    pub fn game_id_for_path(&self, path: &std::path::Path) -> Option<String> {
        self.with_settings(|settings| {
            settings
                .games
                .iter()
                .find(|game| path.starts_with(&game.mod_path))
                .map(|game| game.id.clone())
        })
    }

    /// The configured mods root for a game, if it has one.
    pub fn mods_root_for(&self, game_id: &str) -> Option<std::path::PathBuf> {
        self.with_settings(|settings| {
            settings
                .games
                .iter()
                .find(|game| game.id == game_id)
                .map(|game| game.mod_path.clone())
        })
    }

    /// Read a projection of a configured game, failing with `AppError::NotFound` if absent.
    pub fn require_game<R>(
        &self,
        game_id: &str,
        read: impl FnOnce(&super::models::GameConfig) -> R,
    ) -> Result<R, AppError> {
        self.with_settings(|settings| {
            settings
                .games
                .iter()
                .find(|game| game.id == game_id)
                .map(read)
        })
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))
    }

    /// The configured mods root for a game, failing with `AppError::NotFound` if absent.
    pub fn require_mods_root(&self, game_id: &str) -> Result<PathBuf, AppError> {
        self.mods_root_for(game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))
    }

    /// Persist a complete settings snapshot without allowing it to bypass the
    /// disk-recovery activation boundary.
    ///
    /// Callers that own one field should use [`Self::update_settings`] so a
    /// snapshot captured before another settings write cannot erase it.
    pub fn save_settings(&self, new_settings: AppSettings) -> Result<AppSettings, AppError> {
        self.update_settings(move |current| {
            if new_settings.revision != current.revision {
                return Err(AppError::Validation(
                    "Settings changed since this screen was loaded. Refresh and retry your edit."
                        .to_string(),
                ));
            }
            if new_settings.active_game_id != current.active_game_id {
                return Err(AppError::Validation(
                    "Use the active-game command to change the active game safely".to_string(),
                ));
            }
            if new_settings.diagnostics.telemetry_enabled != current.diagnostics.telemetry_enabled {
                return Err(AppError::Validation(
                    "Use the diagnostics consent command to change anonymous diagnostics safely"
                        .to_string(),
                ));
            }
            ensure_unique_game_ids(&new_settings)?;
            ensure_existing_mod_paths_unchanged(current, &new_settings)?;
            validate_custom_tools(&new_settings.external_tools.custom_tools)?;
            for game in &new_settings.games {
                for (label, path) in [
                    ("Game executable", game.game_exe.as_ref()),
                    ("Loader executable", game.loader_exe.as_ref()),
                    ("XXMI launcher executable", game.xxmi_launcher_exe.as_ref()),
                ] {
                    if let Some(exe) = path {
                        let raw = exe.to_string_lossy();
                        if !raw.is_empty() {
                            crate::modules::games::api::executable_profiles::validate_local_path(
                                &raw,
                            )
                            .map_err(|error| {
                                AppError::Validation(format!("{label} is invalid: {error}"))
                            })?;
                        }
                    }
                }
                if let Some(args) = &game.launch_args {
                    if args.contains(['\0', '\r', '\n']) {
                        return Err(AppError::Validation(
                            "Launch arguments cannot contain newlines or NUL characters."
                                .to_string(),
                        ));
                    }
                }
            }
            let has_api_key = current.ai.has_api_key;
            // Runtime Safe Mode is controlled by the mutation path, never by
            // a whole Settings payload captured in the frontend.
            let runtime_safe_mode_by_game = current.safety.runtime_safe_mode_by_game.clone();
            *current = new_settings;
            current.ai.has_api_key = has_api_key;
            current.safety.runtime_safe_mode_by_game = runtime_safe_mode_by_game;
            if current
                .active_game_id
                .as_ref()
                .is_some_and(|active_id| !current.games.iter().any(|game| &game.id == active_id))
            {
                current.active_game_id = None;
            }
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    /// Atomically derive and persist a settings change from the latest
    /// in-memory snapshot. The lock intentionally spans the database write:
    /// settings writers are rare, and serializing their commit point prevents
    /// stale whole-struct writes from reverting unrelated fields.
    pub(crate) fn update_settings<R>(
        &self,
        update: impl FnOnce(&mut AppSettings) -> Result<R, AppError>,
    ) -> Result<R, AppError> {
        if !self.settings_authoritative.load(Ordering::Acquire) {
            return Err(AppError::Db(
                "Settings were not loaded authoritatively; restart or repair the database before saving"
                    .to_string(),
            ));
        }
        let _writer = lock(&self.write_lock);
        let current = self.get_settings();
        let mut next = current.clone();
        let output = update(&mut next)?;
        next.revision = current.revision.checked_add(1).ok_or_else(|| {
            AppError::Internal("Settings revision counter overflowed".to_string())
        })?;
        next.safety.keywords = normalize_keywords(&next.safety.keywords);
        next.display_comfort = next.display_comfort.clone().clamped();
        for game in &mut next.games {
            game.pre_launch = game.pre_launch.take().map(|p| p.normalized());
        }
        let removed_game_ids: Vec<String> = current
            .games
            .iter()
            .filter(|existing| !next.games.iter().any(|game| game.id == existing.id))
            .map(|game| game.id.clone())
            .collect();

        let pool = self.pool.clone();
        Self::run_async(async {
            Self::write_settings_to_db(&pool, &next, &removed_game_ids).await
        })?;
        *self.write_settings() = next;
        Ok(output)
    }

    pub fn set_active_game(&self, game_id: Option<String>) -> Result<(), AppError> {
        self.update_settings(move |settings| {
            settings.active_game_id = game_id;
            Ok(())
        })
    }

    pub fn set_auto_close_launcher(&self, enabled: bool) -> Result<(), AppError> {
        self.update_settings(move |settings| {
            settings.auto_close_launcher = enabled;
            Ok(())
        })
    }

    pub fn set_theme(&self, theme: String) -> Result<AppSettings, AppError> {
        let normalized = theme.trim().to_string();
        if normalized.is_empty() {
            return Err(AppError::Validation("Theme cannot be empty".to_string()));
        }
        self.update_settings(move |settings| {
            settings.theme = normalized;
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    pub fn set_language(&self, language: String) -> Result<AppSettings, AppError> {
        let normalized = language.trim().to_string();
        if normalized.is_empty() {
            return Err(AppError::Validation("Language cannot be empty".to_string()));
        }
        self.update_settings(move |settings| {
            settings.language = normalized;
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    pub fn set_display_comfort(
        &self,
        comfort: super::models::DisplayComfortConfig,
    ) -> Result<AppSettings, AppError> {
        let clamped = comfort.clamped();
        self.update_settings(move |settings| {
            settings.display_comfort = clamped;
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    pub fn prune_preset_hotkeys_for_collection(
        &self,
        collection_id: &str,
    ) -> Result<Option<crate::modules::automation::api::hotkeys::HotkeyConfig>, AppError> {
        let had_match = self.with_settings(|s| {
            s.hotkeys
                .preset_shortcuts
                .iter()
                .any(|b| b.collection_id == collection_id)
        });
        if !had_match {
            return Ok(None);
        }
        let target_id = collection_id.to_string();
        let next = self.update_settings(move |settings| {
            settings
                .hotkeys
                .preset_shortcuts
                .retain(|b| b.collection_id != target_id);
            Ok(settings.hotkeys.clone())
        })?;
        Ok(Some(next))
    }

    /// Commit the four runtime control bindings and KeyViewer enablement as
    /// one settings revision. The caller registers OS bindings first and
    /// restores them if this durable write fails.
    pub fn set_hotkey_configuration(
        &self,
        expected_revision: u64,
        hotkeys: HotkeyConfig,
        mut keyviewer: KeyViewerConfig,
    ) -> Result<AppSettings, AppError> {
        crate::modules::automation::api::hotkeys::manager::validate_binding_configuration(
            &hotkeys,
        )?;
        crate::modules::automation::api::hotkeys::validate_keyviewer_configuration(
            &mut keyviewer,
            &hotkeys,
        )?;
        self.update_settings(move |settings| {
            if settings.revision != expected_revision {
                return Err(AppError::Validation(
                    "Settings changed since this screen was loaded. Refresh and retry your edit."
                        .to_string(),
                ));
            }
            settings.hotkeys = hotkeys;
            settings.keyviewer = keyviewer;
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    /// Persist the per-game Safe Mode decision without accepting a stale full
    /// Settings snapshot from the UI.
    pub fn set_runtime_safe_mode(
        &self,
        game_id: &str,
        enabled: bool,
    ) -> Result<AppSettings, AppError> {
        self.update_settings(|settings| {
            if !settings.games.iter().any(|game| game.id == game_id) {
                return Err(AppError::NotFound(format!("Game {game_id} not found")));
            }
            settings
                .safety
                .set_runtime_safe_mode(game_id.to_string(), enabled);
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    pub fn set_mod_inbox_path(
        &self,
        game_id: &str,
        path: Option<String>,
    ) -> Result<AppSettings, AppError> {
        self.update_settings(|settings| {
            let game = settings
                .games
                .iter_mut()
                .find(|game| game.id == game_id)
                .ok_or_else(|| AppError::NotFound(format!("Game {game_id} not found")))?;
            game.ready_to_move_path = path.map(std::path::PathBuf::from);
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    /// Update the diagnostics consent without accepting a stale full settings snapshot.
    pub fn set_telemetry_enabled(&self, enabled: bool) -> Result<AppSettings, AppError> {
        self.update_settings(move |settings| {
            settings.diagnostics.telemetry_enabled = enabled;
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    /// Store the optional 3D viewer base assets folder and opt-in on-demand
    /// character download preference.
    pub fn set_mod_3d_base_assets_config(
        &self,
        dir: Option<PathBuf>,
        auto_download: bool,
    ) -> Result<AppSettings, AppError> {
        if let Some(path) = dir.as_deref() {
            validate_mod_3d_base_assets_dir(path)?;
        }

        self.update_settings(move |settings| {
            settings.external_tools.mod_3d_base_assets_dir = dir;
            settings.external_tools.mod_3d_auto_download_base_assets = auto_download;
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    /// Replace persisted custom external tool definitions after validation.
    pub fn set_custom_tools(
        &self,
        tools: Vec<CustomToolDefinition>,
    ) -> Result<AppSettings, AppError> {
        validate_custom_tools(&tools)?;
        self.update_settings(move |settings| {
            settings.external_tools.custom_tools = tools;
            Ok(())
        })?;
        Ok(self.get_settings())
    }

    /// Get a reference to the pool (for use in commands that need direct DB access).
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

pub(crate) fn validate_elevated_tool_executable(path: &Path) -> Result<(), AppError> {
    let is_exe = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !is_exe {
        return Err(AppError::Validation(format!(
            "Elevated custom tools must be a direct .exe binary: {}",
            path.display()
        )));
    }
    const BLOCKED_SHELLS: &[&str] = &[
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "wscript.exe",
        "cscript.exe",
        "mshta.exe",
    ];
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        if BLOCKED_SHELLS
            .iter()
            .any(|blocked| name.eq_ignore_ascii_case(blocked))
        {
            return Err(AppError::Security(format!(
                "Shell interpreter '{name}' cannot be launched elevated as a custom tool"
            )));
        }
    }
    Ok(())
}

pub(crate) fn validate_mod_3d_base_assets_dir(path: &Path) -> Result<(), AppError> {
    if is_unc_or_device_path(path) {
        return Err(AppError::Validation(
            "3D base assets folder cannot be a network UNC or device path".to_string(),
        ));
    }
    if !path.is_absolute() {
        return Err(AppError::Validation(
            "3D base assets folder path must be absolute".to_string(),
        ));
    }
    let meta = std::fs::symlink_metadata(path).map_err(|_| {
        AppError::NotFound(format!(
            "3D base assets folder not found at: {}",
            path.display()
        ))
    })?;
    if is_symlink_or_reparse(&meta) || !meta.is_dir() {
        return Err(AppError::Validation(format!(
            "3D base assets folder must be a regular, non-symlink directory: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn validate_custom_tool_tokens(template: &str) -> Result<(), AppError> {
    if template.contains('\0') {
        return Err(AppError::Validation(
            "Custom tool template cannot contain NUL bytes".to_string(),
        ));
    }
    const ALLOWED: &[&str] = &[
        "ModPath",
        "ObjectPath",
        "ModsRoot",
        "GameInstancePath",
        "GameExe",
    ];
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(AppError::Validation(
                "Custom tool template has unclosed placeholder token".to_string(),
            ));
        };
        let token = after[..end].trim();
        if !ALLOWED.contains(&token) {
            return Err(AppError::Validation(format!(
                "Unsupported placeholder token '{{{{{token}}}}}'"
            )));
        }
        rest = &after[end + 2..];
    }
    Ok(())
}

pub(crate) fn validate_custom_tools(tools: &[CustomToolDefinition]) -> Result<(), AppError> {
    let mut seen_ids = std::collections::HashSet::with_capacity(tools.len());
    for tool in tools {
        let id = tool.id.trim();
        let name = tool.name.trim();
        if id.is_empty() || name.is_empty() {
            return Err(AppError::Validation(
                "Custom tool id and name must be non-empty".to_string(),
            ));
        }
        if !seen_ids.insert(id.to_string()) {
            return Err(AppError::Validation(format!(
                "Duplicate custom tool id '{id}'"
            )));
        }
        if !tool.executable.is_absolute() || is_unc_or_device_path(&tool.executable) {
            return Err(AppError::Validation(format!(
                "Custom tool executable must be a local absolute file path: {}",
                tool.executable.display()
            )));
        }
        let meta = std::fs::symlink_metadata(&tool.executable).map_err(|_| {
            AppError::Validation(format!(
                "Custom tool executable must be an existing absolute file path: {}",
                tool.executable.display()
            ))
        })?;
        if is_symlink_or_reparse(&meta) || !meta.is_file() {
            return Err(AppError::Validation(format!(
                "Custom tool executable must be a regular, non-symlink file: {}",
                tool.executable.display()
            )));
        }
        if tool.run_as_admin {
            validate_elevated_tool_executable(&tool.executable)?;
        }
        for arg in &tool.args {
            validate_custom_tool_tokens(arg)?;
        }
        if let Some(dir) = tool.working_dir_template.as_deref() {
            validate_custom_tool_tokens(dir)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/service_tests.rs"]
mod tests;

// ── Helpers ──────────────────────────────────────────

fn normalize_keywords(keywords: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for keyword in keywords {
        let next = keyword.trim().to_lowercase();
        if next.is_empty() || normalized.contains(&next) {
            continue;
        }
        normalized.push(next);
    }

    normalized
}

pub(crate) fn ensure_existing_mod_paths_unchanged(
    current: &AppSettings,
    requested: &AppSettings,
) -> Result<(), AppError> {
    for existing in &current.games {
        let Some(updated) = requested.games.iter().find(|game| game.id == existing.id) else {
            continue;
        };
        let old_key = crate::shared::path_key::canonical_path_key_for_path(&existing.mod_path);
        let new_key = crate::shared::path_key::canonical_path_key_for_path(&updated.mod_path);
        if old_key != new_key {
            return Err(AppError::Validation(format!(
                "Use the Mods directory command to change the Mods root for '{}' safely",
                existing.name
            )));
        }
    }
    Ok(())
}

pub fn validate_game_mod_path(
    path: &std::path::Path,
    app_data_dir: Option<&std::path::Path>,
) -> Result<(), AppError> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(AppError::Validation(
            "Game mods directory must be a non-empty absolute path".to_string(),
        ));
    }
    if is_unc_or_device_path(path) {
        return Err(AppError::Validation(
            "Game mods directory cannot be a UNC or device path".to_string(),
        ));
    }
    if path.parent().is_none() {
        return Err(AppError::Validation(
            "Game mods directory cannot be a filesystem root".to_string(),
        ));
    }
    if let Some(app_data) = app_data_dir {
        let norm_path = crate::shared::path_key::canonical_path_key_for_path(path);
        let norm_app_data = crate::shared::path_key::canonical_path_key_for_path(app_data);
        if norm_path == norm_app_data
            || norm_path.starts_with(&format!("{norm_app_data}/"))
            || norm_app_data.starts_with(&format!("{norm_path}/"))
        {
            return Err(AppError::Validation(
                "Game mods directory cannot overlap the application data directory".to_string(),
            ));
        }
    }
    Ok(())
}

pub(crate) fn ensure_unique_game_ids(settings: &AppSettings) -> Result<(), AppError> {
    let mut game_ids = std::collections::HashSet::with_capacity(settings.games.len());
    for game in &settings.games {
        if !game_ids.insert(game.id.as_str()) {
            return Err(AppError::Validation(format!(
                "Settings contain duplicate game id '{}'",
                game.id
            )));
        }
    }
    Ok(())
}
