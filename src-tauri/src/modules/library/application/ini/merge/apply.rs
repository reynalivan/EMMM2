//! Apply a `MergePlan` to produce merged `.ini` text plus structured rewrite notes.

use regex::Regex;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use super::model::{to_backslash, ParsedMergeFile};
use super::plan::MergePlan;
use super::spec::{is_path_directive, is_reference_directive, strip_index_suffix};
use crate::modules::library::application::ini::syntax::split_3dmigoto_code_and_comment;

static SECTION_HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s*\[)([^\]]+)(\]\s*)$").expect("valid section header regex"));
static VAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$([A-Za-z0-9_]+)").expect("valid var regex"));

#[derive(Debug, Clone)]
pub struct RewriteNote {
    pub file: String,
    pub line_no: usize,
    pub kind: &'static str,
    pub old_value: String,
    pub new_value: String,
}

#[derive(Debug, Clone)]
pub struct MergeApplyOutput {
    pub text: String,
    pub notes: Vec<RewriteNote>,
    pub rewritten_paths: u32,
    pub rewritten_refs: u32,
}

pub fn apply_merge_plan(plan: &MergePlan) -> MergeApplyOutput {
    let mut out_parts: Vec<String> = Vec::with_capacity(plan.entries.len() + 1);
    out_parts.push(format!(
        "; Merged by EMMM2 Multi-INI Merger ({} files)\n",
        plan.entries.len()
    ));

    let mut notes = Vec::new();
    let mut rewritten_paths = 0u32;
    let mut rewritten_refs = 0u32;

    let section_lookup = build_section_lookup(plan);

    for (entry_idx, entry) in plan.entries.iter().enumerate() {
        let sec_renames = &plan.section_renames[entry_idx];
        let var_renames = &plan.variable_renames[entry_idx];
        let mut file_lines: Vec<String> = Vec::with_capacity(entry.lines.len() + 2);
        file_lines.push(format!("; --- Source: {} ---", entry.rel_path));

        let mut current_locals: Option<&std::collections::HashSet<String>> = None;

        for (line_idx, line) in entry.lines.iter().enumerate() {
            let line_no = line_idx + 1;
            let comment_split = split_code_and_comment(line);
            let code = comment_split.0;
            let comment = comment_split.1;

            if code.trim().is_empty() {
                file_lines.push(line.clone());
                continue;
            }

            if let Some(caps) = SECTION_HEADER_RE.captures(code) {
                let name = caps[2].trim();
                current_locals = entry
                    .sections
                    .iter()
                    .find(|s| s.start_line == line_idx)
                    .map(|s| &s.local_vars);

                let new_name = sec_renames
                    .get(&name.to_ascii_lowercase())
                    .map(String::as_str)
                    .unwrap_or(name);
                if new_name != name {
                    notes.push(RewriteNote {
                        file: entry.rel_path.clone(),
                        line_no,
                        kind: "section_rename",
                        old_value: name.to_string(),
                        new_value: new_name.to_string(),
                    });
                }
                file_lines.push(format!("{}{}{}{}", &caps[1], new_name, &caps[3], comment));
                continue;
            }

            let mut rewritten_code = code.to_string();

            if let Some(eq_pos) = code.find('=') {
                let lhs = code[..eq_pos].trim();
                let rhs = code[eq_pos + 1..].trim();
                let base_lhs = strip_index_suffix(lhs);

                if is_path_directive(base_lhs) && !rhs.is_empty() {
                    let rewritten = rewrite_relative_path(&entry.rel_path, rhs, &plan.output_name);
                    if !rewritten.eq_ignore_ascii_case(rhs) {
                        rewritten_paths += 1;
                        notes.push(RewriteNote {
                            file: entry.rel_path.clone(),
                            line_no,
                            kind: "path_rewrite",
                            old_value: rhs.to_string(),
                            new_value: rewritten.clone(),
                        });
                    }
                    let prefix = &code[..eq_pos];
                    let leading_ws = code[eq_pos + 1..]
                        .chars()
                        .take_while(|c| c.is_whitespace())
                        .collect::<String>();
                    rewritten_code = format!("{prefix}={leading_ws}{rewritten}");
                } else if is_reference_directive(base_lhs) && !rhs.is_empty() {
                    if let Some(target_new) = resolve_ref_target(
                        entry_idx,
                        rhs,
                        sec_renames,
                        &section_lookup,
                        &plan.entries,
                    ) {
                        if !target_new.eq_ignore_ascii_case(rhs) {
                            rewritten_refs += 1;
                            notes.push(RewriteNote {
                                file: entry.rel_path.clone(),
                                line_no,
                                kind: "ref_rewrite",
                                old_value: rhs.to_string(),
                                new_value: target_new.clone(),
                            });
                        }
                        let prefix = &code[..eq_pos];
                        let leading_ws = code[eq_pos + 1..]
                            .chars()
                            .take_while(|c| c.is_whitespace())
                            .collect::<String>();
                        rewritten_code = format!("{prefix}={leading_ws}{target_new}");
                    }
                }
            }

            if !var_renames.is_empty() {
                rewritten_code = rewrite_variables(&rewritten_code, var_renames, current_locals);
            }

            file_lines.push(format!("{rewritten_code}{comment}"));
        }

        out_parts.push(file_lines.join("\n"));
    }

    MergeApplyOutput {
        text: out_parts.join("\n\n") + "\n",
        notes,
        rewritten_paths,
        rewritten_refs,
    }
}

