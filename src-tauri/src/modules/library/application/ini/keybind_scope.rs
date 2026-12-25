//! Pure, opt-in, idempotent `$object_detected` auto-guard and per-slot `[Key*]` scoping.
//!
//! Never rewrites mod files automatically on import; callers explicitly opt in
//! (e.g. slot-based switching, mod-studio, or merge conflict hardening).

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::document::parse_ini_section_name;
use super::encoding::{decode_ini_source, encode_ini_text};
use super::syntax::{split_3dmigoto_code_and_comment, strip_3dmigoto_comment};
use super::write::backup_path_for;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::shared_read::read_bytes_shared;
use crate::shared::errors::AppError;

const MAX_SCOPE_INI_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SlotGuardOptions {
    /// Optional 3DMigoto boolean expression identifying when this mod's slot is active
    /// (e.g. `$managed_slot_id == $\\emmm\\hero\\active_slot`).
    pub slot_guard_expr: Option<String>,
    /// When `true`, ensures `[Constants]` declares `global persist $object_detected = 0`,
    /// marks the first hashed `[TextureOverride*]` / `[ShaderOverride*]` with
    /// `$object_detected = 1`, and resets it in `[Present]`.
    pub inject_object_detected: bool,
    /// When `true`, appends missing slot / `$object_detected` guards to every `[Key*]`
    /// section's `condition = ...` line (or inserts one if absent).
    pub scope_keybinds: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct KeybindScopeModResult {
    pub changed_files: Vec<String>,
    pub added_object_detected_const: u32,
    pub injected_override_markers: u32,
    pub injected_present_resets: u32,
    pub scoped_key_sections: u32,
    pub backup_created: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlotGuardReport {
    pub text: String,
    pub added_object_detected_const: bool,
    pub injected_override_marker: bool,
    pub injected_present_reset: bool,
    pub scoped_key_sections: u32,
}

#[derive(Debug, Clone)]
struct RawSection {
    header: Option<String>,
    name: Option<String>,
    lines: Vec<String>,
}

fn parse_raw_sections(text: &str) -> (Vec<RawSection>, &'static str) {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let normalized = text.replace("\r\n", "\n");
    let mut sections: Vec<RawSection> = Vec::new();
    let mut current = RawSection {
        header: None,
        name: None,
        lines: Vec::new(),
    };

    for line in normalized.split('\n') {
        let trimmed = line.trim();
        if let Some(sec_name) = parse_ini_section_name(trimmed) {
            if current.header.is_some() || !current.lines.is_empty() {
                sections.push(current);
            }
            current = RawSection {
                header: Some(line.to_string()),
                name: Some(sec_name.to_string()),
                lines: Vec::new(),
            };
        } else {
            current.lines.push(line.to_string());
        }
    }
    sections.push(current);
    (sections, eol)
}

fn is_hashed_override_section(section: &RawSection) -> bool {
    let Some(name) = section.name.as_deref() else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if !lower.starts_with("textureoverride") && !lower.starts_with("shaderoverride") {
        return false;
    }
    section.lines.iter().any(|line| {
        let code = strip_3dmigoto_comment(line).trim();
        code.split_once('=')
            .is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case("hash") && !v.trim().is_empty())
    })
}

fn is_ident_boundary_char(ch: char) -> bool {
    !ch.is_ascii_alphanumeric() && ch != '_' && ch != '\\'
}

fn contains_exact_ident(haystack_lower: &str, ident_lower: &str) -> bool {
    if ident_lower.is_empty() {
        return false;
    }
    let mut offset = 0;
    while let Some(rel) = haystack_lower[offset..].find(ident_lower) {
        let start = offset + rel;
        let end = start + ident_lower.len();
        let left_ok = haystack_lower[..start]
            .chars()
            .next_back()
            .is_none_or(is_ident_boundary_char);
        let right_ok = haystack_lower[end..]
            .chars()
            .next()
            .is_none_or(is_ident_boundary_char);
        if left_ok && right_ok {
            return true;
        }
        offset = start + ident_lower.len();
    }
    false
}

fn section_contains_exact_ident(lines: &[String], ident_lower: &str) -> bool {
    lines.iter().any(|line| {
        let code = strip_3dmigoto_comment(line).to_ascii_lowercase();
        contains_exact_ident(&code, ident_lower)
    })
}

fn is_object_detected_assignment(line: &str) -> bool {
    let code = strip_3dmigoto_comment(line).trim().to_ascii_lowercase();
    let Some((lhs, rhs)) = code.split_once('=') else {
        return false;
    };
    !rhs.starts_with('=') && lhs.trim() == "$object_detected"
}

fn is_post_object_detected_reset(line: &str) -> bool {
    let code = strip_3dmigoto_comment(line).trim().to_ascii_lowercase();
    let Some(rest) = code.strip_prefix("post") else {
        return false;
    };
    if !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let Some((lhs, rhs)) = rest.trim_start().split_once('=') else {
        return false;
    };
    !rhs.starts_with('=') && lhs.trim() == "$object_detected" && rhs.trim() == "0"
}

fn extract_ini_namespace(text: &str) -> String {
    let (sections, _) = parse_raw_sections(text);
    for section in sections {
        if section.header.is_some() {
            break;
        }
        for line in &section.lines {
            let code = strip_3dmigoto_comment(line).trim();
            if let Some((k, v)) = code.split_once('=') {
                if k.trim().eq_ignore_ascii_case("namespace") {
                    return v.trim().to_ascii_lowercase();
                }
            }
        }
    }
    String::new()
}

fn file_declares_object_detected(text: &str) -> bool {
    let (sections, _) = parse_raw_sections(text);
    sections.iter().any(|s| {
        s.name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case("Constants"))
            && section_contains_exact_ident(&s.lines, "$object_detected")
    })
}

