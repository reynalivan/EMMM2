//! Byte-level key rebinding for `[Key*]` `type = cycle` sections.
//!
//! Only the value slice of `key = ...` lines inside matching `[Key*]` sections
//! is replaced, so original encoding, BOM, line endings, whitespace, and inline
//! comments stay byte-for-byte intact.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::modules::library::application::ini::write::backup_path_for;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::shared_read::read_bytes_shared;
use crate::shared::errors::AppError;

const MAX_REKEY_INI_BYTES: u64 = 2 * 1024 * 1024;
const PLAIN_MODIFIERS: &[&str] = &["ctrl", "shift", "alt", "win"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct RekeyCycleResult {
    pub var_name: String,
    pub old_key: Option<String>,
    pub new_key: String,
    pub changed_files: Vec<String>,
    pub skipped_already_set: bool,
}

fn map_friendly_key_token(lower: &str) -> Option<String> {
    let mapped = match lower {
        "ctrl" | "ctl" | "control" => "ctrl",
        "shift" => "shift",
        "alt" => "alt",
        "win" | "windows" => "win",
        "tab" => "VK_TAB",
        "enter" | "return" => "VK_RETURN",
        "esc" | "escape" => "VK_ESCAPE",
        "space" | "spacebar" => "VK_SPACE",
        "backspace" => "VK_BACK",
        "caps" | "capslock" => "VK_CAPITAL",
        "numlock" => "VK_NUMLOCK",
        "scrolllock" => "VK_SCROLL",
        "pause" | "break" => "VK_PAUSE",
        "printscreen" | "prtsc" => "VK_SNAPSHOT",
        "up" => "VK_UP",
        "down" => "VK_DOWN",
        "left" => "VK_LEFT",
        "right" => "VK_RIGHT",
        "pageup" | "pgup" => "VK_PRIOR",
        "pagedown" | "pgdn" => "VK_NEXT",
        "insert" | "ins" => "VK_INSERT",
        "delete" | "del" => "VK_DELETE",
        "home" => "VK_HOME",
        "end" => "VK_END",
        "minus" | "-" => "VK_OEM_MINUS",
        "plus" | "=" => "VK_OEM_PLUS",
        "comma" | "," => "VK_OEM_COMMA",
        "period" | "." | "dot" => "VK_OEM_PERIOD",
        "slash" | "/" => "VK_OEM_2",
        "semicolon" | ";" => "VK_OEM_1",
        "quote" | "'" => "VK_OEM_7",
        "backquote" | "`" => "VK_OEM_3",
        "backslash" | "\\" => "VK_OEM_5",
        "lbracket" | "[" => "VK_OEM_4",
        "rbracket" | "]" => "VK_OEM_6",
        "multiply" => "VK_MULTIPLY",
        "add" => "VK_ADD",
        "subtract" => "VK_SUBTRACT",
        "decimal" => "VK_DECIMAL",
        "divide" => "VK_DIVIDE",
        "mouse1" | "lbutton" => "VK_LBUTTON",
        "mouse2" | "rbutton" => "VK_RBUTTON",
        "mouse3" | "mbutton" => "VK_MBUTTON",
        "mouse4" | "xbutton1" => "VK_XBUTTON1",
        "mouse5" | "xbutton2" => "VK_XBUTTON2",
        _ => {
            if let Some(rest) = lower.strip_prefix('f') {
                if let Ok(num) = rest.parse::<u8>() {
                    if (1..=24).contains(&num) {
                        return Some(format!("VK_F{num}"));
                    }
                }
            }
            if let Some(rest) = lower.strip_prefix("numpad") {
                if let Ok(num) = rest.parse::<u8>() {
                    if num <= 9 {
                        return Some(format!("VK_NUMPAD{num}"));
                    }
                }
            }
            return None;
        }
    };
    Some(mapped.to_string())
}

/// Parse user-friendly chord text (e.g. `"ctrl a"`, `"shift+f1"`, `"mouse4"`, `"VK_UP"`)
/// into the canonical 3DMigoto `key = ...` representation.
pub fn parse_key_input(input: &str) -> Result<String, AppError> {
    let tokens: Vec<&str> = input
        .split(|c: char| c.is_whitespace() || c == '+')
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Err(AppError::Validation(
            "Key binding cannot be empty (example: 'ctrl a' or 'shift f1').".to_string(),
        ));
    }

    let mut out = Vec::with_capacity(tokens.len());
    for raw in tokens {
        let lower = raw.to_ascii_lowercase();
        if lower.starts_with("vk_") {
            out.push(lower.to_ascii_uppercase());
            continue;
        }
        if lower.starts_with("0x")
            && lower.len() > 2
            && lower[2..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            out.push(lower);
            continue;
        }
        if let Some(mapped) = map_friendly_key_token(&lower) {
            out.push(mapped);
            continue;
        }
        if lower.len() == 1 && lower.bytes().all(|b| b.is_ascii_alphanumeric()) {
            out.push(lower);
            continue;
        }
        return Err(AppError::Validation(format!(
            "Unrecognized key token '{raw}'. Examples: ctrl a, shift f1, numpad0, mouse4, VK_CAPITAL."
        )));
    }

    if out
        .iter()
        .all(|token| PLAIN_MODIFIERS.contains(&token.as_str()))
    {
        return Err(AppError::Validation(
            "Modifier-only key binding is not valid; include a primary key (e.g. 'ctrl a')."
                .to_string(),
        ));
    }

    Ok(out.join(" "))
}

