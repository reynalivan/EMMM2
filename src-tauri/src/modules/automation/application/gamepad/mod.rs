//! Hybrid XInput gamepad & in-game overlay configuration and polling state machine.
//!
//! - Global mode: polls XInput at a low rate when enabled and ONLY evaluates the
//!   overlay-toggle combo (`Back+Start` by default). Backs off when no controller
//!   is connected (`ERROR_DEVICE_NOT_CONNECTED`).
//! - Overlay mode: emits navigation actions ONLY while the overlay window holds
//!   focus and strictly after all buttons from the opening combo are released.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_OVERLAY_SHORTCUT: &str = "Alt+W";
pub const DEFAULT_TOGGLE_OVERLAY_COMBO: &str = "Back+Start";
pub const DEFAULT_FILTER_ACTIVE_COMBO: &str = "Back+A";
pub const DEFAULT_STICK_DEADZONE: u16 = 8000;
pub const REPEAT_INITIAL_DELAY_MS: u64 = 400;
pub const REPEAT_INTERVAL_MS: u64 = 100;
pub const CONNECTED_POLL_MS: u64 = 25;
pub const GLOBAL_IDLE_POLL_MS: u64 = 80;
pub const DISCONNECTED_BACKOFF_MS: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum OverlayLayoutMode {
    #[default]
    CompactGrid,
    Carousel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct OverlayConfig {
    pub enabled: bool,
    pub shortcut: String,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub auto_switch_game: bool,
    pub fallback_picker_outside_game: bool,
    pub auto_pin: bool,
    pub layout_mode: OverlayLayoutMode,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            shortcut: DEFAULT_OVERLAY_SHORTCUT.to_string(),
            width: 1120,
            height: 680,
            x: None,
            y: None,
            auto_switch_game: true,
            fallback_picker_outside_game: true,
            auto_pin: true,
            layout_mode: OverlayLayoutMode::CompactGrid,
        }
    }
}

impl OverlayConfig {
    pub fn clamped(mut self) -> Self {
        self.width = self.width.clamp(560, 3840);
        self.height = self.height.clamp(380, 2160);
        if self.shortcut.trim().is_empty() {
            self.shortcut = DEFAULT_OVERLAY_SHORTCUT.to_string();
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct GamepadConfig {
    pub enabled: bool,
    pub toggle_overlay_combo: String,
    pub filter_active_combo: String,
    pub vibration_enabled: bool,
    pub deadzone: u16,
}

impl Default for GamepadConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            toggle_overlay_combo: DEFAULT_TOGGLE_OVERLAY_COMBO.to_string(),
            filter_active_combo: DEFAULT_FILTER_ACTIVE_COMBO.to_string(),
            vibration_enabled: true,
            deadzone: DEFAULT_STICK_DEADZONE,
        }
    }
}