fn is_wrapped_in_single_paren_pair(s: &str) -> bool {
    let trimmed = s.trim();
    if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
        return false;
    }
    let mut depth = 0i32;
    for (idx, ch) in trimmed.char_indices() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 && idx + ch.len_utf8() < trimmed.len() {
                return false;
            }
        }
    }
    depth == 0
}

fn strip_outer_paren_pair(s: &str) -> &str {
    let trimmed = s.trim();
    if is_wrapped_in_single_paren_pair(trimmed) {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

fn has_any_object_detected_guard(existing_expr: &str) -> bool {
    contains_exact_ident(&existing_expr.to_ascii_lowercase(), "$object_detected")
}

fn normalize_guard_clause(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains("||") && !is_wrapped_in_single_paren_pair(trimmed) {
        format!("({trimmed})")
    } else {
        trimmed.to_string()
    }
}

fn merge_condition_clauses(existing: &str, required: &[String]) -> Option<String> {
    let existing_lower = existing.to_ascii_lowercase();
    let missing: Vec<&String> = required
        .iter()
        .filter(|clause| {
            let trimmed = clause.trim();
            if trimmed.eq_ignore_ascii_case("$object_detected") {
                return !has_any_object_detected_guard(existing);
            }
            let needle = strip_outer_paren_pair(trimmed).to_ascii_lowercase();
            !needle.is_empty() && !contains_exact_ident(&existing_lower, &needle)
        })
        .collect();

    if missing.is_empty() {
        return None;
    }

    let trimmed_existing = existing.trim();
    let mut parts: Vec<String> = Vec::with_capacity(missing.len() + 1);
    if !trimmed_existing.is_empty() {
        parts.push(normalize_guard_clause(trimmed_existing));
    }
    for clause in missing {
        parts.push(clause.clone());
    }
    Some(parts.join(" && "))
}

fn is_active_key_section(section: &RawSection) -> bool {
    let is_key = section
        .name
        .as_deref()
        .is_some_and(|n| n.to_ascii_lowercase().starts_with("key"));
    if !is_key {
        return false;
    }
    section.lines.iter().any(|line| {
        let code = strip_3dmigoto_comment(line).trim();
        code.split_once('=')
            .is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case("key") && !v.trim().is_empty())
    })
}

fn is_override_header_directive(line: &str) -> bool {
    let code = strip_3dmigoto_comment(line).trim();
    let Some((key, _)) = code.split_once('=') else {
        return false;
    };
    let k = key.trim().to_ascii_lowercase();
    matches!(
        k.as_str(),
        "hash"
            | "filter_index"
            | "allow_duplicate_hash"
            | "handling"
            | "override_vertex_count"
            | "override_byte_stride"
            | "uav_byte_stride"
    ) || k.starts_with("match_")
}

fn insert_after_override_directives(lines: &mut Vec<String>, new_line: String) {
    let mut insert_idx = 0usize;
    let mut seen_directive = false;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            if !seen_directive {
                insert_idx = idx + 1;
            }
            continue;
        }
        if is_override_header_directive(line) {
            seen_directive = true;
            insert_idx = idx + 1;
            continue;
        }
        break;
    }
    lines.insert(insert_idx, new_line);
}