fn parse_section_header(trimmed: &[u8]) -> Option<&[u8]> {
    let rest = trimmed.strip_prefix(b"[")?;
    let end = rest.iter().position(|&b| b == b']')?;
    Some(rest[..end].trim_ascii())
}

fn is_key_section_name(name: &[u8]) -> bool {
    name.len() >= 3 && name[..3].eq_ignore_ascii_case(b"key")
}

fn line_declares_var(trimmed: &[u8], target_var: &str) -> bool {
    if !trimmed.starts_with(b"$") {
        return false;
    }
    let Some(eq_pos) = trimmed.iter().position(|&b| b == b'=') else {
        return false;
    };
    let lhs = trimmed[..eq_pos].trim_ascii();
    lhs.eq_ignore_ascii_case(target_var.as_bytes())
}

fn trim_ascii_whitespace(slice: &[u8]) -> &[u8] {
    let start = slice
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(slice.len());
    let end = slice
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |idx| idx + 1);
    &slice[start..end]
}

fn key_value_byte_span(line_start: usize, line: &[u8]) -> Option<(usize, usize, String)> {
    let eq_rel = line.iter().position(|&b| b == b'=')?;
    let lhs = trim_ascii_whitespace(&line[..eq_rel]);
    if !lhs.eq_ignore_ascii_case(b"key") {
        return None;
    }
    let after_eq = &line[eq_rel + 1..];
    let comment_rel = after_eq
        .iter()
        .position(|&b| b == b';' || b == b'#')
        .unwrap_or(after_eq.len());
    let value_region = &after_eq[..comment_rel];
    let leading_ws = value_region.iter().position(|b| !b.is_ascii_whitespace())?;
    let trailing_end = value_region
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(leading_ws, |idx| idx + 1);
    if trailing_end <= leading_ws {
        return None;
    }
    let start = line_start + eq_rel + 1 + leading_ws;
    let end = line_start + eq_rel + 1 + trailing_end;
    let old = String::from_utf8_lossy(&value_region[leading_ws..trailing_end]).to_string();
    Some((start, end, old))
}

fn has_utf16_bom(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF])
}

