//! Shared `.ini` key-control and cycle auto-discovery across sections and CommandLists.

use std::collections::{HashMap, HashSet};

use super::document::KeyBinding;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniKeyControlSummary {
    pub is_cycle: bool,
    pub raw_values: Vec<String>,
    pub value_summary: Option<String>,
    pub cycle_labels: Vec<String>,
    pub inferred_var_label: Option<String>,
}

#[derive(Debug, Clone)]
struct VarCycleAssignment {
    var_name: String,
    values: Vec<String>,
    inline_labels: Vec<String>,
}

#[derive(Debug, Default)]
struct RawSectionInfo {
    explicit_cycle: bool,
    called_commandlists: Vec<String>,
    assignments: Vec<VarCycleAssignment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyControlRole {
    Lock = 0,
    Regular = 1,
    Reset = 2,
    Help = 3,
}

/// Returns `true` for UI/ability-timer listener bindings (e.g. `#UI\Ability Timer`)
/// that listen to native gameplay keys (`E`, `Q`, `LButton`, `XB_*`) rather than swapping visuals.
pub fn is_game_listener_binding(binding: &KeyBinding) -> bool {
    let sec_lower = binding.section_name.trim().to_ascii_lowercase();
    let cond_lower = binding
        .condition
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let key_raw = binding.key.as_deref().unwrap_or("").trim();
    let key_upper = key_raw.to_ascii_uppercase();
    if cond_lower.contains("time_ms") || cond_lower.contains("isswimming") {
        return true;
    }
    if key_upper.contains("XB_") {
        return true;
    }
    let base_key = key_upper
        .split_whitespace()
        .rfind(|tok| !tok.starts_with("NO_"))
        .unwrap_or("");
    let canonical_base = base_key.strip_prefix("VK_").unwrap_or(base_key);
    matches!(
        sec_lower.as_str(),
        "keyskill" | "keyskill2" | "keyburst" | "keyburst2" | "keydash" | "keynormal"
    ) && matches!(canonical_base, "E" | "Q" | "LBUTTON" | "RBUTTON" | "LSHIFT")
}

/// Classifies a `[Key*]` binding so KeyViewer can pin `Lock` top and `Reset`/`Help` bottom.
pub fn classify_key_role(
    section_name: &str,
    label: &str,
    condition: Option<&str>,
) -> KeyControlRole {
    let sec_lower = section_name.trim().to_ascii_lowercase();
    let lbl_lower = label.trim().to_ascii_lowercase();
    if sec_lower.contains("lock") || lbl_lower == "lock" || lbl_lower.starts_with("lock ") {
        return KeyControlRole::Lock;
    }
    if sec_lower == "keyreset" || lbl_lower == "reset" || lbl_lower.starts_with("reset ") {
        return KeyControlRole::Reset;
    }
    if sec_lower == "keyhelp" || lbl_lower == "help" || lbl_lower.starts_with("help ") {
        return KeyControlRole::Help;
    }
    if condition.is_some_and(|c| c.to_ascii_lowercase().contains("commandlisthelp")) {
        return KeyControlRole::Help;
    }
    KeyControlRole::Regular
}

/// Strips standard 3DMigoto `[Key...]` naming prefixes and humanizes camelCase/lowercase labels.
pub fn format_ini_control_label(section_name: &str) -> String {
    let trimmed = section_name.trim();
    let lower = trimmed.to_ascii_lowercase();
    for prefix in ["keyswap", "keytoggle", "keycycle", "key"] {
        if lower.starts_with(prefix) {
            let rest = trimmed[prefix.len()..]
                .trim_start_matches(['_', '-', '.', ' '])
                .trim();
            if rest.is_empty() {
                return trimmed.replace('_', " ");
            }
            return humanize_label_words(rest);
        }
    }
    humanize_label_words(trimmed)
}

fn humanize_label_words(raw: &str) -> String {
    let spaced = raw.replace(['_', '-', '.'], " ");
    let chars: Vec<char> = spaced.chars().collect();
    let mut words = String::with_capacity(spaced.len() + 4);
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_whitespace() {
            if !words.ends_with(' ') && !words.is_empty() {
                words.push(' ');
            }
            continue;
        }
        if i > 0 && ch.is_ascii_uppercase() {
            let prev = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase());
            if (prev.is_ascii_lowercase()
                || prev.is_ascii_digit()
                || (prev.is_ascii_uppercase() && next_is_lower))
                && !words.ends_with(' ')
                && !words.is_empty()
            {
                words.push(' ');
            }
        }
        words.push(ch);
    }

    words
        .split_whitespace()
        .map(|word| {
            let mut it = word.chars();
            match it.next() {
                Some(first) if first.is_ascii_lowercase() => {
                    format!("{}{}", first.to_ascii_uppercase(), it.as_str())
                }
                _ => word.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_preceding_comment_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches(';').trim();
    if trimmed.is_empty() || trimmed.len() > 60 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("run ")
        || lower.starts_with("run=")
        || lower.starts_with("key ")
        || lower.starts_with("overrides")
        || lower.starts_with("constants")
        || lower.starts_with("present")
        || lower.starts_with("commandlist")
        || lower.starts_with("resources")
        || trimmed.chars().all(|c| !c.is_alphabetic())
    {
        return None;
    }
    let without_note = trimmed.split('(').next().unwrap_or(trimmed).trim();
    let cleaned = without_note
        .trim_matches(['"', '\'', '-', '='])
        .trim()
        .to_string();
    if cleaned.len() < 2 || is_generic_control_label(&cleaned) {
        return None;
    }
    Some(humanize_label_words(&cleaned))
}

const NOISE_VAR_PREFIXES: &[&str] = &[
    "active", "credit", "swapvar", "var", "menu", "toggle", "cycle", "key", "reset", "help",
    "state", "page", "timer", "lock", "swaplock", "emmm", "temp", "tmp", "index", "count", "num",
    "flag", "id", "mod", "debug", "showmenu", "hide",
];

/// Returns `true` when a stripped section label has no descriptive meaning
/// (e.g. `"01"`, `"3"`, empty, or generic words like `"swap"` / `"KeySwap"`).
pub fn is_generic_control_label(label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return true;
    }
    let has_letter = trimmed.chars().any(|c| c.is_alphabetic());
    if !has_letter {
        return true;
    }
    matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "key"
            | "keyswap"
            | "keytoggle"
            | "keycycle"
            | "swap"
            | "toggle"
            | "cycle"
            | "var"
            | "swapvar"
            | "change"
            | "switch"
            | "next"
            | "prev"
    )
}

