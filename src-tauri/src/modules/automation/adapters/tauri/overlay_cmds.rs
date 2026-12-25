use std::sync::atomic::{AtomicBool, Ordering};

use crate::modules::automation::application::gamepad::{
    GamepadConfig, GamepadRuntimeState, OverlayConfig, OverlayLayoutMode,
};
use crate::modules::automation::application::hotkeys::manager::{
    HotkeyManager, ShortcutRegistrationSink, TauriShortcutRegistrationSink,
};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::file_utils::is_reparse_or_symlink as is_symlink_or_reparse;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use tauri::{
    Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindowBuilder,
};

pub const OVERLAY_WINDOW_LABEL: &str = "ingame-overlay";

static OVERLAY_PICKER_MODE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct OverlayGameSummaryDto {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct OverlayShownPayload {
    pub picker_mode: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct OverlayBootstrapDto {
    #[specta(type = f64)]
    pub revision: u64,
    pub active_game_id: Option<String>,
    pub active_game_name: Option<String>,
    pub safe_mode_active: bool,
    pub language: String,
    pub theme: String,
    pub overlay: OverlayConfig,
    pub gamepad: GamepadConfig,
    pub games: Vec<OverlayGameSummaryDto>,
    pub picker_mode: bool,
}

fn build_bootstrap_dto(
    settings: crate::modules::settings::api::config::AppSettings,
) -> OverlayBootstrapDto {
    let active_game = settings.active_game();
    let safe_mode_active =
        active_game.is_some_and(|g| settings.safety.runtime_safe_mode_for(&g.id));
    let active_game_id = active_game.map(|g| g.id.clone());
    let active_game_name = active_game.map(|g| g.name.clone());
    let games = settings
        .games
        .into_iter()
        .map(|g| OverlayGameSummaryDto {
            id: g.id,
            name: g.name,
        })
        .collect();
    OverlayBootstrapDto {
        revision: settings.revision,
        active_game_id,
        active_game_name,
        safe_mode_active,
        language: settings.language,
        theme: settings.theme,
        overlay: settings.overlay,
        gamepad: settings.gamepad,
        games,
        picker_mode: OVERLAY_PICKER_MODE.load(Ordering::Acquire),
    }
}

const MIN_OVERLAY_LOGICAL_WIDTH: f64 = 560.0;
const MIN_OVERLAY_LOGICAL_HEIGHT: f64 = 380.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MonitorWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Monitor DPI scale factor multiplied by 1000 (e.g. `1500` for `1.5x`).
    pub scale_factor_milli: u32,
}

impl MonitorWorkArea {
    fn from_tauri(monitor: &tauri::Monitor) -> Self {
        let work = monitor.work_area();
        let scale_factor_milli = (monitor.scale_factor().max(0.5) * 1000.0).round() as u32;
        Self {
            x: work.position.x,
            y: work.position.y,
            width: work.size.width,
            height: work.size.height,
            scale_factor_milli,
        }
    }

    pub(crate) fn contains_point(self, px: i32, py: i32) -> bool {
        let right = self.x.saturating_add(self.width as i32);
        let bottom = self.y.saturating_add(self.height as i32);
        px >= self.x && px < right && py >= self.y && py < bottom
    }

    fn center_point(self) -> (i32, i32) {
        (
            self.x.saturating_add((self.width / 2) as i32),
            self.y.saturating_add((self.height / 2) as i32),
        )
    }
}

pub(crate) fn select_target_monitor(
    available: &[MonitorWorkArea],
    primary: Option<MonitorWorkArea>,
    foreground_work: Option<MonitorWorkArea>,
    saved_pos: Option<(i32, i32)>,
) -> Option<MonitorWorkArea> {
    if let Some(fg) = foreground_work {
        let (cx, cy) = fg.center_point();
        if let Some(matched) = available.iter().copied().find(|m| m.contains_point(cx, cy)) {
            return Some(matched);
        }
        return Some(fg);
    }

    if let Some((sx, sy)) = saved_pos {
        if let Some(matched) = available.iter().copied().find(|m| m.contains_point(sx, sy)) {
            return Some(matched);
        }
    }

    primary.or_else(|| available.first().copied())
}

pub(crate) fn clamp_overlay_to_work_area(
    requested_w: u32,
    requested_h: u32,
    saved_pos: Option<(i32, i32)>,
    area: MonitorWorkArea,
) -> (u32, u32, (i32, i32)) {
    let scale = (area.scale_factor_milli.max(500) as f64) / 1000.0;
    let max_w = area.width.max(1);
    let max_h = area.height.max(1);
    let min_w = ((MIN_OVERLAY_LOGICAL_WIDTH * scale).round() as u32).min(max_w);
    let min_h = ((MIN_OVERLAY_LOGICAL_HEIGHT * scale).round() as u32).min(max_h);
    let w = requested_w.clamp(min_w, max_w);
    let h = requested_h.clamp(min_h, max_h);

    let max_x = area.x.saturating_add(max_w.saturating_sub(w) as i32);
    let max_y = area.y.saturating_add(max_h.saturating_sub(h) as i32);
    let pos = match saved_pos {
        Some((sx, sy)) if area.contains_point(sx, sy) => (
            sx.clamp(area.x, max_x.max(area.x)),
            sy.clamp(area.y, max_y.max(area.y)),
        ),
        _ => (
            area.x.saturating_add((max_w.saturating_sub(w) / 2) as i32),
            area.y.saturating_add((max_h.saturating_sub(h) / 2) as i32),
        ),
    };
    (w, h, pos)
}

#[cfg(target_os = "windows")]
fn foreground_external_work_area() -> Option<MonitorWorkArea> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() || IsIconic(hwnd) != 0 {
            return None;
        }
        let mut pid = 0_u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        // Only follow external foreground windows (e.g. a game on monitor #2),
        // not EMMM itself when the user clicks "Open Overlay" in Settings.
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() {
            return None;
        }
        let empty = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: empty,
            rcWork: empty,
            dwFlags: 0,
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        let width = info.rcWork.right.saturating_sub(info.rcWork.left).max(1) as u32;
        let height = info.rcWork.bottom.saturating_sub(info.rcWork.top).max(1) as u32;
        Some(MonitorWorkArea {
            x: info.rcWork.left,
            y: info.rcWork.top,
            width,
            height,
            scale_factor_milli: 1000,
        })
    }
}