/// Replace `key = ...` byte spans in-place inside `[Key*]` `type = cycle` sections
/// that declare `var_name`. Returns `(updated_bytes, matched_span_count, first_old_key)`.
pub fn rekey_cycle_var_bytes(
    data: &[u8],
    var_name: &str,
    new_key_raw: &str,
) -> (Vec<u8>, usize, Option<String>) {
    if has_utf16_bom(data) {
        return (data.to_vec(), 0, None);
    }
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut matched_spans = 0usize;
    let mut first_old: Option<String> = None;

    let mut in_key_section = false;
    let mut is_cycle = false;
    let mut declares_var = false;
    let mut sec_spans: Vec<(usize, usize, String)> = Vec::new();

    let flush = |in_key: bool,
                 cycle: bool,
                 has_var: bool,
                 spans: &mut Vec<(usize, usize, String)>,
                 out_edits: &mut Vec<(usize, usize, String)>,
                 matched: &mut usize,
                 old_slot: &mut Option<String>| {
        if in_key && cycle && has_var {
            for (s, e, old) in spans.drain(..) {
                *matched += 1;
                if old_slot.is_none() {
                    *old_slot = Some(old.clone());
                }
                if old != new_key_raw {
                    out_edits.push((s, e, old));
                }
            }
        } else {
            spans.clear();
        }
    };

    let mut pos = 0usize;
    while pos < data.len() {
        let line_len = data[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(data.len() - pos, |idx| idx + 1);
        let line = &data[pos..pos + line_len];
        let trimmed = trim_ascii_whitespace(line);

        if let Some(sec_name) = parse_section_header(trimmed) {
            flush(
                in_key_section,
                is_cycle,
                declares_var,
                &mut sec_spans,
                &mut edits,
                &mut matched_spans,
                &mut first_old,
            );
            in_key_section = is_key_section_name(sec_name);
            is_cycle = false;
            declares_var = false;
        } else if in_key_section {
            if let Some(span) = key_value_byte_span(pos, line) {
                sec_spans.push(span);
            } else if let Some(eq_rel) = trimmed.iter().position(|&b| b == b'=') {
                let lhs = trim_ascii_whitespace(&trimmed[..eq_rel]);
                if lhs.eq_ignore_ascii_case(b"type") {
                    let after_eq = &trimmed[eq_rel + 1..];
                    let comment_pos = after_eq
                        .iter()
                        .position(|&b| b == b';' || b == b'#')
                        .unwrap_or(after_eq.len());
                    let rhs = trim_ascii_whitespace(&after_eq[..comment_pos]);
                    if rhs.windows(5).any(|w| w.eq_ignore_ascii_case(b"cycle")) {
                        is_cycle = true;
                    }
                } else if line_declares_var(trimmed, var_name) {
                    declares_var = true;
                }
            }
        }

        pos += line_len;
    }

    flush(
        in_key_section,
        is_cycle,
        declares_var,
        &mut sec_spans,
        &mut edits,
        &mut matched_spans,
        &mut first_old,
    );

    if edits.is_empty() {
        return (data.to_vec(), matched_spans, first_old);
    }

    edits.sort_by_key(|(start, _, _)| *start);
    let new_bytes = new_key_raw.as_bytes();
    let mut out = Vec::with_capacity(data.len() + edits.len() * new_bytes.len());
    let mut cursor = 0usize;
    for (start, end, _) in edits {
        out.extend_from_slice(&data[cursor..start]);
        out.extend_from_slice(new_bytes);
        cursor = end;
    }
    out.extend_from_slice(&data[cursor..]);
    (out, matched_spans, first_old)
}

/// Rebind `var_name` across all enabled `.ini` files inside `mod_root`.
/// Creates a `.bak` backup beside each modified file before atomic write.
pub fn rekey_cycle_var_in_mod(
    mod_root: &Path,
    var_name: &str,
    key_input: &str,
) -> Result<RekeyCycleResult, AppError> {
    let trimmed_var = var_name.trim();
    if !trimmed_var.starts_with('$') || trimmed_var.len() < 2 {
        return Err(AppError::Validation(format!(
            "Invalid cycle variable name '{var_name}' (must start with '$')."
        )));
    }
    let new_key = parse_key_input(key_input)?;

    let mut total_matched = 0usize;
    let mut first_old: Option<String> = None;
    let mut changed_files = Vec::new();

    for entry in WalkDir::new(mod_root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            if name.eq_ignore_ascii_case("desktop.ini") {
                return false;
            }
            if e.depth() > 0 && is_disabled_folder(&name) {
                return false;
            }
            true
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy();
        if is_disabled_folder(&file_name) {
            continue;
        }
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        if meta.len() > MAX_REKEY_INI_BYTES {
            continue;
        }

        let data = read_bytes_shared(path, Some(MAX_REKEY_INI_BYTES))?;
        let (updated, matched, old_key) = rekey_cycle_var_bytes(&data, trimmed_var, &new_key);
        total_matched += matched;
        if first_old.is_none() {
            first_old = old_key;
        }
        if updated != data {
            let backup_path = backup_path_for(path)?;
            if !backup_path.exists() {
                fs::copy(path, &backup_path)?;
            }
            atomic_write(path, &updated)?;
            let rel = path
                .strip_prefix(mod_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            changed_files.push(rel);
        }
    }

    if total_matched == 0 {
        return Err(AppError::Validation(format!(
            "No [Key*] type = cycle binding found for variable '{trimmed_var}'."
        )));
    }

    Ok(RekeyCycleResult {
        var_name: trimmed_var.to_string(),
        old_key: first_old,
        new_key,
        skipped_already_set: changed_files.is_empty(),
        changed_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parse_key_input_maps_friendly_aliases_and_rejects_modifiers_only() {
        assert_eq!(parse_key_input("ctrl a").unwrap(), "ctrl a");
        assert_eq!(parse_key_input("shift+f1").unwrap(), "shift VK_F1");
        assert_eq!(parse_key_input("mouse4").unwrap(), "VK_XBUTTON1");
        assert_eq!(parse_key_input("numpad0").unwrap(), "VK_NUMPAD0");
        assert_eq!(parse_key_input("vk_up").unwrap(), "VK_UP");
        assert!(parse_key_input("").is_err());
        assert!(parse_key_input("ctrl alt").is_err());
        assert!(parse_key_input("notakey").is_err());
    }

    #[test]
    fn rekey_cycle_var_preserves_crlf_comments_and_other_sections() {
        let original = b"[KeyOther]\r\nkey = alt x\r\ntype = cycle\r\n$other = 0,1\r\n\r\n[KeySwap]\r\nkey = ctrl z ; toggle outfit\r\ntype = cycle\r\n$swap = 0,1,2\r\n";
        let (updated, matched, old) = rekey_cycle_var_bytes(original, "$swap", "shift VK_F2");
        assert_eq!(matched, 1);
        assert_eq!(old.as_deref(), Some("ctrl z"));
        let expected = b"[KeyOther]\r\nkey = alt x\r\ntype = cycle\r\n$other = 0,1\r\n\r\n[KeySwap]\r\nkey = shift VK_F2 ; toggle outfit\r\ntype = cycle\r\n$swap = 0,1,2\r\n";
        assert_eq!(updated, expected);
    }

    #[test]
    fn rekey_cycle_var_in_mod_writes_backup_and_skips_disabled_ini() {
        let tmp = TempDir::new().expect("tempdir");
        let enabled = tmp.path().join("mod.ini");
        let disabled = tmp.path().join("DISABLED_old.ini");
        let content = "[KeyDress]\nkey = ctrl q\ntype = cycle\n$dress = 0,1\n";
        fs::write(&enabled, content).expect("write enabled");
        fs::write(&disabled, content).expect("write disabled");

        let res = rekey_cycle_var_in_mod(tmp.path(), "$dress", "mouse4").expect("rekey");
        assert_eq!(res.changed_files, vec!["mod.ini"]);
        assert_eq!(res.old_key.as_deref(), Some("ctrl q"));
        assert_eq!(res.new_key, "VK_XBUTTON1");
        assert!(tmp.path().join("mod.ini.bak").exists());
        assert!(fs::read_to_string(&enabled)
            .unwrap()
            .contains("key = VK_XBUTTON1"));
        assert!(fs::read_to_string(&disabled)
            .unwrap()
            .contains("key = ctrl q"));
    }

    #[test]
    fn rekey_skips_disabled_parent_dirs_utf16_and_comment_false_positives() {
        let tmp = TempDir::new().expect("tempdir");
        let enabled = tmp.path().join("mod.ini");
        let disabled_dir = tmp.path().join("DISABLED_old_variant");
        fs::create_dir_all(&disabled_dir).expect("mkdir");
        let inside_disabled = disabled_dir.join("active_name.ini");

        let hold_with_comment = "[KeyHold]\nkey = ctrl h\ntype = hold ; was cycle\n$var = 0,1\n";
        let cycle_ok = "[KeySwap]\nkey = ctrl s\ntype = cycle ; comment\n$var = 0,1\n";
        fs::write(&enabled, format!("{hold_with_comment}\n{cycle_ok}")).unwrap();
        fs::write(&inside_disabled, cycle_ok).unwrap();

        let res = rekey_cycle_var_in_mod(tmp.path(), "$var", "alt k").expect("rekey");
        assert_eq!(res.changed_files, vec!["mod.ini"]);
        let updated = fs::read_to_string(&enabled).unwrap();
        assert!(updated.contains("key = ctrl h"));
        assert!(updated.contains("key = alt k"));
        assert!(fs::read_to_string(&inside_disabled)
            .unwrap()
            .contains("key = ctrl s"));

        let utf16_bom = [0xFF, 0xFE, b'[', 0, b'K', 0];
        let (out, matched, old) = rekey_cycle_var_bytes(&utf16_bom, "$var", "alt k");
        assert_eq!(matched, 0);
        assert!(old.is_none());
        assert_eq!(out, utf16_bom);
    }
}
