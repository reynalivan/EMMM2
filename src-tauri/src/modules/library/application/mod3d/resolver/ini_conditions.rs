use super::MAX_COMMAND_LIST_DEPTH;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct ParsedSection<'a> {
    pub(super) name: String,
    pub(super) lines: Vec<&'a str>,
}

pub(super) fn parse_sections<'a>(raw_lines: &'a [String]) -> Vec<ParsedSection<'a>> {
    let mut sections: Vec<ParsedSection<'a>> = Vec::new();
    let mut index_by_lower: BTreeMap<String, usize> = BTreeMap::new();
    let mut active_idx: Option<usize> = None;

    for line in raw_lines {
        let stripped = strip_comment(line);
        if stripped.is_empty() {
            continue;
        }
        if let Some(header) = stripped
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            let clean_name = header.trim();
            if clean_name.is_empty() {
                active_idx = None;
                continue;
            }
            let key = clean_name.to_ascii_lowercase();
            let idx = *index_by_lower.entry(key).or_insert_with(|| {
                let next = sections.len();
                sections.push(ParsedSection {
                    name: clean_name.to_string(),
                    lines: Vec::new(),
                });
                next
            });
            active_idx = Some(idx);
            continue;
        }
        if let Some(idx) = active_idx {
            sections[idx].lines.push(line.as_str());
        }
    }
    sections
}

pub(super) fn strip_comment(line: &str) -> &str {
    crate::modules::library::application::ini::syntax::strip_3dmigoto_comment(line)
}

#[derive(Debug, Clone)]
pub(super) struct ConditionedLine<'a> {
    pub(super) line: &'a str,
    pub(super) condition: Option<String>,
}

pub(super) fn is_frame_presence_var(var_lower: &str) -> bool {
    let bare = var_lower.trim_start_matches('$');
    bare == "active"
        || bare.starts_with("active")
        || bare.ends_with("active")
        || bare == "inmenu"
        || bare == "hold"
        || bare == "first_run"
}

pub(super) fn extract_condition_vars(expr: &str) -> Vec<String> {
    let mut vars = Vec::new();
    let bytes = expr.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || matches!(bytes[i], b'_' | b'.' | b':' | b'-'))
            {
                i += 1;
            }
            if i > start + 1 {
                vars.push(expr[start..i].to_ascii_lowercase());
            }
        } else {
            i += 1;
        }
    }
    vars
}

/// Normalizes an INI `if`/`elif` predicate into a compact toggle expression, filtering out
/// transient frame-presence checks (`$active == 1`, `$inmenu == 0`) that are not user toggles.
pub(super) fn sanitize_condition_expr(raw: &str, toggle_vars: &BTreeSet<String>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split("&&").map(str::trim).collect();
    let mut kept = Vec::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        let vars = extract_condition_vars(part);
        // Strip 3DMigoto engine/pass predicates without any `$toggle` variable
        // (e.g. `DRAW_TYPE == 1`, `DRAW_TYPE == 4`, `VERTEX_COUNT > 0`) so they never block
        // matching peer `vb0` buffers against user `$toggle` draw branches.
        if vars.is_empty() {
            continue;
        }
        if vars.iter().all(|v| {
            if is_frame_presence_var(v) {
                return true;
            }
            if toggle_vars.is_empty() {
                return false;
            }
            // Keep variables that match `toggle_vars` directly OR by namespace tail
            // (`$\foo\swapvar` -> `$swapvar`), and NEVER strip variant-selector `$var == N`
            // predicates (`$swapvar`, `$variant`, `$costume`, etc.) that prevent cross-joining
            // mutually exclusive variant VB/IB pairs (e.g. `lumineblackswan`).
            let tail = v
                .rsplit_once('\\')
                .map(|(_, t)| format!("${t}"))
                .unwrap_or_else(|| v.clone());
            let in_toggles = toggle_vars.contains(v) || toggle_vars.contains(&tail);
            if in_toggles {
                return false;
            }
            let is_variant_like = tail.contains("swap")
                || tail.contains("var")
                || tail.contains("toggle")
                || tail.contains("outfit")
                || tail.contains("dress")
                || tail.contains("hair")
                || tail.contains("body")
                || tail.contains("mode")
                || tail.contains("state");
            !is_variant_like
        }) {
            continue;
        }
        kept.push(normalize_var_casing(part));
    }
    if kept.is_empty() {
        None
    } else {
        Some(kept.join(" && "))
    }
}