#[cfg(not(target_os = "windows"))]
fn foreground_external_work_area() -> Option<MonitorWorkArea> {
    None
}

fn resolve_overlay_bounds(
    app: &tauri::AppHandle,
    cfg: &OverlayConfig,
    follow_foreground: bool,
) -> (u32, u32, Option<(i32, i32)>) {
    let available: Vec<MonitorWorkArea> = app
        .available_monitors()
        .map(|list| list.iter().map(MonitorWorkArea::from_tauri).collect())
        .unwrap_or_default();
    let primary = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| MonitorWorkArea::from_tauri(&m));
    let foreground = if follow_foreground {
        foreground_external_work_area()
    } else {
        None
    };
    let saved_pos = cfg.x.zip(cfg.y);

    if let Some(area) = select_target_monitor(&available, primary, foreground, saved_pos) {
        let (w, h, pos) = clamp_overlay_to_work_area(cfg.width, cfg.height, saved_pos, area);
        return (w, h, Some(pos));
    }

    (
        cfg.width.clamp(560, 3840),
        cfg.height.clamp(380, 2160),
        saved_pos,
    )
}

pub fn toggle_overlay_internal(app: &tauri::AppHandle) -> Result<bool, AppError> {
    toggle_overlay_internal_with_picker(app, true)
}

/// Explicit tray menu toggle: skips foreground outside-game picker detection
/// because clicking the system tray places `explorer.exe`/`Shell_TrayWnd` in
/// the foreground instead of the game window.
pub fn toggle_overlay_from_tray(app: &tauri::AppHandle) -> Result<bool, AppError> {
    toggle_overlay_internal_with_picker(app, false)
}

