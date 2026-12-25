use super::{require_focus, AppError, ReloadKey};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_CAPITAL,
    VK_CLEAR, VK_CONTROL, VK_DECIMAL, VK_DELETE, VK_DIVIDE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1,
    VK_F10, VK_F11, VK_F12, VK_F13, VK_F14, VK_F15, VK_F16, VK_F17, VK_F18, VK_F19, VK_F2, VK_F20,
    VK_F21, VK_F22, VK_F23, VK_F24, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_HOME,
    VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_MULTIPLY, VK_NEXT, VK_NUMLOCK, VK_NUMPAD0, VK_NUMPAD1,
    VK_NUMPAD2, VK_NUMPAD3, VK_NUMPAD4, VK_NUMPAD5, VK_NUMPAD6, VK_NUMPAD7, VK_NUMPAD8, VK_NUMPAD9,
    VK_OEM_1, VK_OEM_102, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_8,
    VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PAUSE, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_RWIN, VK_SCROLL, VK_SEPARATOR, VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_SUBTRACT,
    VK_TAB, VK_UP,
};

const REPLAY_MARKER: usize = 100;

fn map_reload_key(key: ReloadKey) -> Result<VIRTUAL_KEY, &'static str> {
    match key {
        ReloadKey::Control => Ok(VK_CONTROL),
        ReloadKey::Shift => Ok(VK_SHIFT),
        ReloadKey::Alt => Ok(VK_MENU),
        ReloadKey::Meta => Ok(VK_LWIN),
        ReloadKey::F1 => Ok(VK_F1),
        ReloadKey::F2 => Ok(VK_F2),
        ReloadKey::F3 => Ok(VK_F3),
        ReloadKey::F4 => Ok(VK_F4),
        ReloadKey::F5 => Ok(VK_F5),
        ReloadKey::F6 => Ok(VK_F6),
        ReloadKey::F7 => Ok(VK_F7),
        ReloadKey::F8 => Ok(VK_F8),
        ReloadKey::F9 => Ok(VK_F9),
        ReloadKey::F10 => Ok(VK_F10),
        ReloadKey::F11 => Ok(VK_F11),
        ReloadKey::F12 => Ok(VK_F12),
        ReloadKey::F13 => Ok(VK_F13),
        ReloadKey::F14 => Ok(VK_F14),
        ReloadKey::F15 => Ok(VK_F15),
        ReloadKey::F16 => Ok(VK_F16),
        ReloadKey::F17 => Ok(VK_F17),
        ReloadKey::F18 => Ok(VK_F18),
        ReloadKey::F19 => Ok(VK_F19),
        ReloadKey::F20 => Ok(VK_F20),
        ReloadKey::F21 => Ok(VK_F21),
        ReloadKey::F22 => Ok(VK_F22),
        ReloadKey::F23 => Ok(VK_F23),
        ReloadKey::F24 => Ok(VK_F24),
        ReloadKey::Space => Ok(VK_SPACE),
        ReloadKey::Tab => Ok(VK_TAB),
        ReloadKey::Return => Ok(VK_RETURN),
        ReloadKey::Escape => Ok(VK_ESCAPE),
        ReloadKey::Backspace => Ok(VK_BACK),
        ReloadKey::Delete => Ok(VK_DELETE),
        ReloadKey::Insert => Ok(VK_INSERT),
        ReloadKey::Home => Ok(VK_HOME),
        ReloadKey::End => Ok(VK_END),
        ReloadKey::PageUp => Ok(VK_PRIOR),
        ReloadKey::PageDown => Ok(VK_NEXT),
        ReloadKey::UpArrow => Ok(VK_UP),
        ReloadKey::DownArrow => Ok(VK_DOWN),
        ReloadKey::LeftArrow => Ok(VK_LEFT),
        ReloadKey::RightArrow => Ok(VK_RIGHT),
        ReloadKey::Numpad0 => Ok(VK_NUMPAD0),
        ReloadKey::Numpad1 => Ok(VK_NUMPAD1),
        ReloadKey::Numpad2 => Ok(VK_NUMPAD2),
        ReloadKey::Numpad3 => Ok(VK_NUMPAD3),
        ReloadKey::Numpad4 => Ok(VK_NUMPAD4),
        ReloadKey::Numpad5 => Ok(VK_NUMPAD5),
        ReloadKey::Numpad6 => Ok(VK_NUMPAD6),
        ReloadKey::Numpad7 => Ok(VK_NUMPAD7),
        ReloadKey::Numpad8 => Ok(VK_NUMPAD8),
        ReloadKey::Numpad9 => Ok(VK_NUMPAD9),
        ReloadKey::Oem1 => Ok(VK_OEM_1),
        ReloadKey::OemPlus => Ok(VK_OEM_PLUS),
        ReloadKey::OemComma => Ok(VK_OEM_COMMA),
        ReloadKey::OemMinus => Ok(VK_OEM_MINUS),
        ReloadKey::OemPeriod => Ok(VK_OEM_PERIOD),
        ReloadKey::Oem2 => Ok(VK_OEM_2),
        ReloadKey::Oem3 => Ok(VK_OEM_3),
        ReloadKey::Oem4 => Ok(VK_OEM_4),
        ReloadKey::Oem5 => Ok(VK_OEM_5),
        ReloadKey::Oem6 => Ok(VK_OEM_6),
        ReloadKey::Oem7 => Ok(VK_OEM_7),
        ReloadKey::Oem8 => Ok(VK_OEM_8),
        ReloadKey::Oem102 => Ok(VK_OEM_102),
        ReloadKey::Capital => Ok(VK_CAPITAL),
        ReloadKey::NumLock => Ok(VK_NUMLOCK),
        ReloadKey::Scroll => Ok(VK_SCROLL),
        ReloadKey::Multiply => Ok(VK_MULTIPLY),
        ReloadKey::Add => Ok(VK_ADD),
        ReloadKey::Separator => Ok(VK_SEPARATOR),
        ReloadKey::Subtract => Ok(VK_SUBTRACT),
        ReloadKey::Decimal => Ok(VK_DECIMAL),
        ReloadKey::Divide => Ok(VK_DIVIDE),
        ReloadKey::Apps => Ok(VK_APPS),
        ReloadKey::Pause => Ok(VK_PAUSE),
        ReloadKey::Snapshot => Ok(VK_SNAPSHOT),
        ReloadKey::Clear => Ok(VK_CLEAR),
        ReloadKey::VirtualCode(code) => Ok(VIRTUAL_KEY(code)),
        ReloadKey::Unicode(_) => Err("Unsupported reload key"),
    }
}

