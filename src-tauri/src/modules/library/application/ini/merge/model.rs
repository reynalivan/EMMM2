//! Structural model for a single 3DMigoto `.ini` file inside a merge set.

use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

use super::spec::{
    is_flow_keyword, is_global_section, is_ini_param_token, is_namespaced_lhs_candidate,
    is_path_directive, is_reference_directive, is_scalar_directive, is_shader_slot_token,
    is_variable_token, section_prefix_of, strip_index_suffix,
};
use crate::modules::library::application::ini::syntax::strip_3dmigoto_comment;

static SECTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\[([^\]]+)\]\s*$").expect("valid section regex"));
static VAR_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$([A-Za-z0-9_]+)").expect("valid var token regex"));
static LOCAL_DECL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*local\s+\$([A-Za-z0-9_]+)\b").expect("valid local decl regex")
});
static GLOBAL_DECL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*global\s+(?:persist\s+)?\$([A-Za-z0-9_]+)\b")
        .expect("valid global decl regex")
});
static PRE_POST_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:post|pre|local|global(?:\s+persist)?|persist)\s+(.+)$")
        .expect("valid prefix regex")
});

#[derive(Debug, Clone)]
pub struct MergeFileInput {
    /// Relative path inside mod root using `/` separators.
    pub rel_path: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct MergeSection {
    pub name: String,
    pub short_name: String,
    pub prefix: Option<String>,
    pub is_global: bool,
    pub start_line: usize,
    pub end_line: usize,
    pub local_vars: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct PathEntry {
    pub line_no: usize,
    pub directive: String,
    pub raw_value: String,
}

#[derive(Debug, Clone)]
pub struct RefEntry {
    pub line_no: usize,
    pub directive: String,
    pub token: String,
}

#[derive(Debug, Clone)]
pub struct LocalRef {
    pub line_no: usize,
    pub var_lower: String,
    pub var_name: String,
}

#[derive(Debug, Clone)]
pub struct AmbiguousLhs {
    pub line_no: usize,
    pub key: String,
}

#[derive(Debug, Clone)]
pub struct UnclassifiedLine {
    pub line_no: usize,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct ParsedMergeFile {
    pub rel_path: String,
    pub rel_bs: String,
    pub namespace: String,
    pub lines: Vec<String>,
    pub sections: Vec<MergeSection>,
    pub global_vars: HashSet<String>,
    pub paths: Vec<PathEntry>,
    pub refs: Vec<RefEntry>,
    pub local_refs: Vec<LocalRef>,
    pub ambiguous: Vec<AmbiguousLhs>,
    pub unclassified: Vec<UnclassifiedLine>,
}

pub fn to_backslash(path: &str) -> String {
    path.replace('/', "\\")
}

pub fn compare_rel_load_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}

pub fn parse_merge_file(input: &MergeFileInput, namespace: String) -> ParsedMergeFile {
    let normalized = input.text.replace("\r\n", "\n");
    let lines: Vec<String> = normalized.split('\n').map(str::to_string).collect();
    let rel_bs = to_backslash(&input.rel_path);

    let mut sections: Vec<MergeSection> = Vec::new();
    let mut current_sec_idx: Option<usize> = None;
    let mut global_vars = HashSet::new();
    let mut paths = Vec::new();
    let mut refs = Vec::new();
    let mut local_refs = Vec::new();
    let mut ambiguous = Vec::new();
    let mut unclassified = Vec::new();

    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let code = strip_3dmigoto_comment(line).trim();
        if code.is_empty() {
            continue;
        }

        if let Some(caps) = SECTION_RE.captures(code) {
            if let Some(prev) = current_sec_idx {
                sections[prev].end_line = idx;
            }
            let full_name = caps[1].trim().to_string();
            let prefix = section_prefix_of(&full_name).map(str::to_string);
            let is_global = is_global_section(&full_name);
            sections.push(MergeSection {
                short_name: full_name.clone(),
                name: full_name,
                prefix,
                is_global,
                start_line: idx,
                end_line: lines.len(),
                local_vars: HashSet::new(),
            });
            current_sec_idx = Some(sections.len() - 1);
            continue;
        }

        let in_global_constants = current_sec_idx
            .and_then(|i| sections.get(i))
            .is_some_and(|s| s.name.eq_ignore_ascii_case("Constants"));

        if let Some(caps) = LOCAL_DECL_RE.captures(code) {
            let var_name = caps[1].to_string();
            let var_lower = var_name.to_ascii_lowercase();
            if let Some(i) = current_sec_idx {
                sections[i].local_vars.insert(var_lower.clone());
            }
            local_refs.push(LocalRef {
                line_no,
                var_lower,
                var_name,
            });
            continue;
        }

        if let Some(caps) = GLOBAL_DECL_RE.captures(code) {
            global_vars.insert(caps[1].to_ascii_lowercase());
        } else if in_global_constants {
            if let Some((lhs, _)) = code.split_once('=') {
                let lhs = lhs.trim();
                if let Some(var) = lhs.strip_prefix('$') {
                    if !var.is_empty() {
                        global_vars.insert(var.to_ascii_lowercase());
                    }
                }
            }
        }

        if let Some(first_word) = code.split_whitespace().next() {
            if is_flow_keyword(first_word) {
                record_local_var_uses(code, line_no, current_sec_idx, &sections, &mut local_refs);
                continue;
            }
        }

        let stripped = PRE_POST_RE
            .captures(code)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().trim())
            .unwrap_or(code);

        if let Some((raw_lhs, raw_rhs)) = stripped.split_once('=') {
            let lhs = raw_lhs.trim();
            let rhs = raw_rhs.trim();
            let base_lhs = strip_index_suffix(lhs);

            if is_path_directive(base_lhs) {
                paths.push(PathEntry {
                    line_no,
                    directive: base_lhs.to_ascii_lowercase(),
                    raw_value: rhs.to_string(),
                });
                continue;
            }

            if is_reference_directive(base_lhs) {
                if !rhs.is_empty() {
                    refs.push(RefEntry {
                        line_no,
                        directive: base_lhs.to_ascii_lowercase(),
                        token: rhs.to_string(),
                    });
                }
                continue;
            }

            if base_lhs.eq_ignore_ascii_case("namespace") {
                continue;
            }

            if is_variable_token(base_lhs)
                || is_ini_param_token(base_lhs)
                || is_shader_slot_token(base_lhs)
                || is_scalar_directive(base_lhs)
            {
                record_local_var_uses(code, line_no, current_sec_idx, &sections, &mut local_refs);
                continue;
            }

            if is_namespaced_lhs_candidate(lhs) {
                ambiguous.push(AmbiguousLhs {
                    line_no,
                    key: lhs.to_string(),
                });
                continue;
            }

            unclassified.push(UnclassifiedLine {
                line_no,
                text: code.to_string(),
            });
            continue;
        }

        // Non-assignment statements inside command lists / flow blocks (e.g. `return`, `break`)
        if matches!(
            stripped.to_ascii_lowercase().as_str(),
            "return" | "break" | "continue"
        ) {
            continue;
        }

        unclassified.push(UnclassifiedLine {
            line_no,
            text: code.to_string(),
        });
    }

    ParsedMergeFile {
        rel_path: input.rel_path.clone(),
        rel_bs,
        namespace,
        lines,
        sections,
        global_vars,
        paths,
        refs,
        local_refs,
        ambiguous,
        unclassified,
    }
}

fn record_local_var_uses(
    code: &str,
    line_no: usize,
    current_sec_idx: Option<usize>,
    sections: &[MergeSection],
    local_refs: &mut Vec<LocalRef>,
) {
    let Some(idx) = current_sec_idx else {
        return;
    };
    let locals = &sections[idx].local_vars;
    if locals.is_empty() {
        return;
    }
    for caps in VAR_TOKEN_RE.captures_iter(code) {
        let name = caps[1].to_string();
        let lower = name.to_ascii_lowercase();
        if locals.contains(&lower) {
            local_refs.push(LocalRef {
                line_no,
                var_lower: lower,
                var_name: name,
            });
        }
    }
}
