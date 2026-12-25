use crate::modules::automation::application::hotkeys::manager::normalize_shortcut;
use crate::shared::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::modules::automation::application::hotkeys) enum ReloadKey {
    Control,
    Shift,
    Alt,
    Meta,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    Space,
    Tab,
    Return,
    Escape,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    UpArrow,
    DownArrow,
    LeftArrow,
    RightArrow,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    Oem1,
    OemPlus,
    OemComma,
    OemMinus,
    OemPeriod,
    Oem2,
    Oem3,
    Oem4,
    Oem5,
    Oem6,
    Oem7,
    Oem8,
    Oem102,
    Capital,
    NumLock,
    Scroll,
    Multiply,
    Add,
    Separator,
    Subtract,
    Decimal,
    Divide,
    Apps,
    Pause,
    Snapshot,
    Clear,
    VirtualCode(u16),
    Unicode(char),
}

pub(in crate::modules::automation::application::hotkeys) fn parse_mod_keybind_chord(
    key_str: &str,
) -> Result<(Vec<ReloadKey>, ReloadKey), AppError> {
    let trimmed = key_str.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Mod keybind cannot be empty".into()));
    }

    let raw_tokens: Vec<String> = trimmed
        .split(|c: char| c == '+' || c.is_whitespace())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_ascii_lowercase())
        .collect();
    if raw_tokens.is_empty() {
        return Err(AppError::Validation(format!(
            "Invalid mod keybind '{key_str}'"
        )));
    }

    let mut modifiers = Vec::new();
    let mut main_tokens = Vec::new();
    for raw_token in raw_tokens {
        let stripped = raw_token.strip_prefix("vk_").unwrap_or(&raw_token);
        if matches!(stripped, "no_ctrl" | "no_shift" | "no_alt" | "no_modifiers") {
            continue;
        }
        if matches!(
            stripped,
            "lbutton" | "rbutton" | "mbutton" | "xbutton1" | "xbutton2"
        ) {
            return Err(AppError::Validation(format!(
                "Mouse key '{raw_token}' cannot be replayed via keyboard simulation"
            )));
        }
        if let Some(modifier) = try_parse_3dmigoto_modifier(stripped) {
            if !modifiers.contains(&modifier) {
                modifiers.push(modifier);
            }
            continue;
        }
        main_tokens.push(raw_token);
    }

    if main_tokens.len() != 1 {
        return Err(AppError::Validation(format!(
            "Mod keybind '{key_str}' must contain exactly one main key"
        )));
    }
    let main_key = parse_main_key(&main_tokens[0])?;
    Ok((modifiers, main_key))
}

fn try_parse_3dmigoto_modifier(token: &str) -> Option<ReloadKey> {
    match token {
        "ctrl" | "control" | "lctrl" | "rctrl" | "lcontrol" | "rcontrol" => {
            Some(ReloadKey::Control)
        }
        "shift" | "lshift" | "rshift" => Some(ReloadKey::Shift),
        "alt" | "lalt" | "ralt" | "menu" | "lmenu" | "rmenu" => Some(ReloadKey::Alt),
        "meta" | "win" | "super" | "lwin" | "rwin" => Some(ReloadKey::Meta),
        _ => None,
    }
}

pub(in crate::modules::automation::application::hotkeys) fn parse_chord(
    key_str: &str,
) -> Result<(Vec<ReloadKey>, ReloadKey), AppError> {
    // Same normalization the OS registration uses, so a key we registered is a
    // key we can replay.
    let normalized = normalize_shortcut(key_str);
    let tokens: Vec<&str> = normalized
        .split('+')
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return Err(AppError::Internal(format!(
            "Invalid reload key '{key_str}'"
        )));
    }

    let mut modifiers = Vec::new();
    for token in &tokens[..tokens.len() - 1] {
        let modifier = parse_modifier(token)?;
        if !modifiers.contains(&modifier) {
            modifiers.push(modifier);
        }
    }

    Ok((modifiers, parse_main_key(tokens[tokens.len() - 1])?))
}

fn parse_modifier(token: &str) -> Result<ReloadKey, AppError> {
    match token {
        "ctrl" | "control" => Ok(ReloadKey::Control),
        "shift" => Ok(ReloadKey::Shift),
        "alt" => Ok(ReloadKey::Alt),
        "meta" | "win" | "super" => Ok(ReloadKey::Meta),
        _ => Err(AppError::Internal(format!(
            "Unsupported reload modifier '{token}'"
        ))),
    }
}

/// `FUNCTION_KEYS[n - 1]` is `Fn`.
const FUNCTION_KEYS: [ReloadKey; 24] = [
    ReloadKey::F1,
    ReloadKey::F2,
    ReloadKey::F3,
    ReloadKey::F4,
    ReloadKey::F5,
    ReloadKey::F6,
    ReloadKey::F7,
    ReloadKey::F8,
    ReloadKey::F9,
    ReloadKey::F10,
    ReloadKey::F11,
    ReloadKey::F12,
    ReloadKey::F13,
    ReloadKey::F14,
    ReloadKey::F15,
    ReloadKey::F16,
    ReloadKey::F17,
    ReloadKey::F18,
    ReloadKey::F19,
    ReloadKey::F20,
    ReloadKey::F21,
    ReloadKey::F22,
    ReloadKey::F23,
    ReloadKey::F24,
];