pub(super) fn virtual_key(key: ReloadKey) -> Result<VIRTUAL_KEY, AppError> {
    virtual_key_with(key, map_reload_key)
}

fn virtual_key_with(
    key: ReloadKey,
    convert: impl FnOnce(ReloadKey) -> Result<VIRTUAL_KEY, &'static str>,
) -> Result<VIRTUAL_KEY, AppError> {
    match key {
        // Registration uses VK_A..VK_Z/VK_0..VK_9, not locale-dependent
        // character conversion (which can include Shift/AltGr bits).
        ReloadKey::Unicode(character) if character.is_ascii_alphanumeric() => {
            Ok(VIRTUAL_KEY(character.to_ascii_uppercase() as u16))
        }
        _ => convert(key).map_err(|error| AppError::Internal(error.into())),
    }
}

pub(super) fn keys_released(main: VIRTUAL_KEY) -> bool {
    keys_released_with(main, |key| unsafe { GetAsyncKeyState(i32::from(key.0)) })
}

fn keys_released_with(main: VIRTUAL_KEY, mut state: impl FnMut(VIRTUAL_KEY) -> i16) -> bool {
    [main, VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        .all(|key| state(key) >= 0)
}

fn event(key: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS::default();
    if matches!(
        key,
        VK_APPS
            | VK_DELETE
            | VK_DIVIDE
            | VK_DOWN
            | VK_END
            | VK_HOME
            | VK_INSERT
            | VK_LEFT
            | VK_LWIN
            | VK_NEXT
            | VK_NUMLOCK
            | VK_PRIOR
            | VK_RIGHT
            | VK_RWIN
            | VK_SNAPSHOT
            | VK_UP
    ) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                dwExtraInfo: REPLAY_MARKER,
                ..Default::default()
            },
        },
    }
}

