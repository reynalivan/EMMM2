//! HotkeyManager — bridges OS-level global hotkeys to action planners.
//!
//! Owns global shortcut registration lifecycle through `tauri-plugin-global-shortcut`,
//! and dispatches events to action planners.
//!
//! **Threading model:**
//! - Registration/unregistration happens through Tauri plugin APIs.
//! - Event listening is callback-driven via plugin handler (configured in `lib.rs`).
//! - `HotkeyState` (debounce/switch_lock) is protected by `Mutex`.

use crate::shared::errors::AppError;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tauri::Manager;
use tauri_plugin_global_shortcut::Shortcut;

use crate::modules::settings::api::config::{AppSettings, ConfigService};
use crate::shared::sync::lock;

use super::cycle_preset::{execute_apply_preset_by_id, execute_cycle_preset, CycleDirection};
use super::focus;
use super::notice::{HotkeyActionOutcome, HotkeyNoticeKind};
use super::validation::{build_registration, parse_os_shortcut};
pub use super::validation::{normalize_shortcut, parse_hotkey, HotkeyTarget};
pub(crate) use super::validation::{
    validate_binding_configuration, validate_overlay_replay_settings,
};
pub(crate) use super::validation::{ShortcutRegistrationSink, TauriShortcutRegistrationSink};
use super::{get_key_string, HotkeyAction, HotkeyConfig, HotkeyState};
use crate::modules::automation::application::gamepad::OverlayConfig;

/// `Some` for the two preset-cycling actions, `None` for everything else.
fn preset_cycle_direction(action: HotkeyAction) -> Option<CycleDirection> {
    match action {
        HotkeyAction::NextPreset => Some(CycleDirection::Next),
        HotkeyAction::PrevPreset => Some(CycleDirection::Previous),
        _ => None,
    }
}

async fn publish_action_notice(
    app: &tauri::AppHandle,
    context: &HotkeyGameContext,
    press_settings: &AppSettings,
    result: &Result<HotkeyActionOutcome, AppError>,
) {
    let settings = app
        .try_state::<ConfigService>()
        .map(|config| config.get_settings())
        .unwrap_or_else(|| press_settings.clone());
    let outcome = match result {
        Ok(outcome) => outcome.clone(),
        Err(error) => HotkeyActionOutcome {
            kind: HotkeyNoticeKind::Failed,
            previous_collection: None,
            collection: None,
            safe_mode: settings.safety.runtime_safe_mode_for(context.game_id()),
            message: Some(error.to_string()),
            runtime_generation: None,
            log_summary: String::new(),
        },
    };
    let game = settings
        .games
        .iter()
        .find(|game| game.id == context.game_id() && game.mod_path == context.mods_path())
        .cloned();
    let reload_binding = match tokio::task::spawn_blocking(move || {
        game.and_then(|game| {
            crate::modules::automation::application::keyviewer::generator::discover_reload_key_for_game(&game)
                .ok()
                .map(|config| config.reload_config_key)
        })
    })
    .await
    {
        Ok(binding) => binding,
        Err(error) => {
            log::warn!("Could not resolve reload binding for hotkey notice: {error}");
            None
        }
    };

    let Some(controller) = app.try_state::<
        crate::modules::automation::adapters::tauri::hotkey_notice::HotkeyNoticeController,
    >() else {
        log::warn!("Hotkey notice controller is unavailable");
        return;
    };
    let notice = controller.build_notice(context, &settings, outcome, reload_binding);
    controller.publish(app, notice);
}

type HotkeyMap = HashMap<u32, (Shortcut, HotkeyTarget)>;

#[derive(Clone)]
pub(crate) struct HotkeyGameContext {
    game_id: String,
    game_name: String,
    mods_path: PathBuf,
    root_proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
}

impl HotkeyGameContext {
    pub(crate) fn capture_for_game(
        settings: &crate::modules::settings::api::config::AppSettings,
        game_id: &str,
    ) -> Result<Self, AppError> {
        let game = settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?;
        Ok(Self {
            game_id: game.id.clone(),
            game_name: game.name.clone(),
            mods_path: game.mod_path.clone(),
            root_proof: crate::platform::fs::file_utils::FilesystemIdentityProof::capture(
                &game.mod_path,
            )?,
        })
    }

