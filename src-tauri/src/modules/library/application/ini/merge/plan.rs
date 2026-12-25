//! Merge planning: namespace inference, load-order sorting, and deterministic collision renaming.

use std::collections::{HashMap, HashSet};

use super::model::{
    compare_rel_load_order, parse_merge_file, to_backslash, MergeFileInput, ParsedMergeFile,
};

#[derive(Debug, Clone)]
pub struct MergePlan {
    pub prefix: String,
    pub output_name: String,
    pub output_namespace: String,
    pub entries: Vec<ParsedMergeFile>,
    /// Per entry index: lowercased original section name -> new unique section name.
    pub section_renames: Vec<HashMap<String, String>>,
    /// Per entry index: lowercased original global variable name (no `$`) -> new unique var name (no `$`).
    pub variable_renames: Vec<HashMap<String, String>>,
    pub section_collisions: u32,
    pub variable_collisions: u32,
}

pub fn learn_mod_namespace_prefix(entries: &[ParsedMergeFile]) -> Result<String, String> {
    let mut found: HashMap<String, String> = HashMap::new();
    for src in entries {
        for r in &src.refs {
            let tok = &r.token;
            if !tok.contains('\\') {
                continue;
            }
            let lower = tok.to_ascii_lowercase();
            let Some(first_bs) = lower.find('\\') else {
                continue;
            };
            for target in entries {
                let needle = format!("\\{}\\", target.rel_bs.to_ascii_lowercase());
                let Some(idx) = lower.find(&needle) else {
                    continue;
                };
                if idx < first_bs + 1 {
                    continue;
                }
                let last = &tok[idx + needle.len()..];
                let exists = target.sections.iter().any(|s| {
                    s.short_name.eq_ignore_ascii_case(last) || s.name.eq_ignore_ascii_case(last)
                });
                if !exists {
                    continue;
                }
                let prefix = &tok[first_bs + 1..idx];
                found.insert(prefix.to_ascii_lowercase(), prefix.to_string());
            }
        }
    }

    if found.len() > 1 {
        let mut candidates: Vec<String> = found.into_values().collect();
        candidates.sort();
        return Err(format!(
            "Ambiguous mod root namespace prefix candidates: {}",
            candidates.join(" / ")
        ));
    }

    Ok(found.into_values().next().unwrap_or_default())
}

pub fn build_merge_plan(inputs: &[MergeFileInput], output_name: &str) -> Result<MergePlan, String> {
    let mut usable: Vec<&MergeFileInput> = inputs
        .iter()
        .filter(|f| f.rel_path.to_ascii_lowercase().ends_with(".ini"))
        .filter(|f| {
            !f.rel_path
                .split('/')
                .any(|seg| seg.to_ascii_lowercase().starts_with("disabled"))
        })
        .collect();

    if usable.len() < 2 {
        return Err(format!(
            "At least 2 active .ini files are required to merge (found {})",
            usable.len()
        ));
    }

    usable.sort_by(|a, b| {
        compare_rel_load_order(&to_backslash(&a.rel_path), &to_backslash(&b.rel_path))
    });

    let initial_entries: Vec<ParsedMergeFile> = usable
        .iter()
        .map(|f| parse_merge_file(f, to_backslash(&f.rel_path)))
        .collect();

    let prefix = learn_mod_namespace_prefix(&initial_entries)?;
    let entries: Vec<ParsedMergeFile> = if prefix.is_empty() {
        initial_entries
    } else {
        usable
            .iter()
            .map(|f| {
                let ns = format!("{prefix}\\{}", to_backslash(&f.rel_path));
                parse_merge_file(f, ns)
            })
            .collect()
    };

    let output_namespace = if prefix.is_empty() {
        output_name.to_string()
    } else {
        format!("{prefix}\\{output_name}")
    };

    let mut used_sections: HashSet<String> = HashSet::new();
    let mut section_renames = vec![HashMap::new(); entries.len()];
    let mut section_collisions = 0u32;

    for (entry_idx, entry) in entries.iter().enumerate() {
        let stem = file_slug(&entry.rel_path);
        for sec in &entry.sections {
            if sec.is_global || sec.prefix.is_none() {
                continue;
            }
            let lower = sec.name.to_ascii_lowercase();
            if used_sections.insert(lower.clone()) {
                continue;
            }
            section_collisions += 1;
            let mut candidate = format!("{}_{}", sec.name, stem);
            let mut n = 2usize;
            while used_sections.contains(&candidate.to_ascii_lowercase()) {
                candidate = format!("{}_{}_{}", sec.name, stem, n);
                n += 1;
            }
            used_sections.insert(candidate.to_ascii_lowercase());
            section_renames[entry_idx].insert(lower, candidate);
        }
    }

    let mut used_vars: HashSet<String> = HashSet::new();
    let mut variable_renames = vec![HashMap::new(); entries.len()];
    let mut variable_collisions = 0u32;

    for (entry_idx, entry) in entries.iter().enumerate() {
        let stem = file_slug(&entry.rel_path);
        let mut vars: Vec<&String> = entry.global_vars.iter().collect();
        vars.sort();
        for var in vars {
            if used_vars.insert(var.clone()) {
                continue;
            }
            variable_collisions += 1;
            let mut candidate = format!("{}_{}", var, stem);
            let mut n = 2usize;
            while used_vars.contains(&candidate.to_ascii_lowercase()) {
                candidate = format!("{}_{}_{}", var, stem, n);
                n += 1;
            }
            used_vars.insert(candidate.to_ascii_lowercase());
            variable_renames[entry_idx].insert(var.clone(), candidate);
        }
    }

    Ok(MergePlan {
        prefix,
        output_name: output_name.to_string(),
        output_namespace,
        entries,
        section_renames,
        variable_renames,
        section_collisions,
        variable_collisions,
    })
}

fn file_slug(rel_path: &str) -> String {
    let raw = rel_path.trim_end_matches(".ini").trim_end_matches(".INI");
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "mod".to_string()
    } else {
        trimmed.to_string()
    }
}