fn toggle_overlay_internal_with_picker(
    app: &tauri::AppHandle,
    allow_outside_game_picker: bool,
) -> Result<bool, AppError> {
    if let Some(config) = app.try_state::<ConfigService>() {
        if !config.get_settings().overlay.enabled {
            return Err(AppError::Validation(
                "In-game overlay is disabled. Enable it in Settings → Hotkeys first.".into(),
            ));
        }
    }

    let predicted_visible = !app
        .get_webview_window(OVERLAY_WINDOW_LABEL)
        .and_then(|win| win.is_visible().ok())
        .unwrap_or(false);

    let app_handle = app.clone();
    app.run_on_main_thread(move || {
        if let Err(err) = toggle_overlay_on_main_thread(&app_handle, allow_outside_game_picker) {
            log::warn!("overlay: toggle on main thread failed: {err}");
        }
    })
    .map_err(|err| AppError::Internal(format!("Failed to schedule overlay toggle: {err}")))?;

    Ok(predicted_visible)
}

fn toggle_overlay_on_main_thread(
    app: &tauri::AppHandle,
    allow_outside_game_picker: bool,
) -> Result<bool, AppError> {
    let overlay_cfg = app
        .try_state::<ConfigService>()
        .map(|s| s.get_settings().overlay.clone())
        .unwrap_or_default();

    if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
        let visible = win.is_visible().unwrap_or(false);
        if visible {
            OVERLAY_PICKER_MODE.store(false, Ordering::Release);
            if let Err(err) = win.hide() {
                log::warn!("overlay: failed to hide window: {err}");
            }
            if let Err(err) = win.emit("overlay:hidden", ()) {
                log::debug!("overlay: failed to emit overlay:hidden: {err}");
            }
            return Ok(false);
        }
        let picker_mode = sync_active_game_for_overlay_show(app, allow_outside_game_picker);
        let overlay_cfg = app
            .try_state::<ConfigService>()
            .map(|s| s.get_settings().overlay.clone())
            .unwrap_or(overlay_cfg);
        let (w, h, pos) = resolve_overlay_bounds(app, &overlay_cfg, true);
        if let Some(gamepad) = app.try_state::<GamepadRuntimeState>() {
            gamepad.suppress_after_overlay_show();
        }
        if let Err(err) = win.set_size(PhysicalSize::new(w, h)) {
            log::warn!("overlay: failed to resize window: {err}");
        }
        if let Some((x, y)) = pos {
            if let Err(err) = win.set_position(PhysicalPosition::new(x, y)) {
                log::warn!("overlay: failed to position window: {err}");
            }
        }
        if let Err(err) = win.show() {
            log::warn!("overlay: failed to show window: {err}");
        }
        if let Err(err) = win.set_always_on_top(true) {
            log::debug!("overlay: failed to set always-on-top: {err}");
        }
        if let Err(err) = win.set_focus() {
            log::debug!("overlay: failed to focus window: {err}");
        }
        if let Err(err) = win.emit("overlay:shown", OverlayShownPayload { picker_mode }) {
            log::debug!("overlay: failed to emit overlay:shown: {err}");
        }
        return Ok(true);
    }

    let picker_mode = sync_active_game_for_overlay_show(app, allow_outside_game_picker);
    let overlay_cfg = app
        .try_state::<ConfigService>()
        .map(|s| s.get_settings().overlay.clone())
        .unwrap_or(overlay_cfg);
    let (w, h, pos) = resolve_overlay_bounds(app, &overlay_cfg, true);

    if let Some(gamepad) = app.try_state::<GamepadRuntimeState>() {
        gamepad.suppress_after_overlay_show();
    }

    let builder = WebviewWindowBuilder::new(
        app,
        OVERLAY_WINDOW_LABEL,
        WebviewUrl::App("index.html?window=ingame-overlay".into()),
    )
    .title("EMMM In-Game Overlay")
    .min_inner_size(MIN_OVERLAY_LOGICAL_WIDTH, MIN_OVERLAY_LOGICAL_HEIGHT)
    .always_on_top(true)
    .decorations(false)
    .skip_taskbar(true)
    .resizable(true)
    .focused(true)
    .visible(false);

    let win = builder
        .build()
        .map_err(|err| AppError::Internal(format!("Failed to create overlay window: {err}")))?;
    if let Err(err) = win.set_size(PhysicalSize::new(w, h)) {
        log::warn!("overlay: failed to resize new window: {err}");
    }
    if let Some((x, y)) = pos {
        if let Err(err) = win.set_position(PhysicalPosition::new(x, y)) {
            log::warn!("overlay: failed to position new window: {err}");
        }
    } else if let Err(err) = win.center() {
        log::debug!("overlay: failed to center new window: {err}");
    }
    if let Err(err) = win.show() {
        log::warn!("overlay: failed to show new window: {err}");
    }
    if let Err(err) = win.set_focus() {
        log::debug!("overlay: failed to focus new window: {err}");
    }
    if let Err(err) = win.emit("overlay:shown", OverlayShownPayload { picker_mode }) {
        log::debug!("overlay: failed to emit overlay:shown: {err}");
    }
    Ok(true)
}