impl GamepadConfig {
    pub fn clamped(mut self) -> Self {
        self.deadzone = self.deadzone.clamp(2000, 24000);
        if self.toggle_overlay_combo.trim().is_empty() {
            self.toggle_overlay_combo = DEFAULT_TOGGLE_OVERLAY_COMBO.to_string();
        }
        if self.filter_active_combo.trim().is_empty() {
            self.filter_active_combo = DEFAULT_FILTER_ACTIVE_COMBO.to_string();
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum GamepadButton {
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    Start,
    Back,
    LeftShoulder,
    RightShoulder,
    A,
    B,
    X,
    Y,
}

impl GamepadButton {
    pub fn parse_token(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "up" | "dpad_up" | "dpadup" => Some(Self::DpadUp),
            "down" | "dpad_down" | "dpaddown" => Some(Self::DpadDown),
            "left" | "dpad_left" | "dpadleft" => Some(Self::DpadLeft),
            "right" | "dpad_right" | "dpadright" => Some(Self::DpadRight),
            "start" | "menu" => Some(Self::Start),
            "back" | "view" | "select" => Some(Self::Back),
            "lb" | "l1" | "left_shoulder" => Some(Self::LeftShoulder),
            "rb" | "r1" | "right_shoulder" => Some(Self::RightShoulder),
            "a" | "cross" => Some(Self::A),
            "b" | "circle" => Some(Self::B),
            "x" | "square" => Some(Self::X),
            "y" | "triangle" => Some(Self::Y),
            _ => None,
        }
    }

    pub fn is_repeatable(self) -> bool {
        matches!(
            self,
            Self::DpadUp | Self::DpadDown | Self::DpadLeft | Self::DpadRight
        )
    }
}

pub fn parse_combo(raw: &str) -> HashSet<GamepadButton> {
    raw.split('+')
        .filter_map(GamepadButton::parse_token)
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GamepadActionEvent {
    ToggleOverlay,
    FilterActiveOnly,
    Button { button: GamepadButton },
}

#[derive(Debug, Default, Clone)]
pub struct RawGamepadSnapshot {
    pub connected: bool,
    pub pressed: HashSet<GamepadButton>,
}

/// Pure, deterministic state machine driving global combo detection,
/// post-show combo bleed suppression, and directional button auto-repeat.
#[derive(Default)]
pub struct GamepadStateMachine {
    prev_pressed: HashSet<GamepadButton>,
    ignore_until_release: bool,
    toggle_fired_while_held: bool,
    filter_fired_while_held: bool,
    repeat_button: Option<GamepadButton>,
    repeat_next_at: Option<Instant>,
}

impl GamepadStateMachine {
    pub fn suppress_until_release(&mut self) {
        self.ignore_until_release = true;
        self.repeat_button = None;
        self.repeat_next_at = None;
    }

    pub fn step(
        &mut self,
        snapshot: &RawGamepadSnapshot,
        overlay_focused: bool,
        config: &GamepadConfig,
        now: Instant,
    ) -> Vec<GamepadActionEvent> {
        if !snapshot.connected {
            self.prev_pressed.clear();
            self.ignore_until_release = false;
            self.toggle_fired_while_held = false;
            self.filter_fired_while_held = false;
            self.repeat_button = None;
            self.repeat_next_at = None;
            return Vec::new();
        }

        let mut events = Vec::new();
        let toggle_combo = parse_combo(&config.toggle_overlay_combo);
        let filter_combo = parse_combo(&config.filter_active_combo);

        if self.ignore_until_release {
            if snapshot.pressed.is_empty() {
                self.ignore_until_release = false;
                self.toggle_fired_while_held = false;
                self.filter_fired_while_held = false;
            }
            self.prev_pressed = snapshot.pressed.clone();
            return events;
        }

        // Global toggle combo works regardless of overlay focus.
        let toggle_matched = !toggle_combo.is_empty() && snapshot.pressed == toggle_combo;
        if toggle_matched && !self.toggle_fired_while_held {
            self.toggle_fired_while_held = true;
            events.push(GamepadActionEvent::ToggleOverlay);
            self.prev_pressed = snapshot.pressed.clone();
            return events;
        }
        if !toggle_matched {
            self.toggle_fired_while_held = false;
        }

        if !overlay_focused {
            self.repeat_button = None;
            self.repeat_next_at = None;
            self.filter_fired_while_held = false;
            self.prev_pressed = snapshot.pressed.clone();
            return events;
        }

        let filter_matched = !filter_combo.is_empty() && snapshot.pressed == filter_combo;
        if filter_matched && !self.filter_fired_while_held {
            self.filter_fired_while_held = true;
            self.repeat_button = None;
            self.repeat_next_at = None;
            events.push(GamepadActionEvent::FilterActiveOnly);
            self.prev_pressed = snapshot.pressed.clone();
            return events;
        }
        if !filter_matched {
            self.filter_fired_while_held = false;
        }

        // Edge-triggered button presses inside focused overlay.
        for &btn in &snapshot.pressed {
            if !self.prev_pressed.contains(&btn) {
                events.push(GamepadActionEvent::Button { button: btn });
                if btn.is_repeatable() {
                    self.repeat_button = Some(btn);
                    self.repeat_next_at =
                        Some(now + Duration::from_millis(REPEAT_INITIAL_DELAY_MS));
                }
            }
        }

        // Handle auto-repeat for held directional navigation buttons.
        if let Some(rep) = self.repeat_button {
            if !snapshot.pressed.contains(&rep) {
                self.repeat_button = None;
                self.repeat_next_at = None;
            } else if self.repeat_next_at.is_some_and(|at| now >= at) {
                events.push(GamepadActionEvent::Button { button: rep });
                self.repeat_next_at = Some(now + Duration::from_millis(REPEAT_INTERVAL_MS));
            }
        }

        self.prev_pressed = snapshot.pressed.clone();
        events
    }
}

pub struct GamepadRuntimeState {
    pub machine: Mutex<GamepadStateMachine>,
    pub stop_flag: Arc<AtomicBool>,
    pub started: AtomicBool,
}

impl Default for GamepadRuntimeState {
    fn default() -> Self {
        Self {
            machine: Mutex::new(GamepadStateMachine::default()),
            stop_flag: Arc::new(AtomicBool::new(false)),
            started: AtomicBool::new(false),
        }
    }
}

impl GamepadRuntimeState {
    pub fn suppress_after_overlay_show(&self) {
        if let Ok(mut guard) = self.machine.lock() {
            guard.suppress_until_release();
        }
    }
}

#[cfg(target_os = "windows")]
mod xinput {
    use super::{GamepadButton, RawGamepadSnapshot};
    use std::collections::HashSet;
    use std::ffi::{c_char, c_void};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::Duration;

    const ERROR_SUCCESS: u32 = 0;
    const XINPUT_DPAD_UP: u16 = 0x0001;
    const XINPUT_DPAD_DOWN: u16 = 0x0002;
    const XINPUT_DPAD_LEFT: u16 = 0x0004;
    const XINPUT_DPAD_RIGHT: u16 = 0x0008;
    const XINPUT_START: u16 = 0x0010;
    const XINPUT_BACK: u16 = 0x0020;
    const XINPUT_LEFT_SHOULDER: u16 = 0x0100;
    const XINPUT_RIGHT_SHOULDER: u16 = 0x0200;
    const XINPUT_A: u16 = 0x1000;
    const XINPUT_B: u16 = 0x2000;
    const XINPUT_X: u16 = 0x4000;
    const XINPUT_Y: u16 = 0x8000;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct XInputGamepad {
        buttons: u16,
        left_trigger: u8,
        right_trigger: u8,
        thumb_lx: i16,
        thumb_ly: i16,
        thumb_rx: i16,
        thumb_ry: i16,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct XInputState {
        packet_number: u32,
        gamepad: XInputGamepad,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XInputVibration {
        left_motor_speed: u16,
        right_motor_speed: u16,
    }

    type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
    type SetStateFn = unsafe extern "system" fn(u32, *const XInputVibration) -> u32;

    struct XInputApi {
        get_state: GetStateFn,
        set_state: Option<SetStateFn>,
    }

    unsafe impl Send for XInputApi {}
    unsafe impl Sync for XInputApi {}

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    fn load_api() -> Option<&'static XInputApi> {
        static API: OnceLock<Option<XInputApi>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let mut module = LoadLibraryA(c"xinput1_4.dll".as_ptr());
            if module.is_null() {
                module = LoadLibraryA(c"xinput9_1_0.dll".as_ptr());
            }
            if module.is_null() {
                return None;
            }
            let get_ptr = GetProcAddress(module, c"XInputGetState".as_ptr());
            if get_ptr.is_null() {
                return None;
            }
            let set_ptr = GetProcAddress(module, c"XInputSetState".as_ptr());
            let get_state: GetStateFn = std::mem::transmute::<*mut c_void, GetStateFn>(get_ptr);
            let set_state: Option<SetStateFn> = if set_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute::<*mut c_void, SetStateFn>(set_ptr))
            };
            Some(XInputApi {
                get_state,
                set_state,
            })
        })
        .as_ref()
    }