fn render_sections(sections: &[RawSection], eol: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for section in sections {
        if let Some(header) = &section.header {
            out.push(header.clone());
        }
        out.extend(section.lines.iter().cloned());
    }
    out.join(eol)
}

/// Apply `$object_detected` lifecycle guards and/or `[Key*]` condition scoping idempotently.
pub fn apply_object_detected_and_keybind_scope(
    text: &str,
    options: &SlotGuardOptions,
) -> SlotGuardReport {
    apply_object_detected_and_keybind_scope_inner(text, options, true)
}

fn apply_object_detected_and_keybind_scope_inner(
    text: &str,
    options: &SlotGuardOptions,
    allow_declare_const: bool,
) -> SlotGuardReport {
    let (mut sections, eol) = parse_raw_sections(text);
    let mut report = SlotGuardReport::default();

    let clean_slot_guard = options
        .slot_guard_expr
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|expr| {
            if is_wrapped_in_single_paren_pair(expr) {
                expr.to_string()
            } else {
                format!("({expr})")
            }
        });

    if options.inject_object_detected {
        let already_declared = sections.iter().any(|s| {
            s.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case("Constants"))
                && section_contains_exact_ident(&s.lines, "$object_detected")
        });

        if allow_declare_const && !already_declared {
            if let Some(constants) = sections.iter_mut().find(|s| {
                s.name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case("Constants"))
            }) {
                constants
                    .lines
                    .push("global persist $object_detected = 0".to_string());
            } else {
                let insert_at = sections
                    .iter()
                    .position(|s| s.header.is_some())
                    .unwrap_or(sections.len());
                sections.insert(
                    insert_at,
                    RawSection {
                        header: Some("[Constants]".to_string()),
                        name: Some("Constants".to_string()),
                        lines: vec![
                            "global persist $object_detected = 0".to_string(),
                            String::new(),
                        ],
                    },
                );
            }
            report.added_object_detected_const = true;
        }

        let any_override_sets = sections.iter().any(|s| {
            is_hashed_override_section(s)
                && s.lines
                    .iter()
                    .any(|line| is_object_detected_assignment(line))
        });

        if !any_override_sets {
            if let Some(first_override) =
                sections.iter_mut().find(|s| is_hashed_override_section(s))
            {
                insert_after_override_directives(
                    &mut first_override.lines,
                    "$object_detected = 1".to_string(),
                );
                report.injected_override_marker = true;
            }
        }

        let present_idx = sections.iter().position(|s| {
            s.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case("Present"))
        });

        let has_present_reset = present_idx.is_some_and(|idx| {
            sections[idx]
                .lines
                .iter()
                .any(|l| is_post_object_detected_reset(l))
        });

        if !has_present_reset {
            let mut reset_lines = Vec::new();
            if let Some(ref slot_guard) = clean_slot_guard {
                let bare = strip_outer_paren_pair(slot_guard);
                reset_lines.push(format!("if {bare}"));
                reset_lines.push("    if $object_detected".to_string());
                reset_lines.push("        post $object_detected = 0".to_string());
                reset_lines.push("    endif".to_string());
                reset_lines.push("endif".to_string());
            } else {
                reset_lines.push("if $object_detected".to_string());
                reset_lines.push("    post $object_detected = 0".to_string());
                reset_lines.push("endif".to_string());
            }

            if let Some(idx) = present_idx {
                if sections[idx]
                    .lines
                    .last()
                    .is_some_and(|l| !l.trim().is_empty())
                {
                    sections[idx].lines.push(String::new());
                }
                sections[idx].lines.extend(reset_lines);
            } else {
                if sections
                    .last()
                    .and_then(|s| s.lines.last())
                    .is_some_and(|l| !l.trim().is_empty())
                {
                    if let Some(last) = sections.last_mut() {
                        last.lines.push(String::new());
                    }
                }
                sections.push(RawSection {
                    header: Some("[Present]".to_string()),
                    name: Some("Present".to_string()),
                    lines: reset_lines,
                });
            }
            report.injected_present_reset = true;
        }
    }

    if options.scope_keybinds {
        let mut required_clauses = Vec::new();
        if let Some(ref slot_guard) = clean_slot_guard {
            required_clauses.push(slot_guard.clone());
        }
        if options.inject_object_detected {
            required_clauses.push("$object_detected".to_string());
        }

        if !required_clauses.is_empty() {
            for section in &mut sections {
                if !is_active_key_section(section) {
                    continue;
                }

                let cond_pos = section.lines.iter().position(|line| {
                    let code = strip_3dmigoto_comment(line).trim();
                    code.split_once('=')
                        .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("condition"))
                });

                if let Some(pos) = cond_pos {
                    let line = &section.lines[pos];
                    let (code_only, comment) = split_3dmigoto_code_and_comment(line);
                    if let Some(eq_pos) = code_only.find('=') {
                        let prefix = &code_only[..eq_pos];
                        let existing_expr = code_only[eq_pos + 1..].trim();
                        if let Some(merged) =
                            merge_condition_clauses(existing_expr, &required_clauses)
                        {
                            section.lines[pos] = format!("{prefix}= {merged}{comment}");
                            report.scoped_key_sections += 1;
                        }
                    }
                } else {
                    let expr = required_clauses.join(" && ");
                    section.lines.insert(0, format!("condition = {expr}"));
                    report.scoped_key_sections += 1;
                }
            }
        }
    }

    report.text = render_sections(&sections, eol);
    report
}