fn chord_events(
    modifiers: &[ReloadKey],
    main: ReloadKey,
) -> Result<(Vec<INPUT>, Vec<INPUT>), AppError> {
    let mut keys = modifiers
        .iter()
        .copied()
        .map(virtual_key)
        .collect::<Result<Vec<_>, _>>()?;
    // 3DMigoto/XXMI can drop simulated chords when SHIFT is pressed before other modifiers.
    let (shifts, others): (Vec<_>, Vec<_>) = keys.into_iter().partition(|k| *k == VK_SHIFT);
    keys = others;
    keys.extend(shifts);
    keys.push(virtual_key(main)?);
    let releases: Vec<_> = keys.iter().rev().map(|key| event(*key, true)).collect();
    let mut input: Vec<_> = keys.iter().map(|key| event(*key, false)).collect();
    input.extend_from_slice(&releases);
    Ok((input, releases))
}

pub(super) fn send_chord(
    modifiers: &[ReloadKey],
    main: ReloadKey,
    focused: impl FnOnce() -> bool,
) -> Result<(), AppError> {
    let (input, releases) = chord_events(modifiers, main)?;
    if !keys_released(virtual_key(main)?) {
        return Err(AppError::Validation(
            "NeedsManualReload: keyboard keys are still held".into(),
        ));
    }
    require_focus(focused())?;
    // One SendInput call keeps original key-up events out of this chord.
    send_batch(&input, &releases, |events| unsafe {
        SendInput(events, std::mem::size_of::<INPUT>() as i32)
    })
}

