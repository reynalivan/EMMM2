//! Post-merge verification invariants (V4–V11) and reusable `mod_health` diagnostics.

use std::collections::HashSet;
use std::path::Path;

use super::apply::{resolve_relative_from_file, MergeApplyOutput};
use super::model::{parse_merge_file, to_backslash, MergeFileInput, ParsedMergeFile};
use super::plan::MergePlan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeInvariantResult {
    pub code: &'static str,
    pub label: &'static str,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeHealthFinding {
    pub code: &'static str,
    pub message: String,
    pub file_path: String,
    pub line: u64,
}

/// Runs V4, V5, V6, V7, V9, V10, and V11 against a planned and applied merge.
pub fn verify_merge_plan(
    plan: &MergePlan,
    output: &MergeApplyOutput,
    file_exists: impl Fn(&str) -> bool,
) -> Vec<MergeInvariantResult> {
    let out_model = parse_merge_file(
        &MergeFileInput {
            rel_path: plan.output_name.clone(),
            text: output.text.clone(),
        },
        plan.output_namespace.clone(),
    );

    let mut results = Vec::with_capacity(7);

    // V4: reference closure (unresolved external refs remain verbatim; total ref count preserved).
    let src_ref_count: usize = plan.entries.iter().map(|e| e.refs.len()).sum();
    let out_ref_count = out_model.refs.len();
    results.push(MergeInvariantResult {
        code: "V4",
        label: "Reference closure",
        ok: src_ref_count == out_ref_count,
        detail: format!("{out_ref_count}/{src_ref_count} reference directives preserved"),
    });

    // V5: path reachability (every path resolves to the exact same canonical relative path).
    let mut src_paths: Vec<String> = plan
        .entries
        .iter()
        .flat_map(|e| {
            e.paths
                .iter()
                .map(|p| resolve_relative_from_file(&e.rel_path, &p.raw_value).to_ascii_lowercase())
        })
        .collect();
    src_paths.sort();

    let mut out_paths: Vec<String> = out_model
        .paths
        .iter()
        .map(|p| resolve_relative_from_file(&plan.output_name, &p.raw_value).to_ascii_lowercase())
        .collect();
    out_paths.sort();

    let path_ok = src_paths == out_paths;
    results.push(MergeInvariantResult {
        code: "V5",
        label: "Path reachability",
        ok: path_ok,
        detail: if path_ok {
            format!("{} path directives resolve identically", src_paths.len())
        } else {
            format!(
                "Path set mismatch (source={}, output={})",
                src_paths.len(),
                out_paths.len()
            )
        },
    });

    // V6: dangling set parity (no new broken links).
    let src_dangling: HashSet<&String> = src_paths.iter().filter(|p| !file_exists(p)).collect();
    let out_dangling: HashSet<&String> = out_paths.iter().filter(|p| !file_exists(p)).collect();
    let dangling_ok = src_dangling == out_dangling;
    results.push(MergeInvariantResult {
        code: "V6",
        label: "Dangling link parity",
        ok: dangling_ok,
        detail: format!(
            "source dangling={}, output dangling={}",
            src_dangling.len(),
            out_dangling.len()
        ),
    });

    // V7: zero unclassified lines.
    let src_unc: usize = plan.entries.iter().map(|e| e.unclassified.len()).sum();
    let out_unc = out_model.unclassified.len();
    results.push(MergeInvariantResult {
        code: "V7",
        label: "Zero unclassified lines",
        ok: src_unc == 0 && out_unc == 0,
        detail: format!("source={src_unc}, output={out_unc}"),
    });

    // V9: ambiguous LHS identifiers do not collide with renamed sections.
    let v9_clashes = find_v9_ambiguous_clashes(&plan.entries, &plan.section_renames);
    results.push(MergeInvariantResult {
        code: "V9",
        label: "Ambiguous LHS safety",
        ok: v9_clashes.is_empty(),
        detail: if v9_clashes.is_empty() {
            "No ambiguous LHS collisions".to_string()
        } else {
            v9_clashes
                .iter()
                .map(|c| format!("{}:{} {}", c.file_path, c.line, c.message))
                .collect::<Vec<_>>()
                .join("; ")
        },
    });

    // V10: local $x does not collide with renamed globals.
    let v10_clashes = find_v10_local_var_clashes(&plan.entries, &plan.variable_renames);
    results.push(MergeInvariantResult {
        code: "V10",
        label: "Local variable scope safety",
        ok: v10_clashes.is_empty(),
        detail: if v10_clashes.is_empty() {
            "No local variable collisions".to_string()
        } else {
            v10_clashes
                .iter()
                .map(|c| format!("{}:{} {}", c.file_path, c.line, c.message))
                .collect::<Vec<_>>()
                .join("; ")
        },
    });

    // V11: no mutual include / include_recursive inside the merged file set.
    let v11_clashes = find_v11_mutual_includes(&plan.entries);
    results.push(MergeInvariantResult {
        code: "V11",
        label: "No mutual include cycles",
        ok: v11_clashes.is_empty(),
        detail: if v11_clashes.is_empty() {
            "No mutual includes detected".to_string()
        } else {
            v11_clashes
                .iter()
                .map(|c| format!("{}:{} {}", c.file_path, c.line, c.message))
                .collect::<Vec<_>>()
                .join("; ")
        },
    });

    results
}