/// Apply `$object_detected` guards and `[Key*]` scoping across all active `.ini` files in `mod_root`.
/// Skips `DISABLED*` folders/files, `.emmm*` hidden directories, and `desktop.ini`.
/// Creates a `.bak` backup beside each modified file before atomic write.
pub fn apply_keybind_scope_in_mod(
    mod_root: &Path,
    options: &SlotGuardOptions,
) -> Result<KeybindScopeModResult, AppError> {
    let mut result = KeybindScopeModResult::default();
    if !options.inject_object_detected && !options.scope_keybinds {
        return Ok(result);
    }

    let mut candidates = Vec::new();
    for entry in WalkDir::new(mod_root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            if name.eq_ignore_ascii_case("desktop.ini") {
                return false;
            }
            if e.depth() > 0 && (is_disabled_folder(&name) || name.starts_with(".emmm")) {
                return false;
            }
            true
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path().to_path_buf();
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy();
        if is_disabled_folder(&file_name) || file_name.starts_with('.') {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_SCOPE_INI_BYTES {
            continue;
        }
        candidates.push(path);
    }

    // Pre-scan namespaces so multi-INI mods without distinct namespaces never declare
    // `global persist $object_detected = 0` more than once.
    let mut declared_namespaces: HashSet<String> = HashSet::new();
    for path in &candidates {
        if let Ok(raw) = read_bytes_shared(path, Some(MAX_SCOPE_INI_BYTES)) {
            let decoded = decode_ini_source(&raw);
            if file_declares_object_detected(&decoded.text) {
                declared_namespaces.insert(extract_ini_namespace(&decoded.text));
            }
        }
    }

    for path in &candidates {
        let raw = read_bytes_shared(path, Some(MAX_SCOPE_INI_BYTES))?;
        let decoded = decode_ini_source(&raw);
        let ns = extract_ini_namespace(&decoded.text);
        let allow_declare_const = !declared_namespaces.contains(&ns);
        let report = apply_object_detected_and_keybind_scope_inner(
            &decoded.text,
            options,
            allow_declare_const,
        );
        if report.added_object_detected_const {
            declared_namespaces.insert(ns);
        }
        if report.text == decoded.text {
            continue;
        }

        let backup_path = backup_path_for(path)?;
        if !backup_path.exists() {
            fs::copy(path, &backup_path)?;
            result.backup_created = true;
        }

        let encoded = encode_ini_text(&report.text, decoded.encoding, decoded.had_bom)?;
        atomic_write(path, &encoded)?;

        let rel = path
            .strip_prefix(mod_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        result.changed_files.push(rel);
        if report.added_object_detected_const {
            result.added_object_detected_const += 1;
        }
        if report.injected_override_marker {
            result.injected_override_markers += 1;
        }
        if report.injected_present_reset {
            result.injected_present_resets += 1;
        }
        result.scoped_key_sections += report.scoped_key_sections;
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injects_object_detected_and_scopes_key_sections_idempotently() {
        let input = "\
[TextureOverrideBody]
hash = 12345678
ib = ResourceBodyIB

[KeyOutfit]
key = K
type = cycle
$outfit = 0,1

[KeyHair]
condition = $a == 1 || $b == 2
key = H
type = cycle
$hair = 0,1

[ResourceBodyIB]
type = Buffer
";
        let options = SlotGuardOptions {
            slot_guard_expr: Some("$managed_slot_id == $\\emmm\\hero\\active_slot".to_string()),
            inject_object_detected: true,
            scope_keybinds: true,
        };

        let first = apply_object_detected_and_keybind_scope(input, &options);
        assert!(first.added_object_detected_const);
        assert!(first.injected_override_marker);
        assert!(first.injected_present_reset);
        assert_eq!(first.scoped_key_sections, 2);

        assert!(first
            .text
            .contains("[Constants]\nglobal persist $object_detected = 0"));
        assert!(first.text.contains(
            "[TextureOverrideBody]\nhash = 12345678\n$object_detected = 1\nib = ResourceBodyIB"
        ));
        assert!(first
            .text
            .contains("if $managed_slot_id == $\\emmm\\hero\\active_slot\n    if $object_detected\n        post $object_detected = 0\n    endif\nendif"));
        assert!(first.text.contains(
            "condition = ($managed_slot_id == $\\emmm\\hero\\active_slot) && $object_detected"
        ));
        assert!(first
            .text
            .contains("condition = ($a == 1 || $b == 2) && ($managed_slot_id == $\\emmm\\hero\\active_slot) && $object_detected"));
        assert!(!first.text.contains("condition = $resource"));

        let second = apply_object_detected_and_keybind_scope(&first.text, &options);
        assert!(!second.added_object_detected_const);
        assert!(!second.injected_override_marker);
        assert!(!second.injected_present_reset);
        assert_eq!(second.scoped_key_sections, 0);
        assert_eq!(second.text, first.text);
    }

    #[test]
    fn skips_redeclaring_existing_object_detected_guard() {
        let input = "\
[Constants]
global persist $object_detected = 0

[TextureOverrideHead]
$object_detected = 1
hash = deadbeef

[Present]
if $object_detected
    post $object_detected = 0
endif

[KeyHat]
condition = $object_detected
key = J
";
        let options = SlotGuardOptions {
            slot_guard_expr: None,
            inject_object_detected: true,
            scope_keybinds: true,
        };

        let result = apply_object_detected_and_keybind_scope(input, &options);
        assert!(!result.added_object_detected_const);
        assert!(!result.injected_override_marker);
        assert!(!result.injected_present_reset);
        assert_eq!(result.scoped_key_sections, 0);
        assert_eq!(result.text, input);
    }

    #[test]
    fn preserves_compound_slot_guard_parens_and_guards_negated_object_detected() {
        let input = "\
[TextureOverrideBody]
hash = 12345678

[KeySpecial]
condition = !$object_detected
key = L

[KeyStub]
; commented out key = M
";
        let options = SlotGuardOptions {
            slot_guard_expr: Some("($a == 1) && ($b == 2)".to_string()),
            inject_object_detected: true,
            scope_keybinds: true,
        };

        let result = apply_object_detected_and_keybind_scope(input, &options);
        assert!(result.text.contains("if ($a == 1) && ($b == 2)\n"));
        // Must preserve existing !$object_detected without appending contradictory && $object_detected.
        assert!(result
            .text
            .contains("condition = !$object_detected && (($a == 1) && ($b == 2))"));
        assert!(!result.text.contains("&& $object_detected"));
        assert_eq!(result.scoped_key_sections, 1);
    }

    #[test]
    fn exact_ident_matching_and_multi_ini_namespace_dedup() {
        let input = "\
[Constants]
global persist $object_detected_body = 0

[TextureOverrideBody]
hash = 12345678
match_priority = 0
$object_detected_body = 1

[Present]
if $object_detected
    post  $object_detected = 0
endif

[KeyOr]
condition = $object_detected || $override
key = O
";
        let options = SlotGuardOptions {
            slot_guard_expr: None,
            inject_object_detected: true,
            scope_keybinds: true,
        };
        let report = apply_object_detected_and_keybind_scope(input, &options);
        assert!(report.added_object_detected_const);
        assert!(report.injected_override_marker);
        assert!(!report.injected_present_reset);
        assert_eq!(report.scoped_key_sections, 0);
        assert!(report
            .text
            .contains("hash = 12345678\nmatch_priority = 0\n$object_detected = 1"));

        let tmp = tempfile::TempDir::new().unwrap();
        fs::write(
            tmp.path().join("a.ini"),
            "[TextureOverrideA]\nhash = 11111111\n\n[KeyA]\nkey = A\n",
        )
        .unwrap();
        fs::write(
            tmp.path().join("b.ini"),
            "[TextureOverrideB]\nhash = 22222222\n\n[KeyB]\nkey = B\n",
        )
        .unwrap();
        let res = apply_keybind_scope_in_mod(tmp.path(), &options).unwrap();
        assert_eq!(res.added_object_detected_const, 1);
        assert_eq!(res.injected_override_markers, 2);
        let b_text = fs::read_to_string(tmp.path().join("b.ini")).unwrap();
        assert!(!b_text.contains("global persist $object_detected = 0"));
    }

    #[test]
    fn apply_in_mod_writes_backup_and_skips_disabled_files() {
        let tmp = tempfile::TempDir::new().unwrap();
        let active = tmp.path().join("mod.ini");
        let disabled = tmp.path().join("DISABLED old.ini");
        let orig = "[TextureOverrideBody]\nhash = aabbccdd\n\n[KeySwap]\nkey = K\n";
        fs::write(&active, orig).unwrap();
        fs::write(&disabled, orig).unwrap();

        let options = SlotGuardOptions {
            slot_guard_expr: None,
            inject_object_detected: true,
            scope_keybinds: true,
        };
        let res = apply_keybind_scope_in_mod(tmp.path(), &options).unwrap();
        assert_eq!(res.changed_files, vec!["mod.ini"]);
        assert!(res.backup_created);
        assert!(backup_path_for(&active).unwrap().exists());
        assert_eq!(fs::read_to_string(&disabled).unwrap(), orig);
    }
}
