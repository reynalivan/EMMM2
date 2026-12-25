use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::modules::automation::application::hotkeys::{
    canonicalize_3dmigoto_binding, tokenize_3dmigoto_binding,
};
use crate::modules::automation::application::keyviewer::models::KeyViewerPanel;
pub use crate::modules::automation::application::keyviewer::models::SourceKeyBinding;
use crate::modules::library::api::ini::cycles::{
    classify_key_role, is_game_listener_binding, is_generic_control_label,
    resolve_ini_control_label, KeyControlRole,
};
use crate::modules::library::api::ini::document::KeyBinding;
use crate::shared::errors::AppError;

use super::atomic::atomic_write;

const MAX_KEYBIND_BYTES: usize = 8 * 1024;
const MAX_KEYBIND_LINES: usize = 60;
const MAX_HEADING_BYTES: usize = 512;
const MAX_FOOTER_BYTES: usize = 256;
pub const MAX_KEYVIEWER_PAGES: usize = 8;
const NO_SWITCHER_KEY_MESSAGE: &str = "No switcher key on this mod";

#[derive(Debug, Clone, Copy, Default)]
pub struct KeybindTextOptions {
    pub compact: bool,
    pub skip_keyless: bool,
    pub show_cycle_summary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedKeybindConflict {
    pub canonical_key: String,
    pub display_binding: String,
    pub entries: Vec<String>,
}

/// Sanitize runtime overlay text to printable ASCII (`0x20..=0x7E` plus `\n`)
/// because `GIMI-Package`'s `TextPrinter.hlsl` drops bytes `>= 0x7F` while
/// still advancing cursor coordinates using out-of-bounds font lookups.
pub(crate) fn sanitize_overlay_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for character in input.chars() {
        match character {
            '\n' => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push('\n');
            }
            '\r' => {}
            '—' | '–' => out.push('-'),
            '…' => out.push_str("..."),
            '→' => out.push_str("->"),
            '←' => out.push_str("<-"),
            '↔' => out.push_str("<->"),
            '·' | '•' | '│' => out.push('|'),
            '“' | '”' => out.push('"'),
            '‘' | '’' => out.push('\''),
            '\u{FF01}'..='\u{FF5E}' => {
                if let Some(mapped) = char::from_u32(character as u32 - 0xFEE0) {
                    out.push(mapped);
                }
            }
            ' '..='~' => out.push(character),
            c if (c.is_control() || c.is_whitespace())
                && !out.ends_with(' ')
                && !out.ends_with('\n')
                && !out.is_empty() =>
            {
                out.push(' ');
            }
            _ => {}
        }
    }
    let mut collapsed = String::with_capacity(out.len());
    for line in out.split('\n') {
        if !collapsed.is_empty() {
            collapsed.push('\n');
        }
        let mut prev_space = false;
        for ch in line.trim().chars() {
            if ch == ' ' {
                if !prev_space {
                    collapsed.push(' ');
                    prev_space = true;
                }
            } else {
                collapsed.push(ch);
                prev_space = false;
            }
        }
    }
    collapsed
}