    pub(crate) fn capture(
        settings: &crate::modules::settings::api::config::AppSettings,
    ) -> Result<Self, AppError> {
        let game = settings
            .active_game()
            .ok_or_else(|| AppError::Validation("No active game selected".to_string()))?;
        Ok(Self {
            game_id: game.id.clone(),
            game_name: game.name.clone(),
            mods_path: game.mod_path.clone(),
            root_proof: crate::platform::fs::file_utils::FilesystemIdentityProof::capture(
                &game.mod_path,
            )?,
        })
    }

    pub(crate) fn game_id(&self) -> &str {
        &self.game_id
    }

    pub(crate) fn mods_path(&self) -> &Path {
        &self.mods_path
    }

    pub(crate) fn game_name(&self) -> &str {
        &self.game_name
    }

    pub(crate) fn root_identity(&self) -> &str {
        self.root_proof.identity()
    }

    pub(super) fn validate_with_hotkey_requirement(
        &self,
        settings: &crate::modules::settings::api::config::AppSettings,
        require_hotkeys_enabled: bool,
    ) -> Result<(), AppError> {
        let current = settings.active_game().ok_or_else(|| {
            AppError::Validation("Operation canceled because the selected game changed".to_string())
        })?;
        if (require_hotkeys_enabled && !settings.hotkeys.enabled)
            || current.id != self.game_id
            || current.mod_path != self.mods_path
        {
            return Err(AppError::Validation(
                "Operation canceled because hotkeys were disabled or the selected game changed"
                    .to_string(),
            ));
        }
        self.root_proof.validate(&self.mods_path)
    }

    pub(super) fn validate(
        &self,
        settings: &crate::modules::settings::api::config::AppSettings,
    ) -> Result<(), AppError> {
        self.validate_with_hotkey_requirement(settings, true)
    }
}

// ─── HotkeyManager ──────────────────────────────────────────────────────────

/// Managed Tauri state — owns OS hotkey lifecycle.
pub struct HotkeyManager {
    registration_lifecycle: Mutex<()>,
    /// Map from normalized shortcut string → action enum. Non-empty exactly
    /// while shortcuts are registered, so it also answers `is_enabled`.
    key_map: Mutex<HotkeyMap>,
    /// Debounce / switch-lock state.
    state: Mutex<HotkeyState>,
    /// One-shot release signals for OS shortcuts that will later synthesize a
    /// 3DMigoto reload chord. The signal is armed before the async work starts
    /// so a quick key release cannot be lost.
    release_waiters: Mutex<HashMap<u32, Arc<tokio::sync::Notify>>>,
}

impl Default for HotkeyManager {
    fn default() -> Self {
        Self::new()
    }
}

struct HotkeyActionGuard {
    app: tauri::AppHandle,
    shortcut_id: Option<u32>,
    waiter: Arc<tokio::sync::Notify>,
}

impl Drop for HotkeyActionGuard {
    fn drop(&mut self) {
        if let Some(hotkey_manager) = self.app.try_state::<HotkeyManager>() {
            if let Some(id) = self.shortcut_id {
                let mut waiters = lock(&hotkey_manager.release_waiters);
                if waiters
                    .get(&id)
                    .is_some_and(|current| Arc::ptr_eq(current, &self.waiter))
                {
                    waiters.remove(&id);
                }
            }
            hotkey_manager.inner().release();
        }
    }
}

impl HotkeyManager {
    /// Create a new HotkeyManager.
    pub fn new() -> Self {
        Self {
            registration_lifecycle: Mutex::new(()),
            key_map: Mutex::new(HashMap::new()),
            state: Mutex::new(HotkeyState::new()),
            release_waiters: Mutex::new(HashMap::new()),
        }
    }

    /// Update shortcuts after settings change, restoring the old registration
    /// if the OS rejects any part of the replacement set.
    pub fn update_bindings(
        &self,
        app: &tauri::AppHandle,
        config: &HotkeyConfig,
    ) -> Result<(), AppError> {
        let active_game_id = app
            .try_state::<ConfigService>()
            .and_then(|service| service.get_settings().active_game_id);
        self.update_bindings_for_game(app, config, active_game_id.as_deref())
    }