/// Converts a variable like `$LegsAcc`, `$hair1`, or `$extra_belt` into a readable part label,
/// stripping trailing digits and rejecting generic/system variables like `$creditinfo`, `$active`, or `$swapvar`.
pub fn humanize_ini_var_label(raw_var: &str) -> Option<String> {
    let stripped = raw_var.trim().trim_start_matches('$').trim();
    if stripped.is_empty() {
        return None;
    }
    let lower = stripped.to_ascii_lowercase();
    let base_alpha = lower.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
    if base_alpha.is_empty()
        || NOISE_VAR_PREFIXES.iter().any(|noise| {
            base_alpha == *noise
                || (lower.starts_with(noise)
                    && lower
                        .as_bytes()
                        .get(noise.len())
                        .is_some_and(|b| b.is_ascii_digit() || *b == b'_'))
        })
    {
        return None;
    }

    let without_trailing_digits = stripped.trim_end_matches(|c: char| c.is_ascii_digit());
    let cleaned = humanize_label_words(without_trailing_digits);
    (!is_generic_control_label(&cleaned)).then_some(cleaned)
}

fn summarize_inferred_var_labels(
    assignments: &[VarCycleAssignment],
    comment_fallback: Option<&str>,
) -> Option<String> {
    let mut unique: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for assign in assignments {
        if let Some(label) = humanize_ini_var_label(&assign.var_name) {
            if seen.insert(label.to_ascii_lowercase()) {
                unique.push(label);
            }
        }
    }
    match unique.len() {
        0 => comment_fallback.map(str::to_string),
        1 => unique.into_iter().next(),
        2 => Some(format!("{}, {}", unique[0], unique[1])),
        _ => Some(format!("{}, {}...", unique[0], unique[1])),
    }
}