    pub fn poll(deadzone: u16) -> RawGamepadSnapshot {
        let Some(api) = load_api() else {
            return RawGamepadSnapshot::default();
        };
        let mut state = XInputState::default();
        let rc = unsafe { (api.get_state)(0, &mut state) };
        if rc != ERROR_SUCCESS {
            return RawGamepadSnapshot::default();
        }
        let g = state.gamepad;
        let mut pressed = HashSet::new();
        if g.buttons & XINPUT_DPAD_UP != 0 {
            pressed.insert(GamepadButton::DpadUp);
        }
        if g.buttons & XINPUT_DPAD_DOWN != 0 {
            pressed.insert(GamepadButton::DpadDown);
        }
        if g.buttons & XINPUT_DPAD_LEFT != 0 {
            pressed.insert(GamepadButton::DpadLeft);
        }
        if g.buttons & XINPUT_DPAD_RIGHT != 0 {
            pressed.insert(GamepadButton::DpadRight);
        }
        if g.buttons & XINPUT_START != 0 {
            pressed.insert(GamepadButton::Start);
        }
        if g.buttons & XINPUT_BACK != 0 {
            pressed.insert(GamepadButton::Back);
        }
        if g.buttons & XINPUT_LEFT_SHOULDER != 0 {
            pressed.insert(GamepadButton::LeftShoulder);
        }
        if g.buttons & XINPUT_RIGHT_SHOULDER != 0 {
            pressed.insert(GamepadButton::RightShoulder);
        }
        if g.buttons & XINPUT_A != 0 {
            pressed.insert(GamepadButton::A);
        }
        if g.buttons & XINPUT_B != 0 {
            pressed.insert(GamepadButton::B);
        }
        if g.buttons & XINPUT_X != 0 {
            pressed.insert(GamepadButton::X);
        }
        if g.buttons & XINPUT_Y != 0 {
            pressed.insert(GamepadButton::Y);
        }
        let dz = i32::from(deadzone);
        if i32::from(g.thumb_ly) > dz {
            pressed.insert(GamepadButton::DpadUp);
        } else if i32::from(g.thumb_ly) < -dz {
            pressed.insert(GamepadButton::DpadDown);
        }
        if i32::from(g.thumb_lx) < -dz {
            pressed.insert(GamepadButton::DpadLeft);
        } else if i32::from(g.thumb_lx) > dz {
            pressed.insert(GamepadButton::DpadRight);
        }
        RawGamepadSnapshot {
            connected: true,
            pressed,
        }
    }