    pub fn update_bindings_for_game(
        &self,
        app: &tauri::AppHandle,
        config: &HotkeyConfig,
        active_game_id: Option<&str>,
    ) -> Result<(), AppError> {
        let overlay = app
            .try_state::<ConfigService>()
            .map(|service| service.get_settings().overlay);
        let lifecycle = self.registration_lifecycle();
        let mut sink = TauriShortcutRegistrationSink::new(app);
        self.update_bindings_for_game_with_sink_and_overlay(
            &lifecycle,
            &mut sink,
            config,
            active_game_id,
            overlay.as_ref(),
        )
    }

    pub(crate) fn registration_lifecycle(&self) -> MutexGuard<'_, ()> {
        lock(&self.registration_lifecycle)
    }

    #[cfg(test)]
    pub(crate) fn update_bindings_with_sink(
        &self,
        lifecycle: &MutexGuard<'_, ()>,
        sink: &mut impl ShortcutRegistrationSink,
        config: &HotkeyConfig,
    ) -> Result<(), AppError> {
        self.update_bindings_for_game_with_sink(lifecycle, sink, config, None)
    }

    #[cfg(test)]
    pub(crate) fn update_bindings_for_game_with_sink(
        &self,
        lifecycle: &MutexGuard<'_, ()>,
        sink: &mut impl ShortcutRegistrationSink,
        config: &HotkeyConfig,
        active_game_id: Option<&str>,
    ) -> Result<(), AppError> {
        self.update_bindings_for_game_with_sink_and_overlay(
            lifecycle,
            sink,
            config,
            active_game_id,
            None,
        )
    }

    pub(crate) fn update_bindings_for_game_with_sink_and_overlay(
        &self,
        _lifecycle: &MutexGuard<'_, ()>,
        sink: &mut impl ShortcutRegistrationSink,
        config: &HotkeyConfig,
        active_game_id: Option<&str>,
        overlay: Option<&OverlayConfig>,
    ) -> Result<(), AppError> {
        validate_binding_configuration(config)?;
        let entries = if config.enabled {
            Some(build_registration(config, active_game_id, overlay)?)
        } else if let Some(overlay_cfg) = overlay.filter(|o| o.enabled) {
            Some(vec![(
                parse_os_shortcut(&overlay_cfg.shortcut)?,
                HotkeyTarget::IngameOverlay,
            )])
        } else {
            None
        };
        let previous: Vec<(Shortcut, HotkeyTarget)> = lock(&self.key_map)
            .values()
            .map(|(shortcut, target)| (*shortcut, target.clone()))
            .collect();
        sink.unregister_all()?;

        let registration = entries.as_deref().unwrap_or_default();
        let mut registered = HashMap::new();
        for (shortcut, target) in registration {
            if let Err(error) = sink.register(*shortcut) {
                let _ = sink.unregister_all();
                let mut restored = HashMap::new();
                for (old_shortcut, old_target) in &previous {
                    if let Err(restore_error) = sink.register(*old_shortcut) {
                        log::error!(
                            "Could not restore global hotkey '{old_shortcut}' after failed update: {restore_error}"
                        );
                        continue;
                    }
                    restored.insert(old_shortcut.id(), (*old_shortcut, old_target.clone()));
                }
                *lock(&self.key_map) = restored;
                let owner = match target {
                    HotkeyTarget::IngameOverlay => "In-Game Overlay",
                    HotkeyTarget::System(_) => "Global Hotkey",
                    HotkeyTarget::Preset { .. } => "Preset Shortcut",
                };
                return Err(AppError::Validation(format!(
                    "Could not register '{shortcut}' ({owner}): {error}. It may already be used by another app (e.g. NVIDIA, AMD, Discord) or system shortcut."
                )));
            }
            registered.insert(shortcut.id(), (*shortcut, target.clone()));
        }
        *lock(&self.key_map) = registered;

        log::info!("Registered {} global shortcuts", registration.len());

        Ok(())
    }

    /// Check if the manager is currently enabled and listening.
    pub fn is_enabled(&self) -> bool {
        !lock(&self.key_map).is_empty()
    }

    /// Look up which system action corresponds to a shortcut string.
    pub fn lookup_action(&self, shortcut: &str) -> Option<HotkeyAction> {
        match self.lookup_target(shortcut)? {
            HotkeyTarget::System(action) => Some(action),
            HotkeyTarget::Preset { .. } | HotkeyTarget::IngameOverlay => None,
        }
    }

    pub fn lookup_target(&self, shortcut: &str) -> Option<HotkeyTarget> {
        let shortcut = parse_os_shortcut(shortcut).ok()?;
        lock(&self.key_map)
            .get(&shortcut.id())
            .map(|(_, target)| target.clone())
    }

    /// Temporarily release one OS shortcut before replaying the same key into
    /// the game. Without this pause, the synthetic KeyViewer toggle would be
    /// intercepted by this manager again instead of reaching 3DMigoto.
    fn suspend_shortcut_with_sink(
        &self,
        _lifecycle: &MutexGuard<'_, ()>,
        sink: &mut impl ShortcutRegistrationSink,
        shortcut: &str,
    ) -> Result<(), AppError> {
        sink.unregister(parse_os_shortcut(shortcut)?)
    }

    pub(crate) fn replay_overlay_with_sink(
        &self,
        lifecycle: &MutexGuard<'_, ()>,
        sink: &mut impl ShortcutRegistrationSink,
        original: &AppSettings,
        current: impl Fn() -> AppSettings,
        replay: impl FnOnce(&AppSettings, &str) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        let settings = current();
        validate_overlay_replay_settings(original, &settings)?;
        let binding = &original.hotkeys.toggle_overlay;
        self.suspend_shortcut_with_sink(lifecycle, sink, binding)?;
        let replay_result = replay(&settings, binding);
        let current_settings = current();
        let restore_result = self.update_bindings_for_game_with_sink_and_overlay(
            lifecycle,
            sink,
            &current_settings.hotkeys,
            current_settings.active_game_id.as_deref(),
            Some(&current_settings.overlay),
        );
        match (replay_result, restore_result) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Err(replay), Err(restore)) => Err(AppError::Internal(format!(
                "Overlay replay failed ({replay}); hotkey restoration also failed ({restore})"
            ))),
        }
    }

    /// Try to acquire the action lock (debounce + switch_lock).
    pub fn try_acquire(&self) -> bool {
        lock(&self.state).try_acquire()
    }

    /// Release the action lock after an action completes.
    pub fn release(&self) {
        lock(&self.state).release();
    }

    pub(crate) fn try_acquire_ui_guard(&self) -> Option<UiActionGuard<'_>> {
        self.try_acquire()
            .then_some(UiActionGuard { manager: self })
    }

    fn arm_shortcut_release(&self, shortcut: &str) -> (Option<u32>, Arc<tokio::sync::Notify>) {
        let waiter = Arc::new(tokio::sync::Notify::new());
        let shortcut_id = parse_os_shortcut(shortcut).ok().map(|parsed| {
            let id = parsed.id();
            lock(&self.release_waiters).insert(id, Arc::clone(&waiter));
            id
        });
        (shortcut_id, waiter)
    }

    /// Called by the global-shortcut handler for a release event.
    pub fn on_shortcut_released(&self, shortcut: &str) {
        let Ok(shortcut) = parse_os_shortcut(shortcut) else {
            return;
        };
        if let Some(waiter) = lock(&self.release_waiters).remove(&shortcut.id()) {
            // `notify_one` keeps one permit if the task has not started
            // awaiting yet, avoiding a race with a fast key release.
            waiter.notify_one();
        }
    }

    async fn wait_for_shortcut_release(waiter: Arc<tokio::sync::Notify>) -> Result<(), AppError> {
        tokio::time::timeout(Duration::from_millis(1_000), waiter.notified())
            .await
            .map_err(|_| {
                AppError::Validation(
                    "NeedsManualReload: triggering shortcut was not released".to_string(),
                )
            })
    }

    /// Called by plugin event handler when a shortcut is pressed.
    pub fn on_shortcut_pressed(&self, app: &tauri::AppHandle, shortcut: &str) {
        if !self.is_enabled() {
            return;
        }

        let target = match self.lookup_target(shortcut) {
            Some(target) => target,
            None => return,
        };

        let Some(config_state) = app.try_state::<ConfigService>() else {
            log::warn!("Hotkey ignored: ConfigService is unavailable");
            return;
        };

        let settings = config_state.get_settings();
        let telemetry = crate::modules::system::api::telemetry::capture_background_telemetry(app);
        if !settings.hotkeys.enabled && !matches!(target, HotkeyTarget::IngameOverlay) {
            return;
        }

        let action = match target {
            HotkeyTarget::IngameOverlay => {
                if !settings.overlay.enabled {
                    return;
                }
                if let Err(err) =
                    crate::modules::automation::adapters::tauri::overlay_cmds::toggle_overlay_internal(app)
                {
                    log::warn!("In-game overlay shortcut toggle failed: {err}");
                    crate::modules::system::application::os_notice::send_background_notice(
                        app,
                        "EMMM Overlay",
                        &format!("Could not toggle overlay: {err}"),
                    );
                }
                return;
            }
            HotkeyTarget::Preset {
                game_id,
                collection_id,
            } => {
                if settings.active_game_id.as_deref() != Some(game_id.as_str()) {
                    return;
                }
                let context = match HotkeyGameContext::capture_for_game(&settings, &game_id) {
                    Ok(context) => context,
                    Err(error) => {
                        log::warn!("Preset shortcut ignored: {error}");
                        crate::modules::system::application::os_notice::send_background_notice(
                            app,
                            "EMMM Hotkey",
                            &format!("Preset shortcut ignored: {error}"),
                        );
                        return;
                    }
                };
                if !self.try_acquire() {
                    log::debug!("Preset shortcut dropped (debounce/lock)");
                    return;
                }

                let app_handle = app.clone();
                let notice_settings = settings.clone();
                let (shortcut_id, release_waiter) = self.arm_shortcut_release(shortcut);
                let action_guard = HotkeyActionGuard {
                    app: app_handle.clone(),
                    shortcut_id,
                    waiter: Arc::clone(&release_waiter),
                };
                tauri::async_runtime::spawn(async move {
                    let _action_guard = action_guard;
                    let result = match Self::wait_for_shortcut_release(release_waiter).await {
                        Ok(()) => {
                            execute_apply_preset_by_id(&app_handle, &collection_id, &context).await
                        }
                        Err(error) => Err(error),
                    };
                    publish_action_notice(&app_handle, &context, &notice_settings, &result).await;
                    match result {
                        Ok(outcome) => {
                            log::info!(
                                "Preset shortcut '{}' → {}",
                                collection_id,
                                outcome.log_summary
                            )
                        }
                        Err(error) => {
                            crate::modules::system::api::telemetry::record_background_failure(
                                &telemetry, &error,
                            )
                            .await;
                            log::error!("Preset shortcut '{collection_id}' failed: {error}");
                        }
                    }
                });
                return;
            }
            HotkeyTarget::System(action) => action,
        };

        // Safe Mode and presets mutate the selected game's workspace globally.
        // Overlay toggling replays input, so only that action requires game focus.
        if action == HotkeyAction::ToggleOverlay && !focus::is_active_game_focused(&settings) {
            return;
        }
        if let Some(direction) = preset_cycle_direction(action) {
            let context = match HotkeyGameContext::capture(&settings) {
                Ok(context) => context,
                Err(error) => {
                    log::warn!("Preset cycle hotkey ignored: {error}");
                    return;
                }
            };
            if !self.try_acquire() {
                log::debug!("Hotkey {:?} dropped (debounce/lock)", action);
                return;
            }

            let app_handle = app.clone();
            let notice_settings = settings.clone();
            let (shortcut_id, release_waiter) = self.arm_shortcut_release(shortcut);
            let action_guard = HotkeyActionGuard {
                app: app_handle.clone(),
                shortcut_id,
                waiter: Arc::clone(&release_waiter),
            };
            tauri::async_runtime::spawn(async move {
                let _action_guard = action_guard;
                let result = match Self::wait_for_shortcut_release(release_waiter).await {
                    Ok(()) => execute_cycle_preset(&app_handle, direction, &context).await,
                    Err(error) => Err(error),
                };
                publish_action_notice(&app_handle, &context, &notice_settings, &result).await;
                match result {
                    Ok(outcome) => log::info!("Hotkey {:?} → {}", action, outcome.log_summary),
                    Err(error) => {
                        crate::modules::system::api::telemetry::record_background_failure(
                            &telemetry, &error,
                        )
                        .await;
                        log::error!("Preset cycle hotkey {:?} failed: {error}", action);
                    }
                }
            });

            return;
        }

        if action == HotkeyAction::ToggleSafeMode {
            let context = match HotkeyGameContext::capture(&settings) {
                Ok(context) => context,
                Err(error) => {
                    log::warn!("Safe Mode hotkey ignored: {error}");
                    return;
                }
            };
            if !self.try_acquire() {
                log::debug!("Hotkey {:?} dropped (debounce/lock)", action);
                return;
            }

            let app_handle = app.clone();
            let notice_settings = settings.clone();
            let (shortcut_id, release_waiter) = self.arm_shortcut_release(shortcut);
            let action_guard = HotkeyActionGuard {
                app: app_handle.clone(),
                shortcut_id,
                waiter: Arc::clone(&release_waiter),
            };
            tauri::async_runtime::spawn(async move {
                let _action_guard = action_guard;
                let result = match Self::wait_for_shortcut_release(release_waiter).await {
                    Ok(()) => {
                        super::safe_mode::execute_toggle_safe_mode(&app_handle, &context).await
                    }
                    Err(error) => Err(error),
                };
                publish_action_notice(&app_handle, &context, &notice_settings, &result).await;
                match result {
                    Ok(outcome) => log::info!("Hotkey {:?} → {}", action, outcome.log_summary),
                    Err(error) => {
                        crate::modules::system::api::telemetry::record_background_failure(
                            &telemetry, &error,
                        )
                        .await;
                        log::error!("Safe Mode hotkey failed: {error}");
                    }
                }
            });
            return;
        }

        if action == HotkeyAction::ToggleOverlay {
            if !self.try_acquire() {
                log::debug!("Hotkey {:?} dropped (debounce/lock)", action);
                return;
            }

            let app_handle = app.clone();
            let (shortcut_id, release_waiter) = self.arm_shortcut_release(shortcut);
            let action_guard = HotkeyActionGuard {
                app: app_handle.clone(),
                shortcut_id,
                waiter: Arc::clone(&release_waiter),
            };
            let binding =
                get_key_string(&settings.hotkeys, HotkeyAction::ToggleOverlay).to_string();
            tauri::async_runtime::spawn(async move {
                let _action_guard = action_guard;
                let released = async {
                    Self::wait_for_shortcut_release(release_waiter).await?;
                    super::reload::wait_for_input_release(&binding).await
                }
                .await;
                let result = match released {
                    Ok(()) => {
                        let suspend_result = match app_handle.try_state::<HotkeyManager>() {
                            Some(hotkey_manager) => {
                                let lifecycle = hotkey_manager.inner().registration_lifecycle();
                                let mut sink = TauriShortcutRegistrationSink::new(&app_handle);
                                match app_handle.try_state::<ConfigService>() {
                                    Some(config_state) => {
                                        hotkey_manager.inner().replay_overlay_with_sink(
                                            &lifecycle,
                                            &mut sink,
                                            &settings,
                                            || config_state.get_settings(),
                                            super::reload::trigger_binding_while_focused,
                                        )
                                    }
                                    None => Err(AppError::Internal(
                                        "ConfigService is unavailable".into(),
                                    )),
                                }
                            }
                            None => Err(AppError::Internal(
                                "HotkeyManager is unavailable".to_string(),
                            )),
                        };
                        suspend_result
                    }
                    Err(error) => Err(error),
                };
                match result {
                    Ok(()) => log::info!("Hotkey {:?} replayed to the active game", action),
                    Err(error) => {
                        crate::modules::system::api::telemetry::record_background_failure(
                            &telemetry, &error,
                        )
                        .await;
                        log::error!("Overlay hotkey failed: {error}");
                    }
                }
            });
        }
    }
}

pub(crate) struct UiActionGuard<'a> {
    manager: &'a HotkeyManager,
}

impl Drop for UiActionGuard<'_> {
    fn drop(&mut self) {
        self.manager.release();
    }
}