/// Resolves the best display label for a `[Key...]` section:
/// descriptive section suffix -> inferred `$Variable` label -> full section name fallback.
pub fn resolve_ini_control_label(section_name: &str, inferred_var_label: Option<&str>) -> String {
    let stripped = format_ini_control_label(section_name);
    if !is_generic_control_label(&stripped) {
        return stripped;
    }
    if let Some(inferred) = inferred_var_label
        .map(str::trim)
        .filter(|s| !is_generic_control_label(s))
    {
        return inferred.to_string();
    }
    section_name.trim().replace('_', " ")
}

fn split_code_and_comment(line: &str) -> (&str, Option<&str>) {
    match line.find([';', '#']) {
        Some(idx) => (line[..idx].trim(), Some(line[idx + 1..].trim())),
        None => (line.trim(), None),
    }
}

fn parse_csv_values(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_comment_labels(comment: Option<&str>) -> Vec<String> {
    let Some(text) = comment.map(str::trim).filter(|c| !c.is_empty()) else {
        return Vec::new();
    };
    let delimiter = if text.contains(',') {
        ','
    } else if text.contains('/') {
        '/'
    } else if text.contains('|') {
        '|'
    } else {
        return Vec::new();
    };
    text.split(delimiter)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_if_eq_clause(line_lower: &str, original_code: &str) -> Option<(String, String)> {
    let trimmed_lower = line_lower.trim_start();
    let cond = trimmed_lower
        .strip_prefix("else if ")
        .or_else(|| trimmed_lower.strip_prefix("elif "))
        .or_else(|| trimmed_lower.strip_prefix("if "))?
        .trim();

    let offset = original_code.len().saturating_sub(cond.len());
    let cond_orig = original_code.get(offset..)?.trim();
    let (lhs, rhs) = cond_orig.split_once("==")?;
    let var_name = lhs.trim();
    if !var_name.starts_with('$') {
        return None;
    }
    let val = rhs
        .split(['&', '|'])
        .next()
        .unwrap_or(rhs)
        .trim()
        .trim_end_matches(')')
        .trim();
    if val.is_empty() {
        return None;
    }
    Some((var_name.to_ascii_lowercase(), val.to_string()))
}

fn extract_branch_clue(code: &str, comment: Option<&str>) -> Option<String> {
    if let Some(note) = comment.map(str::trim).filter(|c| c.len() >= 2) {
        return Some(note.to_string());
    }
    let (lhs, rhs) = code.split_once('=')?;
    let key = lhs.trim().to_ascii_lowercase();
    let val = rhs.trim().trim_matches('"').trim_matches('\'');
    if val.is_empty() {
        return None;
    }
    if key == "filename" {
        let stem = val
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(val)
            .split('.')
            .next()
            .unwrap_or("")
            .trim();
        if stem.len() >= 2 {
            return Some(stem.replace('_', " "));
        }
    }
    if let Some(stripped) = val
        .strip_prefix("Resource")
        .or_else(|| val.strip_prefix("CommandList"))
    {
        let clean = stripped.trim_start_matches(['_', '-']).trim();
        if clean.len() >= 2 {
            return Some(clean.replace('_', " "));
        }
    }
    None
}

fn collect_assignments_recursive(
    section_key: &str,
    sections: &HashMap<String, RawSectionInfo>,
    visited: &mut HashSet<String>,
    depth: usize,
    out: &mut Vec<VarCycleAssignment>,
) {
    if depth > 4 || !visited.insert(section_key.to_string()) {
        return;
    }
    let Some(info) = sections.get(section_key) else {
        return;
    };
    out.extend(info.assignments.iter().cloned());
    for target in &info.called_commandlists {
        collect_assignments_recursive(target, sections, visited, depth + 1, out);
    }
}

/// Discovers key-control cycle behavior across `[Key...]` sections, invoked
/// `CommandList`s, inline comments, and `$var == <val>` branch clues.
pub fn analyze_ini_key_controls<S: AsRef<str>>(
    raw_lines: &[S],
    key_bindings: &[KeyBinding],
) -> HashMap<String, IniKeyControlSummary> {
    let tracked_keys: HashSet<String> = key_bindings
        .iter()
        .map(|binding| binding.section_name.trim().to_ascii_lowercase())
        .collect();

    let mut sections: HashMap<String, RawSectionInfo> = HashMap::new();
    let mut branch_clues: HashMap<(String, String), String> = HashMap::new();

    let mut active_section: Option<String> = None;
    let mut branch_stack: Vec<Option<(String, String)>> = Vec::new();
    let mut pending_comment: Option<String> = None;
    let mut section_comments: HashMap<String, String> = HashMap::new();

    for line in raw_lines {
        let (code, comment) = split_code_and_comment(line.as_ref());
        if code.is_empty() {
            if let Some(note) = comment.and_then(sanitize_preceding_comment_label) {
                pending_comment = Some(note);
            }
            continue;
        }
        if let Some(header) = code.strip_prefix('[').and_then(|s| s.split(']').next()) {
            let section = header.trim().to_ascii_lowercase();
            if let Some(note) = pending_comment.take() {
                if tracked_keys.contains(&section) {
                    section_comments.entry(section.clone()).or_insert(note);
                }
            }
            active_section = (!section.is_empty()).then_some(section);
            branch_stack.clear();
            continue;
        }
        pending_comment = None;

        let code_lower = code.to_ascii_lowercase();
        if code_lower.starts_with("endif") {
            branch_stack.pop();
            continue;
        }
        if code_lower.starts_with("else") && !code_lower.starts_with("else if ") {
            if let Some(last) = branch_stack.last_mut() {
                *last = None;
            }
            continue;
        }
        if code_lower.starts_with("elif ") || code_lower.starts_with("else if ") {
            let clause = parse_if_eq_clause(&code_lower, code);
            if let Some((var_lower, val)) = &clause {
                if let Some(note) = comment.map(str::trim).filter(|c| c.len() >= 2) {
                    branch_clues
                        .entry((var_lower.clone(), val.clone()))
                        .or_insert_with(|| note.to_string());
                }
            }
            if let Some(last) = branch_stack.last_mut() {
                *last = clause;
            } else {
                branch_stack.push(clause);
            }
            continue;
        }
        if code_lower.starts_with("if ") {
            let clause = parse_if_eq_clause(&code_lower, code);
            if let Some((var_lower, val)) = &clause {
                if let Some(note) = comment.map(str::trim).filter(|c| c.len() >= 2) {
                    branch_clues
                        .entry((var_lower.clone(), val.clone()))
                        .or_insert_with(|| note.to_string());
                }
            }
            branch_stack.push(clause);
            continue;
        }

        // Record structural branch clues inside active `if $var == <val>` blocks
        if let Some(Some((var_lower, val))) = branch_stack.last() {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                branch_clues.entry((var_lower.clone(), val.clone()))
            {
                if let Some(clue) = extract_branch_clue(code, comment) {
                    entry.insert(clue);
                }
            }
        }

        let Some(section) = active_section.as_ref() else {
            continue;
        };
        if !tracked_keys.contains(section) && !section.starts_with("commandlist") {
            continue;
        }

        let Some((lhs, rhs)) = code.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = rhs.trim();
        let entry = sections.entry(section.clone()).or_default();

        if key.eq_ignore_ascii_case("type") && val.eq_ignore_ascii_case("cycle") {
            entry.explicit_cycle = true;
            continue;
        }
        if key.eq_ignore_ascii_case("run") {
            let target = val.to_ascii_lowercase();
            if target.starts_with("commandlist") {
                entry.called_commandlists.push(target);
            }
            continue;
        }
        if key.starts_with('$') {
            let values = parse_csv_values(val);
            if values.len() >= 2 {
                entry.assignments.push(VarCycleAssignment {
                    var_name: key.to_string(),
                    values,
                    inline_labels: parse_comment_labels(comment),
                });
            }
        }
    }

    let mut out = HashMap::with_capacity(tracked_keys.len());
    for section in tracked_keys {
        let mut assignments = Vec::new();
        let mut visited = HashSet::new();
        collect_assignments_recursive(&section, &sections, &mut visited, 0, &mut assignments);

        let explicitly_cycle = sections
            .get(&section)
            .is_some_and(|info| info.explicit_cycle);
        let is_cycle = explicitly_cycle || !assignments.is_empty();

        let inferred_var_label = summarize_inferred_var_labels(
            &assignments,
            section_comments.get(&section).map(String::as_str),
        );

        if !is_cycle || assignments.is_empty() {
            out.insert(
                section,
                IniKeyControlSummary {
                    is_cycle,
                    raw_values: Vec::new(),
                    value_summary: None,
                    cycle_labels: Vec::new(),
                    inferred_var_label,
                },
            );
            continue;
        }

        let mut all_raw_values = Vec::new();
        let mut all_cycle_labels = Vec::new();
        let mut var_summaries = Vec::new();
        let multi_var = assignments.len() > 1;

        for assign in &assignments {
            let var_lower = assign.var_name.to_ascii_lowercase();
            let mut per_value_parts = Vec::with_capacity(assign.values.len());
            let mut has_descriptive_label = false;

            for (idx, val) in assign.values.iter().enumerate() {
                all_raw_values.push(val.clone());
                let resolved = assign
                    .inline_labels
                    .get(idx)
                    .cloned()
                    .or_else(|| branch_clues.get(&(var_lower.clone(), val.clone())).cloned());
                if let Some(label) = resolved {
                    has_descriptive_label = true;
                    let item = format!("{val}: {label}");
                    all_cycle_labels.push(item.clone());
                    per_value_parts.push(item);
                } else {
                    per_value_parts.push(val.clone());
                }
            }

            let joined = if has_descriptive_label {
                per_value_parts.join(", ")
            } else {
                assign.values.join(", ")
            };
            if multi_var {
                var_summaries.push(format!("{}: {joined}", assign.var_name));
            } else {
                var_summaries.push(joined);
            }
        }

        out.insert(
            section,
            IniKeyControlSummary {
                is_cycle: true,
                raw_values: all_raw_values,
                value_summary: Some(var_summaries.join(" · ")),
                cycle_labels: all_cycle_labels,
                inferred_var_label,
            },
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::library::application::ini::document::parse_key_bindings_from_decoded;

    #[test]
    fn resolves_commandlist_cycles_and_branch_labels() {
        let ini = r#"
[KeyOutfit]
key = K
run = CommandListOutfitCycle

[CommandListOutfitCycle]
$outfit = 0, 1, 2 ; Default, Coat, Hat

[TextureOverrideOutfit]
if $outfit == 1
    ps-t0 = ResourceAyakaCoat
elif $outfit == 2 ; Summer Hat
    ps-t0 = ResourceAyakaHat
endif
"#;
        let bindings = parse_key_bindings_from_decoded(ini, true);
        let lines: Vec<String> = ini.lines().map(str::to_string).collect();
        let summaries = analyze_ini_key_controls(&lines, &bindings);
        let summary = summaries.get("keyoutfit").expect("keyoutfit cycle");
        assert!(summary.is_cycle);
        assert_eq!(summary.raw_values, vec!["0", "1", "2"]);
        assert_eq!(
            summary.value_summary.as_deref(),
            Some("0: Default, 1: Coat, 2: Hat")
        );
    }

    #[test]
    fn collects_multiple_variables_in_single_key_section() {
        let ini = r#"
[KeyDual]
key = L
$hair = 0, 1
$glasses = 0, 1
"#;
        let bindings = parse_key_bindings_from_decoded(ini, true);
        let lines: Vec<String> = ini.lines().map(str::to_string).collect();
        let summaries = analyze_ini_key_controls(&lines, &bindings);
        let summary = summaries.get("keydual").expect("keydual");
        assert!(summary.is_cycle);
        assert_eq!(
            summary.value_summary.as_deref(),
            Some("$hair: 0, 1 · $glasses: 0, 1")
        );
    }

    #[test]
    fn infers_readable_part_labels_for_numbered_keyswap_sections_and_falls_back() {
        let ini = r#"
[KeySwap01]
key = z
type = cycle
$Tail = 0,1,2,3
$creditinfo = 0

[KeySwap06]
key = 6
type = cycle
$LegsAcc = 0,1,2,3

[KeySwap09]
key = 5
type = cycle
$swapvar = 0,1
"#;
        let bindings = parse_key_bindings_from_decoded(ini, true);
        let lines: Vec<String> = ini.lines().map(str::to_string).collect();
        let summaries = analyze_ini_key_controls(&lines, &bindings);
        assert_eq!(
            resolve_ini_control_label(
                "KeySwap01",
                summaries["keyswap01"].inferred_var_label.as_deref()
            ),
            "Tail"
        );
        assert_eq!(
            resolve_ini_control_label(
                "KeySwap06",
                summaries["keyswap06"].inferred_var_label.as_deref()
            ),
            "Legs Acc"
        );
        assert_eq!(
            resolve_ini_control_label(
                "KeySwap09",
                summaries["keyswap09"].inferred_var_label.as_deref()
            ),
            "KeySwap09"
        );
    }

    #[test]
    fn handles_comment_fallback_dot_prefix_multi_var_and_trailing_digits() {
        let ini = r#"
[Key.LEFT]
key = VK_LEFT
type = hold

[KeybodyCrystal]
key = 9
type = cycle
$bodyCrystal = 0,1

[KeySwap1]
key = 5
type = cycle
$hair1 = 0,1
$hair2 = 0,1

[KeySwap10]
key = 7
type = cycle
$jacket = 0,1
$necktie = 0,1

[KeySwap17]
key = u
type = cycle
$BoobsTape = 0,1
$PussyTape = 0,1
$leotard1 = 0,1

; transparency
[KeySwap9]
key = 8
type = cycle
$temp9 = 0,1,2,3

; "cloth" (didn't know how to call it, sorry)
[KeySwap7]
key = 6
type = cycle
$temp7 = 0,1
"#;
        let bindings = parse_key_bindings_from_decoded(ini, true);
        let lines: Vec<String> = ini.lines().map(str::to_string).collect();
        let summaries = analyze_ini_key_controls(&lines, &bindings);
        assert_eq!(resolve_ini_control_label("Key.LEFT", None), "LEFT");
        assert_eq!(
            resolve_ini_control_label("KeybodyCrystal", None),
            "Body Crystal"
        );
        assert_eq!(
            summaries["keyswap1"].inferred_var_label.as_deref(),
            Some("Hair")
        );
        assert_eq!(
            summaries["keyswap10"].inferred_var_label.as_deref(),
            Some("Jacket, Necktie")
        );
        assert_eq!(
            summaries["keyswap17"].inferred_var_label.as_deref(),
            Some("Boobs Tape, Pussy Tape...")
        );
        assert_eq!(
            summaries["keyswap9"].inferred_var_label.as_deref(),
            Some("Transparency")
        );
        assert_eq!(
            summaries["keyswap7"].inferred_var_label.as_deref(),
            Some("Cloth")
        );
    }
}
