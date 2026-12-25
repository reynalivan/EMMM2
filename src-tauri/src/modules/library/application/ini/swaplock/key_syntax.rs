use super::{
    DEFAULT_SWAPLOCK_KEY, SWAPLOCK_COND_EXPR, SWAPLOCK_HELPER_DATA_DIR, SWAPLOCK_HELPER_INI,
    SWAPLOCK_VAR_NAME,
};
use crate::modules::automation::api::hotkeys::validate_3dmigoto_binding;
use crate::shared::errors::AppError;
use std::path::{Path, PathBuf};

pub fn swaplock_helper_path(mods_path: &Path) -> PathBuf {
    mods_path.join(SWAPLOCK_HELPER_INI)
}

pub(super) fn swaplock_notice_dir(mods_path: &Path) -> PathBuf {
    mods_path.join(SWAPLOCK_HELPER_DATA_DIR)
}

/// Validate and normalize a SwapLock hotkey string (`\` and `<mods>+\` normalize to `VK_OEM_5`).
pub fn normalize_swaplock_key(raw_key: &str) -> Result<String, AppError> {
    let trimmed = raw_key.trim();
    let candidate = if trimmed.is_empty() || trimmed == r"\" {
        DEFAULT_SWAPLOCK_KEY.to_string()
    } else {
        trimmed
            .split('+')
            .map(|part| {
                let token = part.trim();
                if token == r"\" {
                    DEFAULT_SWAPLOCK_KEY
                } else {
                    token
                }
            })
            .collect::<Vec<_>>()
            .join("+")
    };
    let validated = validate_3dmigoto_binding(&candidate)?;
    Ok(validated.to_ascii_uppercase())
}

pub(super) fn format_ini_key_binding(normalized_upper: &str) -> String {
    normalized_upper.replace('+', " ")
}

/// Return true when a 3DMigoto binding line uses an unmodified key that overlaps common
/// gameplay controls (letters, digits, space, tab, shift/ctrl/alt solo, or mouse buttons).
pub fn is_gameplay_colliding_key(binding: &str) -> bool {
    let normalized = binding.trim().replace('+', " ");
    let mut has_safe_modifier = false;
    let mut main_tokens = Vec::new();

    for raw_token in normalized.split_whitespace() {
        let token = raw_token.to_ascii_uppercase();
        if matches!(
            token.as_str(),
            "NO_CTRL" | "NO_SHIFT" | "NO_ALT" | "NO_MODIFIERS"
        ) {
            continue;
        }
        if matches!(
            token.as_str(),
            "CTRL"
                | "CONTROL"
                | "LCTRL"
                | "RCTRL"
                | "VK_CONTROL"
                | "VK_LCONTROL"
                | "VK_RCONTROL"
                | "ALT"
                | "MENU"
                | "LALT"
                | "RALT"
                | "VK_MENU"
                | "VK_LMENU"
                | "VK_RMENU"
                | "WIN"
                | "META"
                | "SUPER"
        ) {
            has_safe_modifier = true;
            main_tokens.push(token);
            continue;
        }
        main_tokens.push(token);
    }

    if main_tokens.is_empty() {
        return false;
    }
    if has_safe_modifier && main_tokens.len() > 1 {
        return false;
    }

    let primary = main_tokens.last().map(String::as_str).unwrap_or_default();
    if primary.len() == 1 {
        let ch = primary.as_bytes()[0];
        return ch.is_ascii_alphanumeric();
    }
    matches!(
        primary,
        "SPACE"
            | "VK_SPACE"
            | "TAB"
            | "VK_TAB"
            | "SHIFT"
            | "LSHIFT"
            | "RSHIFT"
            | "VK_SHIFT"
            | "VK_LSHIFT"
            | "VK_RSHIFT"
            | "CTRL"
            | "CONTROL"
            | "LCTRL"
            | "RCTRL"
            | "VK_CONTROL"
            | "ALT"
            | "MENU"
            | "VK_MENU"
            | "CAPS"
            | "CAPITAL"
            | "VK_CAPITAL"
            | "VK_LBUTTON"
            | "VK_RBUTTON"
            | "VK_MBUTTON"
            | "XBUTTON1"
            | "XBUTTON2"
            | "VK_XBUTTON1"
            | "VK_XBUTTON2"
    )
}

pub(super) fn contains_swaplock_marker(expr: &str) -> bool {
    expr.to_ascii_lowercase().contains(SWAPLOCK_VAR_NAME)
}

pub(super) fn split_code_and_comment(raw_line: &str) -> (&str, &str) {
    let indent_len = raw_line.len() - raw_line.trim_start().len();
    if let Some(idx) = raw_line.find([';', '#']) {
        let mut prefix_start = idx;
        let bytes = raw_line.as_bytes();
        while prefix_start > indent_len && matches!(bytes[prefix_start - 1], b' ' | b'\t') {
            prefix_start -= 1;
        }
        (&raw_line[..prefix_start], &raw_line[prefix_start..])
    } else {
        (raw_line.trim_end(), "")
    }
}

pub(super) fn wrap_condition_expr(existing: Option<&str>) -> Option<String> {
    match existing.map(str::trim).filter(|s| !s.is_empty()) {
        Some(expr) if contains_swaplock_marker(expr) => None,
        Some(expr) => Some(format!("{SWAPLOCK_COND_EXPR} && ({expr})")),
        None => Some(SWAPLOCK_COND_EXPR.to_string()),
    }
}

fn has_matching_outer_parens(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'(' || bytes[bytes.len() - 1] != b')' {
        return false;
    }
    let mut depth = 0i32;
    for (idx, &ch) in bytes.iter().enumerate() {
        match ch {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 && idx + 1 < bytes.len() {
                    return false;
                }
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn strip_outer_balancing_parens(expr: &str) -> String {
    let trimmed = expr.trim();
    if has_matching_outer_parens(trimmed) {
        trimmed[1..trimmed.len() - 1].trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn has_top_level_or(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b'|' if depth == 0 && bytes.get(i + 1) == Some(&b'|') => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

pub(super) fn unwrap_condition_expr(existing: &str) -> Option<Option<String>> {
    if !contains_swaplock_marker(existing) {
        return None;
    }
    // Avoid corrupting top-level `||` disjunctions containing the marker.
    if has_top_level_or(existing) {
        return None;
    }
    let mut kept = Vec::new();
    for part in existing.split("&&") {
        let trimmed = part.trim();
        if trimmed.is_empty() || contains_swaplock_marker(trimmed) {
            continue;
        }
        kept.push(trimmed);
    }
    if kept.is_empty() {
        return Some(None);
    }
    let joined = kept.join(" && ");
    if kept.len() == 1 {
        Some(Some(strip_outer_balancing_parens(&joined)))
    } else {
        Some(Some(joined))
    }
}
