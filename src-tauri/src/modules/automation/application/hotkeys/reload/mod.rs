#[cfg(not(target_os = "windows"))]
use enigo::{
    Direction::{Click, Press, Release},
    Enigo, Key as EnigoKey, Keyboard, Settings,
};
#[cfg(any(target_os = "windows", test))]
use std::time::Duration;

use crate::modules::automation::application::hotkeys::focus;
use crate::modules::automation::application::hotkeys::manager::normalize_shortcut;
use crate::modules::automation::application::keyviewer::generator;
use crate::modules::settings::api::config::AppSettings;
use crate::shared::errors::AppError;

mod confirmed;
mod keys;
#[cfg(target_os = "windows")]
mod windows_input;

pub use confirmed::{trigger_reload_config_confirmed, ReloadConfirmationOutcome};
pub(super) use keys::{parse_chord, parse_mod_keybind_chord, ReloadKey};

/// Reload INI configuration after publishing generated KeyViewer artifacts.
/// This intentionally does not claim that 3DMigoto has acknowledged the
/// reload; it only reports that the configured key was sent.
const RELOAD_COOLDOWN_MS: u64 = 500;

fn check_and_stamp_reload_cooldown(game_id: &str) -> Result<(), AppError> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static LAST_RELOAD_BY_GAME: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let map = LAST_RELOAD_BY_GAME.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .map_err(|_| AppError::Internal("Reload cooldown lock poisoned".to_string()))?;
    let now = Instant::now();
    if let Some(last) = guard.get(game_id) {
        if now.duration_since(*last) < Duration::from_millis(RELOAD_COOLDOWN_MS) {
            return Err(AppError::Validation(format!(
                "Reload cooldown active ({RELOAD_COOLDOWN_MS}ms); skipping duplicate reload key."
            )));
        }
    }
    guard.insert(game_id.to_string(), now);
    Ok(())
}

pub fn trigger_reload_config(settings: &AppSettings) -> Result<String, AppError> {
    require_focus(focus::is_active_game_focused(settings))?;
    if let Some(active_game) = settings.active_game() {
        check_and_stamp_reload_cooldown(&active_game.id)?;
    }
    trigger_reload_config_with_sender(settings, |binding| {
        trigger_binding_while_focused(settings, binding)
    })
}

/// Send an arbitrary validated mod hotkey binding (rejects Meta/Win and raw
/// virtual-key codes) with the same anti-spam cooldown window as reload keys.
#[allow(dead_code)]
pub fn trigger_mod_hotkey_binding(settings: &AppSettings, binding: &str) -> Result<(), AppError> {
    let normalized = normalize_shortcut(binding);
    if normalized.trim().is_empty() {
        return Err(AppError::Validation(format!(
            "Invalid hotkey binding: '{binding}'"
        )));
    }
    let (modifiers, main_key) = parse_chord(&normalized)?;
    if modifiers.contains(&ReloadKey::Meta)
        || matches!(main_key, ReloadKey::Meta | ReloadKey::VirtualCode(_))
    {
        return Err(AppError::Security(
            "Meta/Win and raw virtual-key codes are disallowed for unverified hotkey replay"
                .to_string(),
        ));
    }
    let key_id = format!(
        "{}:{}",
        settings.active_game().map(|g| g.id.as_str()).unwrap_or("_"),
        normalized
    );
    check_and_stamp_reload_cooldown(&key_id)?;
    send_chord(&modifiers, main_key, || {
        focus::is_active_game_focused(settings)
    })
}

/// Send a mod hotkey binding that has already been matched against the active
/// game's harvested enabled mod keybinds, enforcing the shared cooldown window.
pub fn trigger_harvested_mod_hotkey_binding(
    settings: &AppSettings,
    game_id: &str,
    binding: &str,
) -> Result<(), AppError> {
    let normalized = normalize_shortcut(binding);
    let key_id = format!("{game_id}:{normalized}");
    check_and_stamp_reload_cooldown(&key_id)?;
    trigger_mod_keybind_while_focused(settings, game_id, binding)
}

fn trigger_reload_config_with_sender(
    settings: &AppSettings,
    send: impl FnOnce(&str) -> Result<(), AppError>,
) -> Result<String, AppError> {
    let Some(active_game) = settings.active_game() else {
        return Err(AppError::Internal("No active game configured".to_string()));
    };
    let binding = generator::discover_reload_key_for_game(active_game)?.reload_config_key;
    send(&binding)?;
    Ok(binding)
}

pub fn configured_reload_config_binding(settings: &AppSettings) -> Result<String, AppError> {
    let active_game = settings
        .active_game()
        .ok_or_else(|| AppError::Internal("No active game configured".to_string()))?;
    Ok(generator::discover_reload_key_for_game(active_game)?.reload_config_key)
}