/// Checks the foreground window process when showing the overlay:
/// - If a configured game is focused and `auto_switch_game` is enabled, switches
///   `active_game_id` to that game.
/// - Otherwise, enables compact picker mode when `fallback_picker_outside_game`
///   is enabled and at least one game is configured.
fn sync_active_game_for_overlay_show(
    app: &tauri::AppHandle,
    allow_outside_game_picker: bool,
) -> bool {
    let Some(config) = app.try_state::<ConfigService>() else {
        OVERLAY_PICKER_MODE.store(false, Ordering::Release);
        return false;
    };
    let mut settings = config.get_settings();
    let matched_game_id = crate::modules::system::api::foreground_game_id(
        settings
            .games
            .iter()
            .map(|g| (g.id.as_str(), g.game_exe.as_deref())),
    );

    let picker_mode = if let Some(game_id) = matched_game_id {
        if settings.overlay.auto_switch_game
            && settings.active_game_id.as_deref() != Some(game_id.as_str())
        {
            settings.active_game_id = Some(game_id);
            match config.save_settings(settings) {
                Ok(_) => {
                    if let Err(err) = app.emit("overlay:config-changed", ()) {
                        log::debug!(
                            "overlay: failed to emit config-changed after auto-switch: {err}"
                        );
                    }
                }
                Err(err) => {
                    log::warn!("overlay: failed to persist auto-switched game: {err}");
                }
            }
        }
        false
    } else {
        allow_outside_game_picker
            && settings.overlay.fallback_picker_outside_game
            && !settings.games.is_empty()
    };

    OVERLAY_PICKER_MODE.store(picker_mode, Ordering::Release);
    picker_mode
}

pub fn reset_overlay_position_internal(app: &tauri::AppHandle) -> Result<(), AppError> {
    if let Some(config) = app.try_state::<ConfigService>() {
        let mut settings = config.get_settings();
        settings.overlay.x = None;
        settings.overlay.y = None;
        config.save_settings(settings)?;
    }

    if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
        if let Err(err) = win.center() {
            log::warn!("overlay: failed to center window on reset: {err}");
        }
    }
    if let Err(err) = app.emit("overlay:config-changed", ()) {
        log::debug!("overlay: failed to emit config-changed after reset: {err}");
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn reset_overlay_position(app: tauri::AppHandle) -> Result<(), AppError> {
    reset_overlay_position_internal(&app)
}

#[tauri::command]
#[specta::specta]
pub fn set_overlay_layout_mode(
    app: tauri::AppHandle,
    mode: OverlayLayoutMode,
    config_state: State<'_, ConfigService>,
) -> Result<OverlayBootstrapDto, AppError> {
    let mut settings = config_state.get_settings();
    settings.overlay.layout_mode = mode;
    let saved = config_state.save_settings(settings)?;
    if let Err(err) = app.emit("overlay:config-changed", ()) {
        log::debug!("overlay: failed to emit config-changed after layout change: {err}");
    }
    Ok(build_bootstrap_dto(saved))
}

#[tauri::command]
#[specta::specta]
pub fn select_overlay_game(
    app: tauri::AppHandle,
    game_id: String,
    config_state: State<'_, ConfigService>,
) -> Result<OverlayBootstrapDto, AppError> {
    let mut settings = config_state.get_settings();
    if !settings.games.iter().any(|g| g.id == game_id) {
        return Err(AppError::Validation(format!(
            "Game '{game_id}' was not found."
        )));
    }
    settings.active_game_id = Some(game_id);
    let saved = config_state.save_settings(settings)?;
    OVERLAY_PICKER_MODE.store(false, Ordering::Release);
    if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
        if let Err(err) = win.emit("overlay:shown", OverlayShownPayload { picker_mode: false }) {
            log::debug!("overlay: failed to emit overlay:shown after game select: {err}");
        }
    }
    Ok(build_bootstrap_dto(saved))
}