fn split_code_and_comment(line: &str) -> (&str, &str) {
    split_3dmigoto_code_and_comment(line)
}

fn build_section_lookup(plan: &MergePlan) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (idx, entry) in plan.entries.iter().enumerate() {
        let renames = &plan.section_renames[idx];
        for sec in &entry.sections {
            let new_name = renames
                .get(&sec.name.to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| sec.name.clone());
            let fqn = format!("{}\\{}", entry.namespace, sec.name).to_ascii_lowercase();
            map.insert(fqn, new_name);
        }
    }
    map
}

fn resolve_ref_target(
    entry_idx: usize,
    raw_token: &str,
    local_renames: &HashMap<String, String>,
    fqn_lookup: &HashMap<String, String>,
    entries: &[ParsedMergeFile],
) -> Option<String> {
    let lower = raw_token.trim().to_ascii_lowercase();
    if let Some(renamed) = local_renames.get(&lower) {
        return Some(renamed.clone());
    }
    if let Some(target) = fqn_lookup.get(&lower) {
        return Some(target.clone());
    }
    // Check suffix match against another file's `rel_bs\SectionName`
    for target_entry in entries {
        let needle = format!("\\{}\\", target_entry.rel_bs.to_ascii_lowercase());
        if let Some(pos) = lower.find(&needle) {
            let sec_name = &raw_token[pos + needle.len()..];
            let candidate_fqn =
                format!("{}\\{}", target_entry.namespace, sec_name).to_ascii_lowercase();
            if let Some(mapped) = fqn_lookup.get(&candidate_fqn) {
                return Some(mapped.clone());
            }
        }
    }
    let _ = entry_idx;
    None
}

fn rewrite_variables(
    code: &str,
    var_renames: &HashMap<String, String>,
    current_locals: Option<&std::collections::HashSet<String>>,
) -> String {
    VAR_RE
        .replace_all(code, |caps: &regex::Captures| {
            let raw = &caps[1];
            let lower = raw.to_ascii_lowercase();
            if current_locals.is_some_and(|l| l.contains(&lower)) {
                return caps[0].to_string();
            }
            if let Some(new_name) = var_renames.get(&lower) {
                format!("${new_name}")
            } else {
                caps[0].to_string()
            }
        })
        .into_owned()
}

pub fn normalize_virtual_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(seg) => out.push(seg),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::Prefix(p) => out.push(p.as_os_str()),
        }
    }
    out
}

pub fn resolve_relative_from_file(rel_file: &str, raw_target: &str) -> String {
    let file_dir = Path::new(rel_file)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let target = raw_target.trim().replace('\\', "/");
    let joined = file_dir.join(target);
    let normalized = normalize_virtual_path(&joined);
    to_backslash(&normalized.to_string_lossy())
}

fn rewrite_relative_path(source_rel_file: &str, raw_target: &str, output_rel_file: &str) -> String {
    let out_dir = Path::new(output_rel_file)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    if out_dir.as_os_str().is_empty() {
        return resolve_relative_from_file(source_rel_file, raw_target);
    }
    resolve_relative_from_file(source_rel_file, raw_target)
}