/// Replays an already validated hotkey to the active game. The focus check is
/// intentionally repeated immediately before input is synthesized.
pub fn trigger_binding_while_focused(
    settings: &AppSettings,
    binding: &str,
) -> Result<(), AppError> {
    let (modifiers, main_key) = parse_chord(binding)?;
    send_chord(&modifiers, main_key, || {
        focus::is_active_game_focused(settings)
    })
}

/// Normalizes a mod `.ini` keybind expression (`ctrl k`, `VK_OEM_4`, `LCTRL+NUMPAD1`)
/// and replays it only while `game_id`'s target process holds OS focus.
pub fn trigger_mod_keybind_while_focused(
    settings: &AppSettings,
    game_id: &str,
    binding: &str,
) -> Result<(), AppError> {
    let (modifiers, main_key) = parse_mod_keybind_chord(binding)?;
    send_chord(&modifiers, main_key, || {
        focus::is_game_focused(settings, game_id)
    })
}

fn require_focus(focused: bool) -> Result<(), AppError> {
    if focused {
        Ok(())
    } else {
        Err(AppError::Validation(
            "NeedsManualReload: active game is not focused".to_string(),
        ))
    }
}

/// The Windows plugin's Released event covers the main key only. Its original
/// modifier key-up events must finish before synthetic modifier key-downs.
pub(super) async fn wait_for_input_release(binding: &str) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        let (_, main_key) = parse_chord(binding)?;
        let main_key = windows_input::virtual_key(main_key)?;
        wait_until_released(
            || windows_input::keys_released(main_key),
            Duration::from_secs(1),
        )
        .await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = binding;
        Ok(())
    }
}