/// Reusable read-only invariant checks (V9, V10, V11) for `mod_health`.
pub fn inspect_mod_ini_invariants(inputs: &[MergeFileInput]) -> Vec<MergeHealthFinding> {
    if inputs.is_empty() {
        return Vec::new();
    }
    let entries: Vec<ParsedMergeFile> = inputs
        .iter()
        .map(|f| parse_merge_file(f, to_backslash(&f.rel_path)))
        .collect();

    let mut findings = find_v11_mutual_includes(&entries);

    // Check duplicate global/section names interacting with ambiguous LHS or local vars.
    let mut section_renames = vec![std::collections::HashMap::new(); entries.len()];
    let mut seen_sections = HashSet::new();
    for (idx, entry) in entries.iter().enumerate() {
        for sec in &entry.sections {
            if sec.is_global || sec.prefix.is_none() {
                continue;
            }
            let lower = sec.name.to_ascii_lowercase();
            if !seen_sections.insert(lower.clone()) {
                section_renames[idx].insert(lower.clone(), lower);
            }
        }
    }
    findings.extend(find_v9_ambiguous_clashes(&entries, &section_renames));

    let mut var_renames = vec![std::collections::HashMap::new(); entries.len()];
    let mut seen_vars = HashSet::new();
    for (idx, entry) in entries.iter().enumerate() {
        for var in &entry.global_vars {
            if !seen_vars.insert(var.clone()) {
                var_renames[idx].insert(var.clone(), var.clone());
            }
        }
    }
    findings.extend(find_v10_local_var_clashes(&entries, &var_renames));

    findings
}

fn find_v9_ambiguous_clashes(
    entries: &[ParsedMergeFile],
    section_renames: &[std::collections::HashMap<String, String>],
) -> Vec<MergeHealthFinding> {
    let mut out = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        let renames = &section_renames[idx];
        if renames.is_empty() {
            continue;
        }
        for amb in &entry.ambiguous {
            if renames.contains_key(&amb.key.to_ascii_lowercase()) {
                out.push(MergeHealthFinding {
                    code: "AMBIGUOUS_LHS_COLLISION",
                    message: format!(
                        "Ambiguous assignment '{}' collides with a duplicate section name",
                        amb.key
                    ),
                    file_path: entry.rel_path.clone(),
                    line: amb.line_no as u64,
                });
            }
        }
    }
    out
}

fn find_v10_local_var_clashes(
    entries: &[ParsedMergeFile],
    variable_renames: &[std::collections::HashMap<String, String>],
) -> Vec<MergeHealthFinding> {
    let mut out = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        let renames = &variable_renames[idx];
        if renames.is_empty() {
            continue;
        }
        for local in &entry.local_refs {
            if renames.contains_key(&local.var_lower) {
                out.push(MergeHealthFinding {
                    code: "LOCAL_VAR_COLLISION",
                    message: format!(
                        "Local variable '${}' shares a name with a colliding global variable",
                        local.var_name
                    ),
                    file_path: entry.rel_path.clone(),
                    line: local.line_no as u64,
                });
            }
        }
    }
    out
}

fn find_v11_mutual_includes(entries: &[ParsedMergeFile]) -> Vec<MergeHealthFinding> {
    let in_set: HashSet<String> = entries
        .iter()
        .map(|e| to_backslash(&e.rel_path).to_ascii_lowercase())
        .collect();

    let mut out = Vec::new();
    for entry in entries {
        for p in &entry.paths {
            let resolved = resolve_relative_from_file(&entry.rel_path, &p.raw_value);
            let resolved_lower = resolved.to_ascii_lowercase();
            if p.directive == "include" && in_set.contains(&resolved_lower) {
                out.push(MergeHealthFinding {
                    code: "MUTUAL_INCLUDE_CYCLE",
                    message: format!(
                        "Active INI includes sibling '{}' — merging without removing include causes duplicate keybinds/sections",
                        p.raw_value
                    ),
                    file_path: entry.rel_path.clone(),
                    line: p.line_no as u64,
                });
            } else if p.directive == "include_recursive" {
                let prefix = format!("{}\\", resolved_lower.trim_end_matches('\\'));
                for other in entries {
                    let other_lower = to_backslash(&other.rel_path).to_ascii_lowercase();
                    if other_lower != to_backslash(&entry.rel_path).to_ascii_lowercase()
                        && (resolved_lower == "."
                            || resolved_lower.is_empty()
                            || other_lower.starts_with(&prefix)
                            || Path::new(&other.rel_path).parent().is_some_and(|dir| {
                                to_backslash(&dir.to_string_lossy()).to_ascii_lowercase()
                                    == resolved_lower
                            }))
                    {
                        out.push(MergeHealthFinding {
                            code: "MUTUAL_INCLUDE_CYCLE",
                            message: format!(
                                "include_recursive '{}' covers sibling '{}' — merging can load sections twice",
                                p.raw_value, other.rel_path
                            ),
                            file_path: entry.rel_path.clone(),
                            line: p.line_no as u64,
                        });
                    }
                }
            }
        }
    }
    out
}