fn sanitize_label_or(value: &str, fallback: &str) -> String {
    let cleaned = sanitize_overlay_ascii(value);
    let single_line = cleaned.replace('\n', " ");
    let trimmed = single_line.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// The deterministic filename for one matching character's first page of text.
pub fn keybind_file_name(index: usize) -> String {
    format!("character_{index:03}.txt")
}

/// The deterministic filename for one matching character's page (`0`-indexed).
pub fn keybind_page_file_name(index: usize, page_index: usize) -> String {
    if page_index == 0 {
        keybind_file_name(index)
    } else {
        format!("character_{index:03}_p{page_index}.txt")
    }
}

const OPAQUE_VK_HINTS: &[(&str, &str)] = &[
    ("VK_OEM_1", ";"),
    ("VK_OEM_PLUS", "="),
    ("VK_OEM_COMMA", ","),
    ("VK_OEM_MINUS", "-"),
    ("VK_OEM_PERIOD", "."),
    ("VK_OEM_2", "/"),
    ("VK_OEM_3", "`"),
    ("VK_OEM_4", "["),
    ("VK_OEM_5", "\\"),
    ("VK_OEM_6", "]"),
    ("VK_OEM_7", "'"),
    ("VK_PRIOR", "PgUp"),
    ("VK_NEXT", "PgDn"),
    ("VK_BACK", "Bksp"),
    ("VK_CAPITAL", "Caps"),
    ("VK_SNAPSHOT", "PrtSc"),
    ("VK_MBUTTON", "MMB"),
    ("VK_RBUTTON", "RMB"),
    ("VK_XBUTTON1", "Mouse4"),
    ("VK_XBUTTON2", "Mouse5"),
];

const OVERLAY_VK_TOKENS: &[(&str, &str)] = &[
    ("LBUTTON", "LMB"),
    ("RBUTTON", "RMB"),
    ("MBUTTON", "MMB"),
    ("XBUTTON1", "M4"),
    ("XBUTTON2", "M5"),
    ("BACKSPACE", "Bksp"),
    ("CAPITAL", "Caps"),
    ("CAPSLOCK", "Caps"),
    ("ADD", "Num+"),
    ("SUBTRACT", "Num-"),
    ("MULTIPLY", "Num*"),
    ("DIVIDE", "Num/"),
    ("DECIMAL", "Num."),
    ("PGUP", "PgUp"),
    ("PGDN", "PgDn"),
    ("UP", "Up"),
    ("DOWN", "Down"),
    ("LEFT", "Left"),
    ("RIGHT", "Right"),
    ("RETURN", "Enter"),
    ("ESCAPE", "Esc"),
    ("SPACE", "Space"),
    ("TAB", "Tab"),
    ("DELETE", "Del"),
    ("INSERT", "Ins"),
    ("HOME", "Home"),
    ("END", "End"),
    ("XB_RIGHT_TRIGGER", "RT"),
    ("XB_LEFT_TRIGGER", "LT"),
    ("XB_RIGHT_SHOULDER", "RB"),
    ("XB_LEFT_SHOULDER", "LB"),
    ("XB_DPAD_UP", "D-Up"),
    ("XB_DPAD_DOWN", "D-Down"),
    ("XB_DPAD_LEFT", "D-Left"),
    ("XB_DPAD_RIGHT", "D-Right"),
    ("XB_LEFT_THUMB", "L3"),
    ("XB_RIGHT_THUMB", "R3"),
    ("XB_START", "Start"),
    ("XB_BACK", "Back"),
    ("XB_A", "A"),
    ("XB_B", "B"),
    ("XB_X", "X"),
    ("XB_Y", "Y"),
];

const OVERLAY_MODIFIERS: &[(&str, &str)] = &[
    ("CTRL", "Ctrl"),
    ("CONTROL", "Ctrl"),
    ("LCTRL", "LCtrl"),
    ("LCONTROL", "LCtrl"),
    ("RCTRL", "RCtrl"),
    ("RCONTROL", "RCtrl"),
    ("ALT", "Alt"),
    ("MENU", "Alt"),
    ("LALT", "LAlt"),
    ("LMENU", "LAlt"),
    ("RALT", "RAlt"),
    ("RMENU", "RAlt"),
    ("SHIFT", "Shift"),
    ("LSHIFT", "LShift"),
    ("RSHIFT", "RShift"),
];

fn lookup_token(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn opaque_vk_hint(main_token_upper: &str) -> Option<&'static str> {
    lookup_token(OPAQUE_VK_HINTS, main_token_upper)
}

fn clean_overlay_vk_token(main_token_upper: &str) -> Option<String> {
    if let Some(hint) = opaque_vk_hint(main_token_upper) {
        return Some(hint.to_string());
    }
    let stripped = main_token_upper
        .strip_prefix("VK_")
        .unwrap_or(main_token_upper);
    if let Some(label) = lookup_token(OVERLAY_VK_TOKENS, stripped) {
        return Some(label.to_string());
    }
    if let Some(digit) = stripped.strip_prefix("NUMPAD").filter(|s| s.len() == 1) {
        return Some(format!("Num{digit}"));
    }
    if main_token_upper.starts_with("VK_F")
        && stripped.len() >= 2
        && stripped[1..].chars().all(|c| c.is_ascii_digit())
    {
        return Some(stripped.to_string());
    }
    None
}

fn clean_overlay_modifier(token_upper: &str) -> Option<&'static str> {
    lookup_token(OVERLAY_MODIFIERS, token_upper)
}

fn format_clean_binding_for_overlay(raw: &str) -> String {
    let tokens = tokenize_3dmigoto_binding(raw);
    if tokens.is_empty() {
        return raw.trim().to_string();
    }
    let filtered: Vec<&str> = tokens
        .iter()
        .map(String::as_str)
        .filter(|tok| {
            !matches!(
                tok.to_ascii_uppercase().as_str(),
                "NO_MODIFIERS" | "NO_CTRL" | "NO_ALT" | "NO_SHIFT"
            )
        })
        .collect();
    let active = if filtered.is_empty() {
        tokens.iter().map(String::as_str).collect()
    } else {
        filtered
    };
    let mut formatted = Vec::with_capacity(active.len());
    let last_idx = active.len().saturating_sub(1);
    for (idx, token) in active.iter().enumerate() {
        let upper = token.to_ascii_uppercase();
        if idx < last_idx {
            if let Some(mod_label) = clean_overlay_modifier(&upper) {
                formatted.push(mod_label.to_string());
                continue;
            }
        }
        if let Some(clean_vk) = clean_overlay_vk_token(&upper) {
            formatted.push(clean_vk);
        } else if token.len() == 1 && token.chars().all(|c| c.is_ascii_alphabetic()) {
            formatted.push(upper);
        } else {
            formatted.push((*token).to_string());
        }
    }
    formatted.join("+")
}

fn format_binding_hint_for_overlay(raw: &str) -> String {
    let tokens = tokenize_3dmigoto_binding(raw);
    let Some(last) = tokens.last() else {
        return raw.to_string();
    };
    let upper = last.to_ascii_uppercase();
    if let Some(hint) = opaque_vk_hint(&upper) {
        format!("{raw} ({hint})")
    } else {
        raw.to_string()
    }
}

fn format_footer_page_key(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    let upper = trimmed.to_ascii_uppercase();
    match upper.as_str() {
        "VK_PRIOR" | "PRIOR" => "PGUP".to_string(),
        "VK_NEXT" | "NEXT" => "PGDN".to_string(),
        _ => {
            if let Some(hint) = opaque_vk_hint(&upper) {
                return hint.to_ascii_uppercase();
            }
            sanitize_label_or(&upper, fallback)
        }
    }
}