    static PULSE_GENERATION: AtomicU64 = AtomicU64::new(0);

    pub fn pulse_vibration(strength: u16, duration_ms: u64) {
        let Some(api) = load_api() else {
            return;
        };
        let Some(set_state) = api.set_state else {
            return;
        };
        let generation = PULSE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            if PULSE_GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            let vib = XInputVibration {
                left_motor_speed: strength,
                right_motor_speed: strength / 2,
            };
            unsafe {
                let _ = set_state(0, &vib);
            }
            std::thread::sleep(Duration::from_millis(duration_ms));
            if PULSE_GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            let off = XInputVibration {
                left_motor_speed: 0,
                right_motor_speed: 0,
            };
            unsafe {
                let _ = set_state(0, &off);
            }
        });
    }
}

#[cfg(not(target_os = "windows"))]
mod xinput {
    use super::RawGamepadSnapshot;
    pub fn poll(_deadzone: u16) -> RawGamepadSnapshot {
        RawGamepadSnapshot::default()
    }
    pub fn pulse_vibration(_strength: u16, _duration_ms: u64) {}
}

pub fn poll_xinput(deadzone: u16) -> RawGamepadSnapshot {
    xinput::poll(deadzone)
}

pub fn pulse_gamepad_vibration(enabled: bool) {
    if enabled {
        xinput::pulse_vibration(22_000, 90);
    }
}