pub(super) fn normalize_var_casing(expr: &str) -> String {
    let mut out = String::with_capacity(expr.len());
    let chars: Vec<char> = expr.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' {
            out.push('$');
            i += 1;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '.' | ':' | '-'))
            {
                out.push(chars[i].to_ascii_lowercase());
                i += 1;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn combine_conditions(a: Option<&str>, b: Option<&str>) -> Option<String> {
    match (
        a.map(str::trim).filter(|s| !s.is_empty()),
        b.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (None, None) => None,
        (Some(x), None) | (None, Some(x)) => Some(x.to_string()),
        (Some(x), Some(y)) if x == y => Some(x.to_string()),
        (Some(x), Some(y)) => Some(format!("({x}) && ({y})")),
    }
}

pub(super) fn parse_if_directive(clean_line: &str) -> Option<&str> {
    let lower = clean_line.to_ascii_lowercase();
    if let Some(after) = lower.strip_prefix("if") {
        if after.starts_with(char::is_whitespace) || after.starts_with('(') {
            return Some(clean_line[2..].trim());
        }
    }
    None
}

pub(super) fn parse_elif_directive(clean_line: &str) -> Option<&str> {
    let lower = clean_line.to_ascii_lowercase();
    if let Some(after) = lower.strip_prefix("elif") {
        if after.starts_with(char::is_whitespace) || after.starts_with('(') {
            return Some(clean_line[4..].trim());
        }
    }
    if let Some(after) = lower.strip_prefix("else if") {
        if after.starts_with(char::is_whitespace) || after.starts_with('(') {
            return Some(clean_line[7..].trim());
        }
    }
    None
}

#[derive(Debug, Clone)]
pub(super) struct CondFrame {
    current: Option<String>,
    negated_priors: Vec<String>,
}

fn current_stack_condition(stack: &[CondFrame]) -> Option<String> {
    let mut clauses = Vec::new();
    for frame in stack {
        for neg in &frame.negated_priors {
            clauses.push(format!("!({neg})"));
        }
        if let Some(cur) = &frame.current {
            clauses.push(cur.clone());
        }
    }
    if clauses.is_empty() {
        None
    } else if clauses.len() == 1 {
        Some(clauses[0].clone())
    } else {
        Some(clauses.join(" && "))
    }
}

pub(super) fn expand_section_lines_conditioned<'a>(
    section: &ParsedSection<'a>,
    sections: &BTreeMap<String, &ParsedSection<'a>>,
    visited: &mut BTreeSet<String>,
    depth: usize,
    toggle_vars: &BTreeSet<String>,
    inherited_cond: Option<&str>,
) -> Vec<ConditionedLine<'a>> {
    let mut expanded = Vec::new();
    let mut cond_stack: Vec<CondFrame> = Vec::new();

    for line in &section.lines {
        let clean = strip_comment(line);
        if clean.is_empty() {
            continue;
        }
        let lower = clean.to_ascii_lowercase();

        if let Some(expr) = parse_if_directive(clean) {
            cond_stack.push(CondFrame {
                current: sanitize_condition_expr(expr, toggle_vars),
                negated_priors: Vec::new(),
            });
            continue;
        }
        if let Some(expr) = parse_elif_directive(clean) {
            if let Some(top) = cond_stack.last_mut() {
                if let Some(prev) = top.current.take() {
                    top.negated_priors.push(prev);
                }
                top.current = sanitize_condition_expr(expr, toggle_vars);
            }
            continue;
        }
        if lower == "else" {
            if let Some(top) = cond_stack.last_mut() {
                if let Some(prev) = top.current.take() {
                    top.negated_priors.push(prev);
                }
                top.current = None;
            }
            continue;
        }
        if lower == "endif" {
            cond_stack.pop();
            continue;
        }

        let local_cond = current_stack_condition(&cond_stack);
        let eff_cond = combine_conditions(inherited_cond, local_cond.as_deref());

        if depth < MAX_COMMAND_LIST_DEPTH {
            if let Some((key, value)) = clean.split_once('=') {
                if key.trim().eq_ignore_ascii_case("run") {
                    let target_key = value.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
                    if let Some(target_section) = sections.get(&target_key) {
                        if visited.insert(target_key.clone()) {
                            expanded.extend(expand_section_lines_conditioned(
                                target_section,
                                sections,
                                visited,
                                depth + 1,
                                toggle_vars,
                                eff_cond.as_deref(),
                            ));
                            visited.remove(&target_key);
                            continue;
                        }
                    }
                }
            }
        }

        expanded.push(ConditionedLine {
            line,
            condition: eff_cond,
        });
    }
    expanded
}