#[tauri::command]
#[specta::specta]
pub fn focus_main_window_from_overlay(app: tauri::AppHandle) -> Result<(), AppError> {
    OVERLAY_PICKER_MODE.store(false, Ordering::Release);
    if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
        if let Err(err) = win.hide() {
            log::warn!("overlay: failed to hide window: {err}");
        }
        if let Err(err) = win.emit("overlay:hidden", ()) {
            log::debug!("overlay: failed to emit overlay:hidden: {err}");
        }
    }
    crate::modules::system::application::tray::restore_main_window(&app);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn toggle_ingame_overlay(app: tauri::AppHandle) -> Result<bool, AppError> {
    toggle_overlay_internal(&app)
}

#[tauri::command]
#[specta::specta]
pub fn hide_ingame_overlay(app: tauri::AppHandle) -> Result<(), AppError> {
    OVERLAY_PICKER_MODE.store(false, Ordering::Release);
    let app_handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window(OVERLAY_WINDOW_LABEL) {
            if let Err(err) = win.hide() {
                log::warn!("overlay: failed to hide window: {err}");
            }
            if let Err(err) = win.emit("overlay:hidden", ()) {
                log::debug!("overlay: failed to emit overlay:hidden: {err}");
            }
        }
    })
    .map_err(|err| AppError::Internal(format!("Failed to schedule overlay hide: {err}")))?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn save_overlay_bounds(
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    config_state: State<'_, ConfigService>,
) -> Result<(), AppError> {
    let mut settings = config_state.get_settings();
    settings.overlay.width = width.clamp(560, 3840);
    settings.overlay.height = height.clamp(380, 2160);
    settings.overlay.x = Some(x);
    settings.overlay.y = Some(y);
    config_state.save_settings(settings)?;
    Ok(())
}

pub(crate) fn commit_overlay_gamepad_config_with_sink(
    expected_revision: f64,
    overlay: OverlayConfig,
    gamepad: GamepadConfig,
    config_state: &ConfigService,
    hotkey_manager: Option<&HotkeyManager>,
    sink: Option<&mut impl ShortcutRegistrationSink>,
) -> Result<crate::modules::settings::api::config::AppSettings, AppError> {
    let mut settings = config_state.get_settings();
    if !expected_revision.is_finite() || expected_revision < 0.0 || expected_revision.fract() != 0.0
    {
        return Err(AppError::Validation("Invalid settings revision.".into()));
    }
    if (expected_revision as u64) != settings.revision {
        return Err(AppError::Validation(
            "Settings changed elsewhere; reload Settings and try saving again.".into(),
        ));
    }
    let next_overlay = overlay.clamped();
    let next_gamepad = gamepad.clamped();

    if let (Some(manager), Some(reg_sink)) = (hotkey_manager, sink) {
        let lifecycle = manager.registration_lifecycle();
        manager.update_bindings_for_game_with_sink_and_overlay(
            &lifecycle,
            reg_sink,
            &settings.hotkeys,
            settings.active_game_id.as_deref(),
            Some(&next_overlay),
        )?;
        settings.overlay = next_overlay;
        settings.gamepad = next_gamepad;
        match config_state.save_settings(settings) {
            Ok(saved) => return Ok(saved),
            Err(save_err) => {
                let latest = config_state.get_settings();
                if let Err(restore_err) = manager.update_bindings_for_game_with_sink_and_overlay(
                    &lifecycle,
                    reg_sink,
                    &latest.hotkeys,
                    latest.active_game_id.as_deref(),
                    Some(&latest.overlay),
                ) {
                    log::error!(
                        "Overlay settings were not persisted and previous OS registrations could not be restored: {restore_err}"
                    );
                    return Err(AppError::Internal(format!(
                        "Overlay settings were not persisted ({save_err}); restoring previous OS registrations also failed ({restore_err}). Refresh settings and retry registration."
                    )));
                }
                return Err(save_err);
            }
        }
    }

    settings.overlay = next_overlay;
    settings.gamepad = next_gamepad;
    config_state.save_settings(settings)
}