/// Non-alphanumeric keys 3DMigoto accepts in a `key =` assignment, in the
/// spellings d3dx.ini uses (with or without the `vk_` prefix).
const NAMED_KEYS: &[(&str, ReloadKey)] = &[
    ("space", ReloadKey::Space),
    ("tab", ReloadKey::Tab),
    ("return", ReloadKey::Return),
    ("enter", ReloadKey::Return),
    ("escape", ReloadKey::Escape),
    ("esc", ReloadKey::Escape),
    ("back", ReloadKey::Backspace),
    ("backspace", ReloadKey::Backspace),
    ("delete", ReloadKey::Delete),
    ("insert", ReloadKey::Insert),
    ("home", ReloadKey::Home),
    ("end", ReloadKey::End),
    ("prior", ReloadKey::PageUp),
    ("pageup", ReloadKey::PageUp),
    ("next", ReloadKey::PageDown),
    ("pagedown", ReloadKey::PageDown),
    ("up", ReloadKey::UpArrow),
    ("down", ReloadKey::DownArrow),
    ("left", ReloadKey::LeftArrow),
    ("right", ReloadKey::RightArrow),
    ("numpad0", ReloadKey::Numpad0),
    ("numpad1", ReloadKey::Numpad1),
    ("numpad2", ReloadKey::Numpad2),
    ("numpad3", ReloadKey::Numpad3),
    ("numpad4", ReloadKey::Numpad4),
    ("numpad5", ReloadKey::Numpad5),
    ("numpad6", ReloadKey::Numpad6),
    ("numpad7", ReloadKey::Numpad7),
    ("numpad8", ReloadKey::Numpad8),
    ("numpad9", ReloadKey::Numpad9),
    ("oem_1", ReloadKey::Oem1),
    (";", ReloadKey::Oem1),
    ("semicolon", ReloadKey::Oem1),
    ("oem_plus", ReloadKey::OemPlus),
    ("=", ReloadKey::OemPlus),
    ("equals", ReloadKey::OemPlus),
    ("oem_comma", ReloadKey::OemComma),
    (",", ReloadKey::OemComma),
    ("comma", ReloadKey::OemComma),
    ("oem_minus", ReloadKey::OemMinus),
    ("-", ReloadKey::OemMinus),
    ("minus", ReloadKey::OemMinus),
    ("oem_period", ReloadKey::OemPeriod),
    (".", ReloadKey::OemPeriod),
    ("period", ReloadKey::OemPeriod),
    ("oem_2", ReloadKey::Oem2),
    ("/", ReloadKey::Oem2),
    ("slash", ReloadKey::Oem2),
    ("oem_3", ReloadKey::Oem3),
    ("`", ReloadKey::Oem3),
    ("~", ReloadKey::Oem3),
    ("tilde", ReloadKey::Oem3),
    ("grave", ReloadKey::Oem3),
    ("oem_4", ReloadKey::Oem4),
    ("[", ReloadKey::Oem4),
    ("oem_5", ReloadKey::Oem5),
    ("\\", ReloadKey::Oem5),
    ("backslash", ReloadKey::Oem5),
    ("oem_6", ReloadKey::Oem6),
    ("]", ReloadKey::Oem6),
    ("oem_7", ReloadKey::Oem7),
    ("'", ReloadKey::Oem7),
    ("quote", ReloadKey::Oem7),
    ("oem_8", ReloadKey::Oem8),
    ("oem_102", ReloadKey::Oem102),
    ("capital", ReloadKey::Capital),
    ("capslock", ReloadKey::Capital),
    ("numlock", ReloadKey::NumLock),
    ("scroll", ReloadKey::Scroll),
    ("multiply", ReloadKey::Multiply),
    ("add", ReloadKey::Add),
    ("separator", ReloadKey::Separator),
    ("subtract", ReloadKey::Subtract),
    ("decimal", ReloadKey::Decimal),
    ("divide", ReloadKey::Divide),
    ("apps", ReloadKey::Apps),
    ("pause", ReloadKey::Pause),
    ("snapshot", ReloadKey::Snapshot),
    ("printscreen", ReloadKey::Snapshot),
    ("clear", ReloadKey::Clear),
];

/// Resolve the non-modifier key of a reload binding.
fn parse_main_key(token: &str) -> Result<ReloadKey, AppError> {
    if let Some(hex) = token.strip_prefix("0x") {
        let code = u16::from_str_radix(hex, 16)
            .ok()
            .filter(|&val| (1..=0xFE).contains(&val))
            .ok_or_else(|| AppError::Internal(format!("Unsupported reload hex key '{token}'")))?;
        if matches!(code, 0x01 | 0x02 | 0x04 | 0x05 | 0x06) {
            return Err(AppError::Validation(format!(
                "Mouse key '{token}' cannot be replayed via keyboard simulation"
            )));
        }
        return Ok(ReloadKey::VirtualCode(code));
    }

    let token = token.strip_prefix("vk_").unwrap_or(token);

    if let Some(key) = token
        .strip_prefix('f')
        .and_then(|digits| digits.parse::<usize>().ok())
        .and_then(|number| FUNCTION_KEYS.get(number.wrapping_sub(1)))
    {
        return Ok(*key);
    }

    if let Some((_, key)) = NAMED_KEYS.iter().find(|(name, _)| *name == token) {
        return Ok(*key);
    }

    let mut chars = token.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Ok(ReloadKey::Unicode(c)),
        _ => Err(AppError::Internal(format!(
            "Unsupported reload key '{token}'"
        ))),
    }
}