/// Detects duplicate canonical bindings (`key` and `back`) across all keybinds in `sources`.
pub fn detect_source_binding_conflicts(
    sources: &[SourceKeyBinding],
) -> Vec<DetectedKeybindConflict> {
    struct Bucket {
        display: String,
        owners: Vec<(usize, String)>,
    }
    let mut by_canonical: BTreeMap<String, Bucket> = BTreeMap::new();

    for (source_idx, source) in sources.iter().enumerate() {
        let mod_label = sanitize_label_or(&source.mod_name, "Mod");
        for keybind in &source.keybinds {
            if is_game_listener_binding(keybind) {
                continue;
            }
            let inferred = source
                .control_labels
                .get(&keybind.section_name.trim().to_ascii_lowercase())
                .map(String::as_str);
            let section_label = sanitize_label_or(
                &resolve_ini_control_label(&keybind.section_name, inferred),
                "Control",
            );
            for (kind, raw_opt) in [
                ("key", keybind.key.as_deref()),
                ("back", keybind.back.as_deref()),
            ] {
                let Some(raw) = raw_opt.map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let canonical = canonicalize_3dmigoto_binding(raw);
                if canonical.is_empty() {
                    continue;
                }
                let entry_label = format!("{mod_label} · {section_label} ({kind})");
                let bucket = by_canonical.entry(canonical).or_insert_with(|| Bucket {
                    display: raw.to_string(),
                    owners: Vec::new(),
                });
                bucket.owners.push((source_idx, entry_label));
            }
        }
    }

    by_canonical
        .into_iter()
        .filter(|(_, bucket)| bucket.owners.len() > 1)
        .map(|(canonical_key, bucket)| DetectedKeybindConflict {
            canonical_key,
            display_binding: bucket.display,
            entries: bucket.owners.into_iter().map(|(_, label)| label).collect(),
        })
        .collect()
}

fn binding_is_conflicting(raw: Option<&str>, conflicting: &HashSet<String>) -> bool {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(canonicalize_3dmigoto_binding)
        .is_some_and(|canon| conflicting.contains(&canon))
}