#[tauri::command]
#[specta::specta]
pub fn save_overlay_gamepad_config(
    app: tauri::AppHandle,
    expected_revision: f64,
    overlay: OverlayConfig,
    gamepad: GamepadConfig,
    config_state: State<'_, ConfigService>,
) -> Result<OverlayBootstrapDto, AppError> {
    let saved = if let Some(manager) = app.try_state::<HotkeyManager>() {
        let mut sink = TauriShortcutRegistrationSink::new(&app);
        commit_overlay_gamepad_config_with_sink(
            expected_revision,
            overlay,
            gamepad,
            config_state.inner(),
            Some(manager.inner()),
            Some(&mut sink),
        )?
    } else {
        commit_overlay_gamepad_config_with_sink(
            expected_revision,
            overlay,
            gamepad,
            config_state.inner(),
            None,
            None::<&mut TauriShortcutRegistrationSink<'_>>,
        )?
    };

    if let Err(err) = app.emit("overlay:config-changed", ()) {
        log::debug!("overlay: failed to emit config-changed: {err}");
    }
    if !saved.overlay.enabled {
        if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
            if let Err(err) = win.hide() {
                log::warn!("overlay: failed to hide window: {err}");
            }
        }
    }

    Ok(build_bootstrap_dto(saved))
}

#[tauri::command]
#[specta::specta]
pub fn get_overlay_state(
    config_state: State<'_, ConfigService>,
) -> Result<OverlayBootstrapDto, AppError> {
    Ok(build_bootstrap_dto(config_state.get_settings()))
}

/// Press a validated mod hotkey binding remotely from the in-game overlay
/// (verifies it matches a harvested enabled mod keybind and enforces the shared
/// 500ms anti-spam cooldown window).
#[tauri::command]
#[specta::specta]
pub async fn overlay_press_mod_hotkey(
    binding: String,
    pool: State<'_, sqlx::SqlitePool>,
    config_state: State<'_, ConfigService>,
) -> Result<(), AppError> {
    use crate::modules::automation::application::hotkeys::canonicalize_3dmigoto_binding;

    let settings = config_state.get_settings();
    let active_game_id = settings
        .active_game_id
        .as_deref()
        .ok_or_else(|| AppError::Validation("No active game configured".to_string()))?;
    let requested = canonicalize_3dmigoto_binding(&binding);
    if requested.trim().is_empty() {
        return Err(AppError::Validation(format!(
            "Invalid hotkey binding: '{binding}'"
        )));
    }
    let keybinds = collect_overlay_keybinds(pool.inner(), &settings, active_game_id).await?;
    let is_harvested = keybinds.objects.iter().any(|obj| {
        obj.entries.iter().any(|entry| {
            entry
                .key
                .as_deref()
                .is_some_and(|k| canonicalize_3dmigoto_binding(k) == requested)
                || entry
                    .back
                    .as_deref()
                    .is_some_and(|b| canonicalize_3dmigoto_binding(b) == requested)
        })
    });
    if !is_harvested {
        return Err(AppError::Security(
            "Requested hotkey does not match any enabled mod keybind for the active game."
                .to_string(),
        ));
    }
    crate::modules::automation::application::hotkeys::reload::trigger_harvested_mod_hotkey_binding(
        &settings,
        active_game_id,
        &binding,
    )
}