fn send_batch(
    input: &[INPUT],
    releases: &[INPUT],
    mut send: impl FnMut(&[INPUT]) -> u32,
) -> Result<(), AppError> {
    let sent = send(input) as usize;
    if sent == input.len() {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    let access_denied_tag = if error.raw_os_error() == Some(5) {
        " [ERROR_ACCESS_DENIED]"
    } else {
        ""
    };
    // This batch contains all key-downs followed by reverse key-ups.
    // Only the still-held prefix of the inserted downs belongs to us.
    let pressed = sent.min(releases.len());
    let already_released = sent.saturating_sub(releases.len());
    let pending = pressed.saturating_sub(already_released);
    let cleanup = &releases[releases.len() - pending..];
    let released = if cleanup.is_empty() {
        0
    } else {
        send(cleanup) as usize
    };
    Err(AppError::Internal(format!(
        "Keyboard replay inserted {sent}/{} events ({error}{access_denied_tag}); cleanup inserted {released}/{} releases",
        input.len(),
        cleanup.len(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_aliases_produce_one_balanced_modifier_pair() {
        let (modifiers, main) = super::super::parse_chord("Ctrl+Control+F7").unwrap();
        assert_eq!(modifiers, vec![ReloadKey::Control]);
        let (input, releases) = chord_events(&modifiers, main).unwrap();
        assert_eq!(input.len(), 4);
        assert_eq!(releases.len(), 2);
        assert_eq!(unsafe { input[0].Anonymous.ki.wVk }, VK_CONTROL);
        assert_eq!(unsafe { input[3].Anonymous.ki.wVk }, VK_CONTROL);
    }

    #[test]
    fn main_key_release_does_not_imply_modifier_release() {
        let main = virtual_key(ReloadKey::F16).unwrap();
        for held in [main, VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN] {
            assert!(!keys_released_with(main, |key| if key == held {
                i16::MIN
            } else {
                0
            }));
        }
        // The low "pressed since last query" bit is not a held-key signal.
        assert!(keys_released_with(main, |_| 1));
    }

    #[test]
    fn replay_is_one_balanced_batch_with_reverse_releases() {
        let (input, releases) = chord_events(
            &[ReloadKey::Control, ReloadKey::Alt, ReloadKey::Shift],
            ReloadKey::F16,
        )
        .unwrap();
        let actual: Vec<_> = input
            .iter()
            .map(|event| unsafe {
                let key = event.Anonymous.ki;
                (key.wVk.0, key.dwFlags.contains(KEYEVENTF_KEYUP))
            })
            .collect();
        assert_eq!(
            actual,
            vec![
                (0x11, false),
                (0x12, false),
                (0x10, false),
                (0x7f, false),
                (0x7f, true),
                (0x10, true),
                (0x12, true),
                (0x11, true)
            ]
        );
        let mut calls = 0;
        send_batch(&input, &releases, |batch| {
            calls += 1;
            batch.len() as u32
        })
        .unwrap();
        assert_eq!(calls, 1);
    }

    #[test]
    fn partial_replay_cleans_up_but_blocked_replay_does_not_release_user_keys() {
        let (input, releases) = chord_events(&[ReloadKey::Control], ReloadKey::F7).unwrap();
        for inserted in [0, 1, 3] {
            let mut calls = 0;
            let result = send_batch(&input, &releases, |batch| {
                calls += 1;
                if calls == 1 {
                    inserted
                } else {
                    batch.len() as u32
                }
            });
            assert!(result.is_err());
            assert_eq!(calls, if inserted == 0 { 1 } else { 2 });
        }
    }

    #[test]
    fn partial_replay_releases_only_synthetic_keys_still_down() {
        let (input, releases) = chord_events(
            &[ReloadKey::Control, ReloadKey::Alt, ReloadKey::Shift],
            ReloadKey::F16,
        )
        .unwrap();
        for inserted in 0..input.len() {
            let mut calls = 0;
            let mut cleanup = Vec::new();
            assert!(send_batch(&input, &releases, |batch| {
                calls += 1;
                if calls == 1 {
                    inserted as u32
                } else {
                    cleanup = batch
                        .iter()
                        .map(|event| unsafe { event.Anonymous.ki.wVk.0 })
                        .collect();
                    batch.len() as u32
                }
            })
            .is_err());
            let down_count = inserted.min(4) - inserted.saturating_sub(4);
            let expected: Vec<_> = [VK_CONTROL.0, VK_MENU.0, VK_SHIFT.0, 0x7f][..down_count]
                .iter()
                .rev()
                .copied()
                .collect();
            assert_eq!(cleanup, expected, "inserted={inserted}");
        }
    }

    #[test]
    fn ascii_replay_uses_registered_virtual_keys_not_character_layout_modifiers() {
        for character in 'a'..='z' {
            assert_eq!(
                virtual_key(ReloadKey::Unicode(character)).unwrap().0,
                character.to_ascii_uppercase() as u16
            );
        }
        for character in '0'..='9' {
            assert_eq!(
                virtual_key(ReloadKey::Unicode(character)).unwrap().0,
                character as u16
            );
        }
        let (_, digit) = super::super::parse_chord("Ctrl+1").unwrap();
        let mut used_character_layout = false;
        let registered = virtual_key_with(digit, |_| {
            used_character_layout = true;
            Ok(VIRTUAL_KEY(0x0131))
        })
        .unwrap();
        assert_eq!(registered.0, 0x31);
        assert!(!used_character_layout);
    }

    #[test]
    fn shift_modifier_is_moved_after_other_modifiers_for_3dmigoto() {
        let (input, releases) = chord_events(
            &[ReloadKey::Shift, ReloadKey::Control, ReloadKey::Alt],
            ReloadKey::F16,
        )
        .unwrap();
        assert_eq!(releases.len(), 4);
        let downs: Vec<u16> = input
            .iter()
            .take(4)
            .map(|event| unsafe { event.Anonymous.ki.wVk.0 })
            .collect();
        assert_eq!(downs, vec![VK_CONTROL.0, VK_MENU.0, VK_SHIFT.0, 0x7f]);
        let ups: Vec<u16> = input
            .iter()
            .skip(4)
            .map(|event| unsafe { event.Anonymous.ki.wVk.0 })
            .collect();
        assert_eq!(ups, vec![0x7f, VK_SHIFT.0, VK_MENU.0, VK_CONTROL.0]);
    }
}