fn keybind_lines(
    keybind: &KeyBinding,
    show_section: bool,
    options: KeybindTextOptions,
    cycle_summary: Option<&str>,
    inferred_label: Option<&str>,
    conflicting_canonicals: &HashSet<String>,
) -> Vec<String> {
    let key_part = keybind
        .key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty());
    let back_part = keybind
        .back
        .as_deref()
        .map(str::trim)
        .filter(|back| !back.is_empty());
    if key_part.is_none() && back_part.is_none() {
        return Vec::new();
    }

    let binding_kind = keybind
        .binding_type
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase());
    let cycle_suffix = if options.show_cycle_summary {
        cycle_summary
            .map(sanitize_overlay_ascii)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(|s| format!(" {s}"))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let conflict_suffix = if binding_is_conflicting(key_part, conflicting_canonicals)
        || binding_is_conflicting(back_part, conflicting_canonicals)
    {
        " [CONFLICT]"
    } else {
        ""
    };

    let summary = if options.compact {
        let keys = [key_part, back_part]
            .into_iter()
            .flatten()
            .map(format_clean_binding_for_overlay)
            .filter(|k| !k.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        let key_display = if binding_kind.as_deref() == Some("hold") {
            format!("{keys} (Hold)")
        } else {
            keys
        };
        if show_section {
            let label = sanitize_label_or(
                &resolve_ini_control_label(&keybind.section_name, inferred_label),
                "Control",
            );
            format!("{key_display} : {label}{cycle_suffix}{conflict_suffix}")
        } else {
            format!("{key_display}{cycle_suffix}{conflict_suffix}")
        }
    } else {
        let mut parts = Vec::new();
        if let Some(key) = key_part {
            let label = match binding_kind.as_deref() {
                Some("toggle") => "Toggle",
                Some("hold") => "Hold",
                _ => "Key",
            };
            parts.push(format!("{label}: {}", format_binding_hint_for_overlay(key)));
        }
        if let Some(back) = back_part {
            parts.push(format!("Back: {}", format_binding_hint_for_overlay(back)));
        }
        let joined = parts.join(" | ");
        if show_section {
            let section_label = sanitize_label_or(
                &resolve_ini_control_label(&keybind.section_name, inferred_label),
                "Control",
            );
            format!("[{section_label}] {joined}{cycle_suffix}{conflict_suffix}")
        } else {
            format!("{joined}{cycle_suffix}{conflict_suffix}")
        }
    };

    vec![sanitize_overlay_ascii(&summary)]
}

fn truncate_utf8(value: &str, maximum_bytes: usize) -> String {
    if value.len() <= maximum_bytes {
        return value.to_string();
    }
    let suffix = "...";
    let available = maximum_bytes.saturating_sub(suffix.len());
    let mut end = 0;
    for character in value.chars() {
        let next_end = end + character.len_utf8();
        if next_end > available {
            break;
        }
        end = next_end;
    }
    format!("{}{suffix}", &value[..end])
}

fn append_with_limits(lines: &mut Vec<String>, candidates: Vec<String>, footer: &str) {
    let total = candidates.len();

    for (emitted, candidate) in candidates.into_iter().enumerate() {
        let existing_bytes = lines.iter().map(|line| line.len() + 1).sum::<usize>();
        let max_marker_len = 68;
        let reserved_bytes = footer.len() + 2 + max_marker_len + 1;
        let reserved_lines = 3;

        if lines.len() + reserved_lines >= MAX_KEYBIND_LINES
            || existing_bytes + candidate.len() + 1 + reserved_bytes > MAX_KEYBIND_BYTES
        {
            let skipped = total.saturating_sub(emitted);
            lines.push(format!(
                "... (truncated; +{skipped} more - open EMMM Ctrl+Shift+M)"
            ));
            break;
        }

        lines.push(candidate);
    }
}

const MAX_ALIGN_PAD: usize = 14;

fn compact_key_sort_key(clean_key: &str) -> (u8, String, u8) {
    let parts: Vec<&str> = clean_key.split('+').collect();
    let base = parts.last().copied().unwrap_or(clean_key);
    let mod_rank = match parts.len().saturating_sub(1) {
        0 => 0,
        1 => match parts[0] {
            "Alt" | "LAlt" | "RAlt" => 1,
            "Ctrl" | "LCtrl" | "RCtrl" => 2,
            "Shift" | "LShift" | "RShift" => 3,
            _ => 4,
        },
        _ => 4,
    };
    let mut chars = base.chars();
    let (group, norm) = if base.len() == 1 {
        let ch = chars.next().unwrap_or(' ');
        if ch.is_ascii_digit() {
            let digit_order = if ch == '0' {
                "99".to_string()
            } else {
                ch.to_string()
            };
            (0, digit_order)
        } else if ch.is_ascii_alphabetic() {
            (1, ch.to_ascii_uppercase().to_string())
        } else {
            (2, base.to_string())
        }
    } else {
        (3, base.to_ascii_uppercase())
    };
    (group, norm, mod_rank)
}

struct MergedBindingRow {
    section_key: String,
    section_name: String,
    primary_keys: Vec<String>,
    back_keys: Vec<String>,
    is_hold: bool,
    condition: Option<String>,
    is_conflict: bool,
    first_idx: usize,
}

fn clean_binding_token(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(format_clean_binding_for_overlay)
        .filter(|s| !s.is_empty())
}

fn merge_binding_rows(
    valid_bindings: &[&KeyBinding],
    conflicting_canonicals: &HashSet<String>,
) -> Vec<MergedBindingRow> {
    let mut merged: Vec<MergedBindingRow> = Vec::new();
    let mut by_section: BTreeMap<String, usize> = BTreeMap::new();

    for (idx, kb) in valid_bindings.iter().enumerate() {
        let section_key = kb.section_name.trim().to_ascii_lowercase();
        let clean_k = clean_binding_token(kb.key.as_deref());
        let clean_b = clean_binding_token(kb.back.as_deref());
        let is_hold = kb
            .binding_type
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("hold"));
        let is_conflict = !is_game_listener_binding(kb)
            && (binding_is_conflicting(kb.key.as_deref(), conflicting_canonicals)
                || binding_is_conflicting(kb.back.as_deref(), conflicting_canonicals));

        if let Some(&pos) = by_section.get(&section_key) {
            let entry = &mut merged[pos];
            if let Some(k) = clean_k {
                if !entry.primary_keys.contains(&k) {
                    entry.primary_keys.push(k);
                }
            }
            if let Some(b) = clean_b {
                if !entry.back_keys.contains(&b) {
                    entry.back_keys.push(b);
                }
            }
            entry.is_hold |= is_hold;
            entry.is_conflict |= is_conflict;
            continue;
        }

        let pos = merged.len();
        by_section.insert(section_key.clone(), pos);
        merged.push(MergedBindingRow {
            section_key,
            section_name: kb.section_name.clone(),
            primary_keys: clean_k.into_iter().collect(),
            back_keys: clean_b.into_iter().collect(),
            is_hold,
            condition: kb.condition.clone(),
            is_conflict,
            first_idx: idx,
        });
    }
    merged
}

fn binding_sort_key(row: &MergedBindingRow) -> (u8, String, u8) {
    row.primary_keys
        .first()
        .or_else(|| row.back_keys.first())
        .map(|k| compact_key_sort_key(k))
        .unwrap_or((3, String::new(), 0))
}