/// Read up to 16 KiB of README.md / README.txt inside a validated mod folder for overlay/preview info.
#[tauri::command]
#[specta::specta]
pub fn read_mod_readme_snippet(
    game_id: String,
    folder_path: String,
    config_state: State<'_, ConfigService>,
) -> Result<Option<String>, AppError> {
    use std::io::Read;
    const MAX_README_BYTES: u64 = 16 * 1024;
    let mod_root =
        crate::platform::fs::guard::validate_path(&config_state, &game_id, &folder_path)?;
    let Ok(canonical_root) = mod_root.as_ref().canonicalize() else {
        return Ok(None);
    };
    let Ok(entries) = std::fs::read_dir(&canonical_root) else {
        return Ok(None);
    };
    let mut candidate: Option<std::path::PathBuf> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let is_regular_non_symlink = entry
            .file_type()
            .is_ok_and(|ft| ft.is_file() && !ft.is_symlink());
        if (name == "readme.md" || name == "readme.txt") && is_regular_non_symlink {
            candidate = Some(entry.path());
            if name == "readme.md" {
                break;
            }
        }
    }
    let Some(path) = candidate else {
        return Ok(None);
    };
    let meta = std::fs::symlink_metadata(&path)?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return Err(AppError::Security(
            "README path must be a regular, non-symlink file".to_string(),
        ));
    }
    let canonical_path = path.canonicalize()?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err(AppError::Security(
            "README path escapes mod directory".to_string(),
        ));
    }
    let file = std::fs::File::open(&canonical_path)?;
    let mut buf = Vec::new();
    file.take(MAX_README_BYTES).read_to_end(&mut buf)?;
    let (decoded, _, _) = crate::modules::library::api::ini::encoding::decode_ini_bytes(&buf);
    Ok(Some(decoded))
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub struct OverlayKeybindEntryDto {
    pub mod_name: String,
    pub mod_folder_path: String,
    pub section_name: String,
    pub control_label: String,
    pub key: Option<String>,
    pub back: Option<String>,
    pub binding_type: Option<String>,
    pub cycle_summary: Option<String>,
    pub is_conflict: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub struct OverlayObjectKeybindsDto {
    pub object_name: String,
    pub object_folder_path: String,
    pub conflict_count: u32,
    pub entries: Vec<OverlayKeybindEntryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub struct OverlayKeybindsDto {
    pub safe_mode_active: bool,
    pub objects: Vec<OverlayObjectKeybindsDto>,
}

struct OverlayEnabledModRow {
    object_name: String,
    object_folder_path: String,
    mod_name: String,
    mod_folder_path: String,
}

pub(crate) async fn collect_overlay_keybinds(
    pool: &sqlx::SqlitePool,
    settings: &crate::modules::settings::api::config::AppSettings,
    game_id: &str,
) -> Result<OverlayKeybindsDto, AppError> {
    let game = settings
        .games
        .iter()
        .find(|g| g.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} was not found")))?;
    let mods_root = game.mod_path.clone();
    let safe_mode_active = settings.safety.runtime_safe_mode_for(game_id);

    let rows =
        crate::modules::automation::adapters::sqlite::overlay::list_enabled_overlay_mod_rows(
            pool, game_id,
        )
        .await?;

    let enabled_mods: Vec<OverlayEnabledModRow> = rows
        .into_iter()
        .filter_map(|row| {
            let mod_folder_path = row.folder_path;
            if !crate::modules::workspace::api::is_effectively_enabled_path(&mod_folder_path) {
                return None;
            }
            if safe_mode_active && (row.is_safe == 0 || row.safety_source == "unknown") {
                return None;
            }
            let fallback_obj = mod_folder_path
                .split(['/', '\\'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("Unassigned")
                .to_string();
            let raw_object_name = row.object_name;
            let raw_object_path = row.object_folder_path;
            let object_name = if raw_object_name.trim().is_empty() {
                fallback_obj.clone()
            } else {
                raw_object_name
            };
            let object_folder_path = if raw_object_path.trim().is_empty() {
                fallback_obj
            } else {
                raw_object_path
            };
            let raw_mod_name = row.actual_name;
            let mod_name = if raw_mod_name.trim().is_empty() {
                std::path::Path::new(&mod_folder_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&mod_folder_path)
                    .to_string()
            } else {
                raw_mod_name
            };
            Some(OverlayEnabledModRow {
                object_name,
                object_folder_path,
                mod_name,
                mod_folder_path,
            })
        })
        .collect();

    let objects = tokio::task::spawn_blocking(move || -> Vec<OverlayObjectKeybindsDto> {
        use crate::modules::automation::application::hotkeys::canonicalize_3dmigoto_binding;
        use crate::modules::automation::application::keyviewer::{
            generator::{detect_source_binding_conflicts, SourceKeyBinding},
            harvester::{harvest_mod, HarvestCapabilities},
        };
        use crate::modules::library::api::ini::cycles::resolve_ini_control_label;
        use std::collections::{BTreeMap, HashSet};

        type GroupedHarvestEntry = (
            OverlayEnabledModRow,
            std::sync::Arc<
                crate::modules::automation::application::keyviewer::harvester::ModHarvest,
            >,
        );
        let capabilities = HarvestCapabilities::default();
        let mut grouped: BTreeMap<String, (String, Vec<GroupedHarvestEntry>)> = BTreeMap::new();

        for row in enabled_mods {
            if crate::platform::fs::guard::validate_relative_path(&row.mod_folder_path).is_err() {
                log::warn!(
                    "overlay: skipping unsafe mod folder path '{}'",
                    row.mod_folder_path
                );
                continue;
            }
            let mod_abs = mods_root.join(&row.mod_folder_path);
            let Ok(harvest) = harvest_mod(&mod_abs, &capabilities) else {
                continue;
            };
            if harvest.keybinds.is_empty() {
                continue;
            }
            let key = row.object_folder_path.clone();
            let object_name = row.object_name.clone();
            grouped
                .entry(key)
                .or_insert_with(|| (object_name, Vec::new()))
                .1
                .push((row, harvest));
        }

        grouped
            .into_iter()
            .filter_map(|(object_folder_path, (object_name, items))| {
                let sources: Vec<SourceKeyBinding> = items
                    .iter()
                    .map(|(row, harvest)| SourceKeyBinding {
                        mod_name: row.mod_name.clone(),
                        keybinds: harvest.keybinds.clone(),
                        cycle_summaries: harvest.cycle_summaries.clone(),
                        control_labels: harvest.control_labels.clone(),
                        has_lock_guard: harvest.has_lock_guard,
                        has_builtin_hud: harvest.has_builtin_hud,
                        help_key: harvest.help_key.clone(),
                    })
                    .collect();
                let conflicts = detect_source_binding_conflicts(&sources);
                let conflicting_canonicals: HashSet<String> =
                    conflicts.iter().map(|c| c.canonical_key.clone()).collect();

                let mut entries = Vec::new();
                for (row, harvest) in items {
                    for binding in &harvest.keybinds {
                        let key = binding
                            .key
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        let back = binding
                            .back
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        if key.is_none() && back.is_none() {
                            continue;
                        }
                        let is_conflict = key
                            .as_deref()
                            .map(canonicalize_3dmigoto_binding)
                            .is_some_and(|c| conflicting_canonicals.contains(&c))
                            || back
                                .as_deref()
                                .map(canonicalize_3dmigoto_binding)
                                .is_some_and(|c| conflicting_canonicals.contains(&c));
                        let section_key = binding.section_name.trim().to_ascii_lowercase();
                        let cycle_summary = harvest.cycle_summaries.get(&section_key).cloned();
                        let inferred_label =
                            harvest.control_labels.get(&section_key).map(String::as_str);
                        entries.push(OverlayKeybindEntryDto {
                            mod_name: row.mod_name.clone(),
                            mod_folder_path: row.mod_folder_path.clone(),
                            section_name: binding.section_name.clone(),
                            control_label: resolve_ini_control_label(
                                &binding.section_name,
                                inferred_label,
                            ),
                            key,
                            back,
                            binding_type: binding.binding_type.clone(),
                            cycle_summary,
                            is_conflict,
                        });
                    }
                }
                if entries.is_empty() {
                    return None;
                }
                Some(OverlayObjectKeybindsDto {
                    object_name,
                    object_folder_path,
                    conflict_count: conflicts.len() as u32,
                    entries,
                })
            })
            .collect()
    })
    .await
    .map_err(|err| AppError::Internal(format!("Overlay keybind worker failed: {err}")))?;

    Ok(OverlayKeybindsDto {
        safe_mode_active,
        objects,
    })
}

/// Lists harvested Unicode keybinds & cross-mod conflicts for enabled mods of a game, respecting Safe Mode.
#[tauri::command]
#[specta::specta]
pub async fn get_overlay_keybinds(
    game_id: String,
    pool: State<'_, sqlx::SqlitePool>,
    config_state: State<'_, ConfigService>,
) -> Result<OverlayKeybindsDto, AppError> {
    let settings = config_state.get_settings();
    collect_overlay_keybinds(pool.inner(), &settings, &game_id).await
}

#[cfg(test)]
#[path = "tests/overlay_cmds_tests.rs"]
mod tests;