/// Spawn the single background XInput polling loop (idempotent).
pub fn start_gamepad_poller(app: tauri::AppHandle) {
    use crate::modules::automation::adapters::tauri::overlay_cmds::{
        toggle_overlay_internal, OVERLAY_WINDOW_LABEL,
    };
    use crate::modules::settings::api::config::ConfigService;
    use tauri::{Emitter, Manager};

    let Some(runtime) = app.try_state::<GamepadRuntimeState>() else {
        return;
    };
    if runtime
        .started
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let stop_flag = Arc::clone(&runtime.stop_flag);
    std::thread::Builder::new()
        .name("emmm-gamepad-poll".to_string())
        .spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                let Some(config_service) = app.try_state::<ConfigService>() else {
                    std::thread::sleep(Duration::from_millis(DISCONNECTED_BACKOFF_MS));
                    continue;
                };
                let settings = config_service.get_settings();
                if !settings.gamepad.enabled {
                    std::thread::sleep(Duration::from_millis(DISCONNECTED_BACKOFF_MS));
                    continue;
                }

                let snapshot = poll_xinput(settings.gamepad.deadzone);
                if !snapshot.connected {
                    if let Some(state) = app.try_state::<GamepadRuntimeState>() {
                        if let Ok(mut guard) = state.machine.lock() {
                            let _ = guard.step(&snapshot, false, &settings.gamepad, Instant::now());
                        }
                    }
                    std::thread::sleep(Duration::from_millis(DISCONNECTED_BACKOFF_MS));
                    continue;
                }

                let overlay_focused =
                    app.get_webview_window(OVERLAY_WINDOW_LABEL)
                        .is_some_and(|w| {
                            w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false)
                        });

                let events = app
                    .try_state::<GamepadRuntimeState>()
                    .and_then(|state| {
                        state.machine.lock().ok().map(|mut guard| {
                            guard.step(
                                &snapshot,
                                overlay_focused,
                                &settings.gamepad,
                                Instant::now(),
                            )
                        })
                    })
                    .unwrap_or_default();

                for event in events {
                    match event {
                        GamepadActionEvent::ToggleOverlay => {
                            pulse_gamepad_vibration(settings.gamepad.vibration_enabled);
                            let _ = toggle_overlay_internal(&app);
                        }
                        GamepadActionEvent::FilterActiveOnly
                        | GamepadActionEvent::Button { .. } => {
                            if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
                                let _ = win.emit("overlay:gamepad-input", &event);
                            }
                        }
                    }
                }

                let poll_ms = if overlay_focused || !snapshot.pressed.is_empty() {
                    CONNECTED_POLL_MS
                } else {
                    GLOBAL_IDLE_POLL_MS
                };
                std::thread::sleep(Duration::from_millis(poll_ms));
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(buttons: &[GamepadButton]) -> RawGamepadSnapshot {
        RawGamepadSnapshot {
            connected: true,
            pressed: buttons.iter().copied().collect(),
        }
    }

    #[test]
    fn combo_triggers_once_and_suppresses_until_released() {
        let mut sm = GamepadStateMachine::default();
        let cfg = GamepadConfig::default();
        let t0 = Instant::now();

        let e1 = sm.step(
            &snap(&[GamepadButton::Back, GamepadButton::Start]),
            false,
            &cfg,
            t0,
        );
        assert_eq!(e1.len(), 1);
        assert!(matches!(e1[0], GamepadActionEvent::ToggleOverlay));

        // Holding combo does not re-trigger
        let e2 = sm.step(
            &snap(&[GamepadButton::Back, GamepadButton::Start]),
            false,
            &cfg,
            t0 + Duration::from_millis(100),
        );
        assert!(e2.is_empty());

        // Suppress after opening overlay ignores held buttons until fully released
        sm.suppress_until_release();
        let e3 = sm.step(
            &snap(&[GamepadButton::Back]),
            true,
            &cfg,
            t0 + Duration::from_millis(150),
        );
        assert!(e3.is_empty());

        // Release clears suppression
        assert!(sm
            .step(&snap(&[]), true, &cfg, t0 + Duration::from_millis(200))
            .is_empty());
        let e4 = sm.step(
            &snap(&[GamepadButton::A]),
            true,
            &cfg,
            t0 + Duration::from_millis(250),
        );
        assert_eq!(e4.len(), 1);
        assert!(matches!(
            e4[0],
            GamepadActionEvent::Button {
                button: GamepadButton::A
            }
        ));
    }

    #[test]
    fn directional_auto_repeat_respects_delay_and_interval() {
        let mut sm = GamepadStateMachine::default();
        let cfg = GamepadConfig::default();
        let t0 = Instant::now();

        assert_eq!(
            sm.step(&snap(&[GamepadButton::DpadDown]), true, &cfg, t0)
                .len(),
            1
        );
        assert!(sm
            .step(
                &snap(&[GamepadButton::DpadDown]),
                true,
                &cfg,
                t0 + Duration::from_millis(200)
            )
            .is_empty());
        assert_eq!(
            sm.step(
                &snap(&[GamepadButton::DpadDown]),
                true,
                &cfg,
                t0 + Duration::from_millis(410)
            )
            .len(),
            1
        );
        assert!(sm
            .step(
                &snap(&[GamepadButton::DpadDown]),
                true,
                &cfg,
                t0 + Duration::from_millis(460)
            )
            .is_empty());
        assert_eq!(
            sm.step(
                &snap(&[GamepadButton::DpadDown]),
                true,
                &cfg,
                t0 + Duration::from_millis(520)
            )
            .len(),
            1
        );
    }

    #[test]
    fn ignores_navigation_when_overlay_not_focused() {
        let mut sm = GamepadStateMachine::default();
        let cfg = GamepadConfig::default();
        let t0 = Instant::now();
        assert!(sm
            .step(&snap(&[GamepadButton::A]), false, &cfg, t0)
            .is_empty());
        assert!(sm
            .step(
                &snap(&[GamepadButton::Back, GamepadButton::A]),
                false,
                &cfg,
                t0
            )
            .is_empty());
    }
}