fn format_compact_source_lines(
    source: &SourceKeyBinding,
    valid_bindings: &[&KeyBinding],
    options: KeybindTextOptions,
    conflicting_canonicals: &HashSet<String>,
) -> Vec<String> {
    let merged = merge_binding_rows(valid_bindings, conflicting_canonicals);

    let show_section = merged.len() > 1;
    type KeybindTextSortRow = (
        KeyControlRole,
        (u8, String, u8),
        usize,
        String,
        String,
        String,
    );
    let mut rows: Vec<KeybindTextSortRow> = Vec::with_capacity(merged.len());
    let mut lock_hint_key: Option<String> = None;

    for entry in merged {
        let primary_joined = entry.primary_keys.join(", ");
        let back_joined = entry.back_keys.join(", ");
        let mut key_display = match (primary_joined.is_empty(), back_joined.is_empty()) {
            (false, true) => primary_joined.clone(),
            (true, false) => back_joined.clone(),
            (false, false) => format!("{primary_joined} | {back_joined}"),
            (true, true) => continue,
        };
        if entry.is_hold {
            key_display.push_str(" (Hold)");
        }
        let sort_base = binding_sort_key(&entry);
        let inferred = source
            .control_labels
            .get(&entry.section_key)
            .map(String::as_str);
        let cycle_suffix = if options.show_cycle_summary {
            source
                .cycle_summaries
                .get(&entry.section_key)
                .map(|s| sanitize_overlay_ascii(s))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .map(|s| format!(" {s}"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let conflict_suffix = if entry.is_conflict { " [CONFLICT]" } else { "" };

        let resolved_label = if !show_section {
            let stripped = crate::modules::library::api::ini::cycles::format_ini_control_label(
                &entry.section_name,
            );
            if is_generic_control_label(&stripped) && inferred.is_none() {
                "Variant".to_string()
            } else {
                String::new()
            }
        } else {
            sanitize_label_or(
                &resolve_ini_control_label(&entry.section_name, inferred),
                "Control",
            )
        };

        let role = classify_key_role(
            &entry.section_name,
            &resolved_label,
            entry.condition.as_deref(),
        );
        if role == KeyControlRole::Lock && lock_hint_key.is_none() && !primary_joined.is_empty() {
            lock_hint_key = Some(primary_joined.clone());
        }
        let tag = match role {
            KeyControlRole::Lock if !resolved_label.to_ascii_lowercase().contains("lock") => {
                " (Lock)"
            }
            KeyControlRole::Reset if !resolved_label.to_ascii_lowercase().contains("reset") => {
                " (Reset)"
            }
            KeyControlRole::Help if !resolved_label.to_ascii_lowercase().contains("help") => {
                " (Help)"
            }
            _ => "",
        };
        let tail = if resolved_label.is_empty() {
            format!("{cycle_suffix}{conflict_suffix}")
        } else {
            format!("{resolved_label}{tag}{cycle_suffix}{conflict_suffix}")
        };
        let sanitized_key = sanitize_overlay_ascii(&key_display);
        rows.push((
            role,
            sort_base,
            entry.first_idx,
            sanitized_key,
            resolved_label,
            tail,
        ));
    }

    rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    let has_labels = rows.iter().any(|(_, _, _, _, lbl, _)| !lbl.is_empty());
    let align_width = if has_labels && rows.len() > 1 {
        rows.iter()
            .map(|(_, _, _, k, _, _)| k.chars().count())
            .max()
            .unwrap_or(0)
            .min(MAX_ALIGN_PAD)
    } else {
        0
    };

    let mut out = Vec::new();
    if source.has_lock_guard {
        if let Some(lk) = lock_hint_key {
            out.push(format!("Note: Unlock with {lk}"));
        } else {
            out.push("Note: Mod uses lock toggle".to_string());
        }
    }

    for (_, _, _, key_col, lbl, tail) in rows {
        if lbl.is_empty() {
            out.push(format!("{key_col}{tail}"));
        } else {
            let pad = align_width.saturating_sub(key_col.chars().count());
            out.push(format!("{key_col}{} : {tail}", " ".repeat(pad)));
        }
    }

    if source.has_builtin_hud {
        if let Some(ref hk) = source.help_key {
            let clean_help = sanitize_overlay_ascii(&format_clean_binding_for_overlay(hk));
            if !clean_help.is_empty() {
                out.push(format!("Mod menu: {clean_help}"));
            }
        } else {
            out.push("Note: Has built-in HUD".to_string());
        }
    }

    out
}

fn build_candidate_lines(sources: &[SourceKeyBinding], options: KeybindTextOptions) -> Vec<String> {
    let empty_conflicts = HashSet::new();
    let conflicting_canonicals: HashSet<String> = detect_source_binding_conflicts(sources)
        .into_iter()
        .map(|c| c.canonical_key)
        .collect();
    let active_sources: Vec<&SourceKeyBinding> = if options.skip_keyless {
        sources
            .iter()
            .filter(|source| {
                source.keybinds.iter().any(|kb| {
                    !keybind_lines(kb, false, options, None, None, &empty_conflicts).is_empty()
                })
            })
            .collect()
    } else {
        sources.iter().collect()
    };

    let source_count = active_sources.len();
    if active_sources.is_empty() {
        vec![NO_SWITCHER_KEY_MESSAGE.to_string()]
    } else {
        active_sources
            .into_iter()
            .enumerate()
            .flat_map(|(source_idx, source)| {
                let valid_bindings: Vec<&KeyBinding> = source
                    .keybinds
                    .iter()
                    .filter(|kb| {
                        !keybind_lines(kb, false, options, None, None, &empty_conflicts).is_empty()
                    })
                    .collect();
                let mut binding_lines = if options.compact {
                    format_compact_source_lines(
                        source,
                        &valid_bindings,
                        options,
                        &conflicting_canonicals,
                    )
                } else {
                    let show_section = valid_bindings.len() > 1;
                    valid_bindings
                        .into_iter()
                        .flat_map(|keybind| {
                            let section_key = keybind.section_name.trim().to_ascii_lowercase();
                            let cycle_summary =
                                source.cycle_summaries.get(&section_key).map(String::as_str);
                            let inferred_label =
                                source.control_labels.get(&section_key).map(String::as_str);
                            keybind_lines(
                                keybind,
                                show_section,
                                options,
                                cycle_summary,
                                inferred_label,
                                &conflicting_canonicals,
                            )
                        })
                        .collect::<Vec<_>>()
                };
                let mut source_lines = Vec::new();
                if source_count > 1 {
                    let fallback = format!("Mod #{}", source_idx + 1);
                    let mod_name = sanitize_label_or(&source.mod_name, &fallback);
                    source_lines.push(format!("[Mod: {mod_name}]"));
                }
                if binding_lines.is_empty() {
                    source_lines.push(NO_SWITCHER_KEY_MESSAGE.to_string());
                } else {
                    source_lines.append(&mut binding_lines);
                }
                source_lines
            })
            .collect::<Vec<_>>()
    }
}

fn header_lines_for(object_name: &str) -> Vec<String> {
    let heading = truncate_utf8(
        &sanitize_label_or(object_name, "Character"),
        MAX_HEADING_BYTES,
    );
    vec![
        heading.clone(),
        "-".repeat(heading.chars().count().clamp(10, MAX_HEADING_BYTES)),
    ]
}

fn single_page_footer(toggle_overlay_key: &str) -> String {
    let clean_key = sanitize_label_or(&toggle_overlay_key.to_uppercase(), "F7");
    truncate_utf8(&format!("[{clean_key}] Toggle Overlay"), MAX_FOOTER_BYTES)
}

fn paged_footer(
    toggle_overlay_key: &str,
    page_prev_key: &str,
    page_next_key: &str,
    page: usize,
    total_pages: usize,
) -> String {
    let clean_key = sanitize_label_or(&toggle_overlay_key.to_uppercase(), "F7");
    let clean_prev = format_footer_page_key(page_prev_key, "PGUP");
    let clean_next = format_footer_page_key(page_next_key, "PGDN");
    truncate_utf8(
        &format!("[{clean_key}] Toggle | [{clean_prev}/{clean_next}] Page {page}/{total_pages}"),
        MAX_FOOTER_BYTES,
    )
}

/// Generate keybind text for one character. Keys are copied directly from the
/// parsed INI; no binding type or modifier is inferred or rewritten.
pub fn generate_keybind_text(
    object_name: &str,
    sources: &[SourceKeyBinding],
    toggle_overlay_key: &str,
) -> String {
    generate_keybind_text_with_options(
        object_name,
        sources,
        toggle_overlay_key,
        KeybindTextOptions::default(),
    )
}

/// Generate single-page keybind text with display formatting options.
pub fn generate_keybind_text_with_options(
    object_name: &str,
    sources: &[SourceKeyBinding],
    toggle_overlay_key: &str,
    options: KeybindTextOptions,
) -> String {
    let mut lines = header_lines_for(object_name);
    let footer = single_page_footer(toggle_overlay_key);
    let candidates = build_candidate_lines(sources, options);

    append_with_limits(&mut lines, candidates, &footer);
    lines.push(String::new());
    lines.push(footer);
    lines.join("\n")
}

/// Generate up to `MAX_KEYVIEWER_PAGES` pages of ASCII-safe keybind text so
/// characters with many bindings can flip pages in-game.
pub fn generate_keybind_pages_with_options(
    object_name: &str,
    sources: &[SourceKeyBinding],
    toggle_overlay_key: &str,
    options: KeybindTextOptions,
) -> Vec<String> {
    generate_keybind_pages_with_config(
        object_name,
        sources,
        toggle_overlay_key,
        "VK_PRIOR",
        "VK_NEXT",
        options,
    )
}

/// Generate up to `MAX_KEYVIEWER_PAGES` pages using custom previous/next page keys.
pub fn generate_keybind_pages_with_config(
    object_name: &str,
    sources: &[SourceKeyBinding],
    toggle_overlay_key: &str,
    page_prev_key: &str,
    page_next_key: &str,
    options: KeybindTextOptions,
) -> Vec<String> {
    let header = header_lines_for(object_name);
    let single_footer = single_page_footer(toggle_overlay_key);
    let candidates = build_candidate_lines(sources, options);

    // Fast path: check if everything fits on 1 page without truncation.
    let max_marker_len = 68;
    let single_reserved_bytes = single_footer.len() + 2 + max_marker_len + 1;
    let mut single_bytes = header.iter().map(|l| l.len() + 1).sum::<usize>();
    let mut single_lines = header.len();
    let fits_single_page = candidates.iter().all(|candidate| {
        single_lines += 1;
        single_bytes += candidate.len() + 1;
        single_lines + 3 < MAX_KEYBIND_LINES
            && single_bytes + single_reserved_bytes <= MAX_KEYBIND_BYTES
    });
    if fits_single_page {
        let mut lines = header;
        lines.extend(candidates);
        lines.push(String::new());
        lines.push(single_footer);
        return vec![lines.join("\n")];
    }

    let worst_footer_len = paged_footer(
        toggle_overlay_key,
        page_prev_key,
        page_next_key,
        MAX_KEYVIEWER_PAGES,
        MAX_KEYVIEWER_PAGES,
    )
    .len();
    let reserved_bytes = worst_footer_len + 2 + max_marker_len + 1;
    let reserved_lines = 3;

    let mut page_bodies: Vec<(Vec<String>, usize)> = Vec::new();
    let mut cursor = 0usize;
    let total = candidates.len();

    while cursor < total && page_bodies.len() < MAX_KEYVIEWER_PAGES {
        let mut body = Vec::new();
        let mut line_count = header.len();
        let mut byte_count = header.iter().map(|l| l.len() + 1).sum::<usize>();
        let is_last_possible_page = page_bodies.len() + 1 == MAX_KEYVIEWER_PAGES;

        while cursor < total {
            let candidate = &candidates[cursor];
            let next_lines = line_count + 1;
            let next_bytes = byte_count + candidate.len() + 1;
            if next_lines + reserved_lines >= MAX_KEYBIND_LINES
                || next_bytes + reserved_bytes > MAX_KEYBIND_BYTES
            {
                if body.is_empty() {
                    // Always emit at least one truncated line per page to avoid infinite loop.
                    body.push(truncate_utf8(candidate, MAX_KEYBIND_BYTES / 2));
                    cursor += 1;
                }
                break;
            }
            body.push(candidate.clone());
            line_count = next_lines;
            byte_count = next_bytes;
            cursor += 1;
        }

        let remaining = if is_last_possible_page {
            total.saturating_sub(cursor)
        } else {
            0
        };
        page_bodies.push((body, remaining));
    }

    let total_pages = page_bodies.len().max(1);
    page_bodies
        .into_iter()
        .enumerate()
        .map(|(idx, (body, remaining))| {
            let mut lines = header.clone();
            lines.extend(body);
            if remaining > 0 {
                lines.push(format!(
                    "... (truncated; +{remaining} more - open EMMM Ctrl+Shift+M)"
                ));
            }
            lines.push(String::new());
            lines.push(paged_footer(
                toggle_overlay_key,
                page_prev_key,
                page_next_key,
                idx + 1,
                total_pages,
            ));
            lines.join("\n")
        })
        .collect()
}

/// Generate and write one deterministic text file for every matched object.
pub fn write_keybind_files(
    output_dir: &Path,
    panels: &[KeyViewerPanel],
    overlay_toggle_key: &str,
) -> Result<Vec<PathBuf>, AppError> {
    write_keybind_files_with_options(
        output_dir,
        panels,
        overlay_toggle_key,
        KeybindTextOptions::default(),
    )
}

/// Generate and write deterministic text files using formatting options.
pub fn write_keybind_files_with_options(
    output_dir: &Path,
    panels: &[KeyViewerPanel],
    overlay_toggle_key: &str,
    options: KeybindTextOptions,
) -> Result<Vec<PathBuf>, AppError> {
    write_keybind_files_with_config(
        output_dir,
        panels,
        overlay_toggle_key,
        "VK_PRIOR",
        "VK_NEXT",
        options,
    )
}

/// Generate and write deterministic text files using formatting options and custom page keys.
pub fn write_keybind_files_with_config(
    output_dir: &Path,
    panels: &[KeyViewerPanel],
    overlay_toggle_key: &str,
    page_prev_key: &str,
    page_next_key: &str,
    options: KeybindTextOptions,
) -> Result<Vec<PathBuf>, AppError> {
    let mut written_files = Vec::new();

    for (index, panel) in panels.iter().enumerate() {
        let pages = generate_keybind_pages_with_config(
            &panel.match_result.object_name,
            &panel.sources,
            overlay_toggle_key,
            page_prev_key,
            page_next_key,
            options,
        );
        for (page_index, content) in pages.iter().enumerate() {
            let file_path = output_dir.join(keybind_page_file_name(index, page_index));
            atomic_write(&file_path, content)?;
            written_files.push(file_path);
        }
    }

    Ok(written_files)
}

pub const MAX_CARD_ITEMS_PER_PAGE: usize = 14;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum KeyViewerCardItem {
    ModHeader {
        name: String,
    },
    Note {
        text: String,
        is_lock_notice: bool,
    },
    Binding {
        primary_keys: Vec<String>,
        back_keys: Vec<String>,
        is_hold: bool,
        label: String,
        role: KeyControlRole,
        cycle_summary: Option<String>,
        is_conflict: bool,
    },
    Empty {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyViewerCardPage {
    pub title: String,
    pub items: Vec<KeyViewerCardItem>,
    pub toggle_key: String,
    pub page_prev_key: String,
    pub page_next_key: String,
    pub page: usize,
    pub total_pages: usize,
}

fn build_unicode_card_items(
    sources: &[SourceKeyBinding],
    options: KeybindTextOptions,
) -> Vec<KeyViewerCardItem> {
    let conflicting_canonicals: HashSet<String> = detect_source_binding_conflicts(sources)
        .into_iter()
        .map(|c| c.canonical_key)
        .collect();
    let active_sources: Vec<&SourceKeyBinding> = sources
        .iter()
        .filter(|source| {
            !options.skip_keyless
                || source.keybinds.iter().any(|kb| {
                    kb.key.as_deref().is_some_and(|k| !k.trim().is_empty())
                        || kb.back.as_deref().is_some_and(|b| !b.trim().is_empty())
                })
        })
        .collect();
    if active_sources.is_empty() {
        return vec![KeyViewerCardItem::Empty {
            message: NO_SWITCHER_KEY_MESSAGE.to_string(),
        }];
    }

    let source_count = active_sources.len();
    let mut items = Vec::new();
    for (source_idx, source) in active_sources.iter().enumerate() {
        if source_count > 1 {
            let trimmed_mod = source.mod_name.trim();
            items.push(KeyViewerCardItem::ModHeader {
                name: if trimmed_mod.is_empty() {
                    format!("Mod #{}", source_idx + 1)
                } else {
                    trimmed_mod.to_string()
                },
            });
        }

        let valid_bindings: Vec<&KeyBinding> = source
            .keybinds
            .iter()
            .filter(|kb| {
                kb.key.as_deref().is_some_and(|k| !k.trim().is_empty())
                    || kb.back.as_deref().is_some_and(|b| !b.trim().is_empty())
            })
            .collect();
        if valid_bindings.is_empty() {
            items.push(KeyViewerCardItem::Empty {
                message: NO_SWITCHER_KEY_MESSAGE.to_string(),
            });
            continue;
        }

        let merged = merge_binding_rows(&valid_bindings, &conflicting_canonicals);

        let single_generic = merged.len() == 1;
        type CardSortRow = (KeyControlRole, (u8, String, u8), usize, KeyViewerCardItem);
        let mut sorted: Vec<CardSortRow> = Vec::with_capacity(merged.len());
        let mut lock_key: Option<String> = None;

        for row in merged {
            let inferred = source
                .control_labels
                .get(&row.section_key)
                .map(String::as_str);
            let stripped = crate::modules::library::api::ini::cycles::format_ini_control_label(
                &row.section_name,
            );
            let label =
                if single_generic && is_generic_control_label(&stripped) && inferred.is_none() {
                    "Variant".to_string()
                } else {
                    resolve_ini_control_label(&row.section_name, inferred)
                };
            let role = classify_key_role(&row.section_name, &label, row.condition.as_deref());
            if role == KeyControlRole::Lock && lock_key.is_none() {
                lock_key = row.primary_keys.first().cloned();
            }
            let sort_base = binding_sort_key(&row);
            let cycle_summary = if options.show_cycle_summary {
                source.cycle_summaries.get(&row.section_key).cloned()
            } else {
                None
            };
            sorted.push((
                role,
                sort_base,
                row.first_idx,
                KeyViewerCardItem::Binding {
                    primary_keys: row.primary_keys,
                    back_keys: row.back_keys,
                    is_hold: row.is_hold,
                    label,
                    role,
                    cycle_summary,
                    is_conflict: row.is_conflict,
                },
            ));
        }

        sorted.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });

        if source.has_lock_guard {
            let text = match lock_key {
                Some(k) => format!("Unlock: {k}"),
                None => "Locked by mod toggle".to_string(),
            };
            items.push(KeyViewerCardItem::Note {
                text,
                is_lock_notice: true,
            });
        }
        for (_, _, _, item) in sorted {
            items.push(item);
        }
        if source.has_builtin_hud {
            let text = match source.help_key.as_deref() {
                Some(hk) => {
                    let clean = format_clean_binding_for_overlay(hk);
                    if clean.is_empty() {
                        "Has built-in HUD".to_string()
                    } else {
                        format!("Mod menu: {clean}")
                    }
                }
                None => "Has built-in HUD".to_string(),
            };
            items.push(KeyViewerCardItem::Note {
                text,
                is_lock_notice: false,
            });
        }
    }
    items
}

/// Builds paginated Unicode-preserving card view models for `card_image` rendering.
pub fn build_keyviewer_card_pages(
    object_name: &str,
    sources: &[SourceKeyBinding],
    toggle_overlay_key: &str,
    page_prev_key: &str,
    page_next_key: &str,
    options: KeybindTextOptions,
) -> Vec<KeyViewerCardPage> {
    let title = {
        let trimmed = object_name.trim();
        if trimmed.is_empty() {
            "Character".to_string()
        } else {
            trimmed.to_string()
        }
    };
    let toggle_key = {
        let trimmed = toggle_overlay_key.trim();
        if trimmed.is_empty() {
            "F7".to_string()
        } else {
            trimmed.to_ascii_uppercase()
        }
    };
    let prev_key = format_footer_page_key(page_prev_key, "PGUP");
    let next_key = format_footer_page_key(page_next_key, "PGDN");

    let all_items = build_unicode_card_items(sources, options);
    let mut chunks: Vec<Vec<KeyViewerCardItem>> = all_items
        .chunks(MAX_CARD_ITEMS_PER_PAGE)
        .take(MAX_KEYVIEWER_PAGES)
        .map(|chunk| chunk.to_vec())
        .collect();
    if chunks.is_empty() {
        chunks.push(vec![KeyViewerCardItem::Empty {
            message: NO_SWITCHER_KEY_MESSAGE.to_string(),
        }]);
    }
    let total_pages = chunks.len();
    chunks
        .into_iter()
        .enumerate()
        .map(|(idx, items)| KeyViewerCardPage {
            title: title.clone(),
            items,
            toggle_key: toggle_key.clone(),
            page_prev_key: prev_key.clone(),
            page_next_key: next_key.clone(),
            page: idx + 1,
            total_pages,
        })
        .collect()
}