#[cfg(any(target_os = "windows", test))]
async fn wait_until_released(
    mut released: impl FnMut() -> bool,
    timeout: Duration,
) -> Result<(), AppError> {
    tokio::time::timeout(timeout, async {
        while !released() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .map_err(|_| AppError::Validation("NeedsManualReload: keyboard keys are still held".into()))
}

#[cfg(target_os = "windows")]
fn send_chord(
    modifiers: &[ReloadKey],
    main_key: ReloadKey,
    focused: impl FnOnce() -> bool,
) -> Result<(), AppError> {
    windows_input::send_chord(modifiers, main_key, focused)
}

#[cfg(not(target_os = "windows"))]
fn send_chord(
    modifiers: &[ReloadKey],
    main_key: ReloadKey,
    focused: impl FnOnce() -> bool,
) -> Result<(), AppError> {
    require_focus(focused())?;

    let mut enigo = Enigo::new(&Settings::default())?;

    let mut pressed = 0usize;
    let send_result = (|| -> Result<(), AppError> {
        for modifier in modifiers {
            enigo.key(to_enigo_key(*modifier), Press)?;
            pressed += 1;
        }
        enigo.key(to_enigo_key(main_key), Click)?;
        Ok(())
    })();

    let mut release_error = None;
    for modifier in modifiers[..pressed].iter().rev() {
        if let Err(error) = enigo.key(to_enigo_key(*modifier), Release) {
            release_error.get_or_insert(error);
        }
    }

    match (send_result, release_error) {
        (Ok(()), None) => Ok(()),
        (Err(error), None) => Err(error),
        (Ok(()), Some(error)) => Err(error.into()),
        (Err(error), Some(release_error)) => Err(AppError::Internal(format!(
            "Reload input failed ({error}); modifier release also failed ({release_error})"
        ))),
    }
}

#[cfg(not(target_os = "windows"))]
fn to_enigo_key(key: ReloadKey) -> EnigoKey {
    match key {
        ReloadKey::Control => EnigoKey::Control,
        ReloadKey::Shift => EnigoKey::Shift,
        ReloadKey::Alt => EnigoKey::Alt,
        ReloadKey::Meta => EnigoKey::Meta,
        ReloadKey::F1 => EnigoKey::F1,
        ReloadKey::F2 => EnigoKey::F2,
        ReloadKey::F3 => EnigoKey::F3,
        ReloadKey::F4 => EnigoKey::F4,
        ReloadKey::F5 => EnigoKey::F5,
        ReloadKey::F6 => EnigoKey::F6,
        ReloadKey::F7 => EnigoKey::F7,
        ReloadKey::F8 => EnigoKey::F8,
        ReloadKey::F9 => EnigoKey::F9,
        ReloadKey::F10 => EnigoKey::F10,
        ReloadKey::F11 => EnigoKey::F11,
        ReloadKey::F12 => EnigoKey::F12,
        ReloadKey::F13 => EnigoKey::F13,
        ReloadKey::F14 => EnigoKey::F14,
        ReloadKey::F15 => EnigoKey::F15,
        ReloadKey::F16 => EnigoKey::F16,
        ReloadKey::F17 => EnigoKey::F17,
        ReloadKey::F18 => EnigoKey::F18,
        ReloadKey::F19 => EnigoKey::F19,
        ReloadKey::F20 => EnigoKey::F20,
        ReloadKey::F21 => EnigoKey::F21,
        ReloadKey::F22 => EnigoKey::F22,
        ReloadKey::F23 => EnigoKey::F23,
        ReloadKey::F24 => EnigoKey::F24,
        ReloadKey::Space => EnigoKey::Space,
        ReloadKey::Tab => EnigoKey::Tab,
        ReloadKey::Return => EnigoKey::Return,
        ReloadKey::Escape => EnigoKey::Escape,
        ReloadKey::Backspace => EnigoKey::Backspace,
        ReloadKey::Delete => EnigoKey::Delete,
        ReloadKey::Insert => EnigoKey::Insert,
        ReloadKey::Home => EnigoKey::Home,
        ReloadKey::End => EnigoKey::End,
        ReloadKey::PageUp => EnigoKey::PageUp,
        ReloadKey::PageDown => EnigoKey::PageDown,
        ReloadKey::UpArrow => EnigoKey::UpArrow,
        ReloadKey::DownArrow => EnigoKey::DownArrow,
        ReloadKey::LeftArrow => EnigoKey::LeftArrow,
        ReloadKey::RightArrow => EnigoKey::RightArrow,
        ReloadKey::Numpad0 => EnigoKey::Unicode('0'),
        ReloadKey::Numpad1 => EnigoKey::Unicode('1'),
        ReloadKey::Numpad2 => EnigoKey::Unicode('2'),
        ReloadKey::Numpad3 => EnigoKey::Unicode('3'),
        ReloadKey::Numpad4 => EnigoKey::Unicode('4'),
        ReloadKey::Numpad5 => EnigoKey::Unicode('5'),
        ReloadKey::Numpad6 => EnigoKey::Unicode('6'),
        ReloadKey::Numpad7 => EnigoKey::Unicode('7'),
        ReloadKey::Numpad8 => EnigoKey::Unicode('8'),
        ReloadKey::Numpad9 => EnigoKey::Unicode('9'),
        ReloadKey::Oem1 => EnigoKey::Unicode(';'),
        ReloadKey::OemPlus => EnigoKey::Unicode('='),
        ReloadKey::OemComma => EnigoKey::Unicode(','),
        ReloadKey::OemMinus => EnigoKey::Unicode('-'),
        ReloadKey::OemPeriod => EnigoKey::Unicode('.'),
        ReloadKey::Oem2 => EnigoKey::Unicode('/'),
        ReloadKey::Oem3 => EnigoKey::Unicode('`'),
        ReloadKey::Oem4 => EnigoKey::Unicode('['),
        ReloadKey::Oem5 => EnigoKey::Unicode('\\'),
        ReloadKey::Oem6 => EnigoKey::Unicode(']'),
        ReloadKey::Oem7 => EnigoKey::Unicode('\''),
        ReloadKey::Oem8 | ReloadKey::Oem102 => EnigoKey::Unicode('\\'),
        ReloadKey::Capital => EnigoKey::CapsLock,
        ReloadKey::NumLock
        | ReloadKey::Scroll
        | ReloadKey::Pause
        | ReloadKey::Snapshot
        | ReloadKey::Clear => EnigoKey::Pause,
        ReloadKey::Apps => EnigoKey::Meta,
        ReloadKey::Multiply => EnigoKey::Unicode('*'),
        ReloadKey::Add => EnigoKey::Unicode('+'),
        ReloadKey::Separator => EnigoKey::Unicode('|'),
        ReloadKey::Subtract => EnigoKey::Unicode('-'),
        ReloadKey::Decimal => EnigoKey::Unicode('.'),
        ReloadKey::Divide => EnigoKey::Unicode('/'),
        ReloadKey::VirtualCode(code) => EnigoKey::Unicode((code & 0x7f) as u8 as char),
        ReloadKey::Unicode(c) => EnigoKey::Unicode(c),
    }
}

#[cfg(test)]
mod tests {
    use super::trigger_reload_config_with_sender;
    use crate::modules::games::api::domain::models::{GameType, LaunchMode};
    use crate::modules::settings::api::config::{AppSettings, GameConfig};

    #[tokio::test]
    async fn waits_until_the_held_modifier_is_released() {
        let mut observations = 0;
        super::wait_until_released(
            || {
                observations += 1;
                observations >= 3
            },
            std::time::Duration::from_secs(1),
        )
        .await
        .unwrap();
        assert_eq!(observations, 3);
    }

    #[tokio::test]
    async fn a_held_modifier_times_out_without_replay() {
        let error = super::wait_until_released(|| false, std::time::Duration::from_millis(25))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("keys are still held"));
    }

    fn settings_with_reload_binding(temp_dir: &tempfile::TempDir) -> AppSettings {
        let package_root = temp_dir.path().join("package");
        let mods_path = package_root.join("Mods");
        std::fs::create_dir_all(&mods_path).unwrap();
        std::fs::write(
            package_root.join("d3dx.ini"),
            "[Hunting]\nreload_config = Ctrl+F10\n",
        )
        .unwrap();

        AppSettings {
            games: vec![GameConfig {
                id: "game".to_string(),
                name: "Game".to_string(),
                game_type: GameType::Gimi,
                instance_path: package_root,
                mod_path: mods_path,
                ready_to_move_path: None,
                launch_mode: LaunchMode::Standalone,
                game_exe: None,
                loader_exe: None,
                xxmi_launcher_exe: None,
                launch_args: None,
                warnings: Vec::new(),
                pre_launch: None,
                standalone_launch_target: Default::default(),
                official_launcher_exe: None,
            }],
            active_game_id: Some("game".to_string()),
            ..AppSettings::default()
        }
    }

    #[test]
    fn reload_resolves_the_configured_binding_for_the_injected_sender() {
        let temp_dir = tempfile::TempDir::new().unwrap();
        let settings = settings_with_reload_binding(&temp_dir);
        let mut sent_binding = None;

        let binding = trigger_reload_config_with_sender(&settings, |binding| {
            sent_binding = Some(binding.to_string());
            Ok(())
        })
        .unwrap();

        assert_eq!(binding, "Ctrl+F10");
        assert_eq!(sent_binding.as_deref(), Some("Ctrl+F10"));
    }

    #[test]
    fn automatic_reload_rejects_an_unfocused_game_before_input_replay() {
        let temp_dir = tempfile::TempDir::new().unwrap();
        let settings = settings_with_reload_binding(&temp_dir);
        let error = super::trigger_reload_config(&settings).unwrap_err();
        assert!(error.to_string().contains("active game is not focused"));
    }

    #[test]
    fn parses_3dmigoto_mod_keybinds_and_rejects_mouse_tokens() {
        let (mods, main) = super::parse_mod_keybind_chord("no_ctrl LCTRL LMENU VK_OEM_4").unwrap();
        assert_eq!(mods, vec![super::ReloadKey::Control, super::ReloadKey::Alt]);
        assert_eq!(main, super::ReloadKey::Oem4);

        let (mods_num, main_num) = super::parse_mod_keybind_chord("VK_NUMPAD1").unwrap();
        assert!(mods_num.is_empty());
        assert_eq!(main_num, super::ReloadKey::Numpad1);

        let err = super::parse_mod_keybind_chord("VK_LBUTTON").unwrap_err();
        assert!(err.to_string().contains("Mouse key"));

        assert_eq!(
            super::parse_mod_keybind_chord("VK_CAPITAL").unwrap(),
            (vec![], super::ReloadKey::Capital)
        );
        assert_eq!(
            super::parse_mod_keybind_chord("VK_MULTIPLY").unwrap(),
            (vec![], super::ReloadKey::Multiply)
        );
        assert_eq!(
            super::parse_mod_keybind_chord("VK_OEM_8").unwrap(),
            (vec![], super::ReloadKey::Oem8)
        );
        assert_eq!(
            super::parse_mod_keybind_chord("VK_OEM_102").unwrap(),
            (vec![], super::ReloadKey::Oem102)
        );
        assert_eq!(
            super::parse_mod_keybind_chord("0x1B").unwrap(),
            (vec![], super::ReloadKey::VirtualCode(0x1B))
        );
        assert_eq!(
            super::parse_mod_keybind_chord("CTRL+;").unwrap(),
            (vec![super::ReloadKey::Control], super::ReloadKey::Oem1)
        );
        assert_eq!(
            super::parse_mod_keybind_chord("LCTRL K").unwrap(),
            (
                vec![super::ReloadKey::Control],
                super::ReloadKey::Unicode('k')
            )
        );
    }

    #[test]
    fn trigger_mod_keybind_rejects_unfocused_game() {
        let temp_dir = tempfile::TempDir::new().unwrap();
        let settings = settings_with_reload_binding(&temp_dir);
        let err =
            super::trigger_mod_keybind_while_focused(&settings, "game", "Ctrl+K").unwrap_err();
        assert!(err.to_string().contains("active game is not focused"));
    }
}
