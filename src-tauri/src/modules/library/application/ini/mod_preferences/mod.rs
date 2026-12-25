use super::cycles::{analyze_ini_key_controls, format_ini_control_label};
use super::document::{
    list_ini_files, parse_ini_section_name, read_ini_document, IniDocument, IniReadMode,
    KeyBinding, LIVE_STATE_HELPER_INI,
};
use super::persist_stash::{
    evaluate_condition_checks, hash_live_mirror_const_name, live_helper_path, mod_stash_path,
    namespace_prefix_for_ini, parse_condition_equality_checks, parse_explicit_namespace,
};
use super::user_ini::{
    purge_orphaned_user_ini_vars, read_mod_user_ini_vars, read_mod_user_ini_vars_with_index,
    reset_mod_user_ini_vars, resolve_user_ini_path, strip_mod_prefix_from_entry_rel,
    write_mod_user_ini_vars, NamespaceIndex,
};
use super::write::{ensure_orig_backup_for_file, has_pending_orig_diff, save_ini_with_updates};
use crate::shared::errors::AppError;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static COMMAND_VAR_CYCLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(\$[A-Za-z_][A-Za-z0-9_\.]*)\s*=\s*([^;#\r\n]+)")
        .expect("valid var cycle regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModPreferenceControlKind {
    Toggle,
    Cycle,
    Number,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModPreferenceOptionDto {
    pub value: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModPreferenceVarDto {
    pub var_name: String,
    pub display_label: String,
    pub current_value: String,
    pub default_value: String,
    pub control_kind: ModPreferenceControlKind,
    pub allowed_options: Vec<ModPreferenceOptionDto>,
    pub key_binding: Option<String>,
    pub raw_user_ini_key: Option<String>,
    pub is_dirty_in_user_ini: bool,
    pub is_persisted: bool,
    pub can_auto_persist: bool,
    pub frame_reset_detected: bool,
    pub ini_rel_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModPreferenceKeySummaryDto {
    pub section_name: String,
    pub display_label: String,
    pub key: Option<String>,
    pub back: Option<String>,
    pub binding_type: Option<String>,
    pub is_disable_binding: bool,
    pub value_summary: Option<String>,
    pub is_condition_met: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModPreferencesDto {
    pub variables: Vec<ModPreferenceVarDto>,
    pub key_cycles: Vec<ModPreferenceKeySummaryDto>,
    pub has_user_ini: bool,
    pub user_ini_path: Option<String>,
    pub disable_binding: Option<String>,
    pub unpersisted_count: u32,
    pub has_orig_backup: bool,
    pub has_stash: bool,
    pub has_live_mirror: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, specta::Type)]
pub struct ModPreferenceUpdateEntry {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PersistUpgradeReportDto {
    pub updated_files: u32,
    pub updated_vars: u32,
    pub skipped_files: Vec<String>,
    pub frame_reset_skipped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BulkPersistReportDto {
    pub scanned_mods: u32,
    pub affected_mods: u32,
    pub unpersisted_vars: u32,
    pub updated_files: u32,
    pub updated_vars: u32,
    pub skipped_files: Vec<String>,
    pub mod_names: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct ParsedConstDecl {
    var_name: String,
    default_val: String,
    qualifier: Option<String>,
    is_global: bool,
    is_persisted: bool,
    line_idx: usize,
}

struct ParsedIniPreferenceData {
    ini_path: PathBuf,
    ini_rel_path: Option<String>,
    ini_rel_norm: String,
    explicit_ns: Option<String>,
    doc: IniDocument,
    const_decls: BTreeMap<String, ParsedConstDecl>,
    key_section_var_cycles: HashMap<String, Vec<(String, Vec<ModPreferenceOptionDto>)>>,
    commandlist_var_cycles: HashMap<String, Vec<ModPreferenceOptionDto>>,
}

/// Inspect active mod `.ini` persistent variables and `[Key*]` cycles alongside `<instance_path>/d3dx_user.ini`.
pub fn inspect_mod_preferences(
    instance_path: Option<&Path>,
    mods_path: &Path,
    mod_folder: &Path,
) -> Result<ModPreferencesDto, AppError> {
    inspect_mod_preferences_inner(instance_path, mods_path, mod_folder, None)
}

/// Same as `inspect_mod_preferences` but reuses a caller-built `NamespaceIndex`.
pub fn inspect_mod_preferences_with_index(
    instance_path: Option<&Path>,
    mods_path: &Path,
    mod_folder: &Path,
    ns_index: &NamespaceIndex,
) -> Result<ModPreferencesDto, AppError> {
    inspect_mod_preferences_inner(instance_path, mods_path, mod_folder, Some(ns_index))
}

fn inspect_mod_preferences_inner(
    instance_path: Option<&Path>,
    mods_path: &Path,
    mod_folder: &Path,
    ns_index: Option<&NamespaceIndex>,
) -> Result<ModPreferencesDto, AppError> {
    let user_ini_path = instance_path
        .filter(|p| !p.as_os_str().is_empty())
        .and_then(|p| resolve_user_ini_path(p).ok());
    let has_user_ini = user_ini_path.as_ref().is_some_and(|p| p.exists());
    let has_stash = mod_stash_path(mod_folder).is_file();
    let has_live_mirror = live_helper_path(mod_folder).is_file();

    let user_vars = match instance_path.filter(|p| !p.as_os_str().is_empty()) {
        Some(inst) => match ns_index {
            Some(index) => read_mod_user_ini_vars_with_index(inst, mods_path, mod_folder, index)
                .unwrap_or_default(),
            None => read_mod_user_ini_vars(inst, mods_path, mod_folder).unwrap_or_default(),
        },
        None => Vec::new(),
    };
    let mut live_mirror_by_const: HashMap<String, String> = HashMap::new();
    let mut user_by_rel_and_var: HashMap<(String, String), (String, String)> = HashMap::new();
    let mut user_by_var_fallback: HashMap<String, (String, String)> = HashMap::new();
    for entry in &user_vars {
        let var_lower = entry
            .var_name
            .trim()
            .trim_start_matches('$')
            .to_ascii_lowercase();
        let rel_norm = strip_mod_prefix_from_entry_rel(mods_path, mod_folder, &entry.ini_rel_path)
            .to_ascii_lowercase();
        if rel_norm.eq_ignore_ascii_case(LIVE_STATE_HELPER_INI)
            || rel_norm.ends_with(&format!("/{LIVE_STATE_HELPER_INI}"))
        {
            live_mirror_by_const.insert(var_lower, entry.value.clone());
            continue;
        }
        user_by_rel_and_var.insert(
            (rel_norm, var_lower.clone()),
            (entry.value.clone(), entry.raw_key.clone()),
        );
        user_by_var_fallback
            .entry(var_lower)
            .or_insert_with(|| (entry.value.clone(), entry.raw_key.clone()));
    }

    let importer_root = mods_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| instance_path.filter(|p| !p.as_os_str().is_empty()));

    let ini_files = list_ini_files(mod_folder).unwrap_or_default();
    let mut has_orig_backup = false;
    let mut mod_toggled_vars: HashSet<String> = HashSet::new();
    let mut mod_frame_reset_vars: HashSet<String> = HashSet::new();
    let mut parsed_inis: Vec<ParsedIniPreferenceData> = Vec::new();

    // Pass 1: parse all INIs and aggregate toggled/frame-reset scopes across the whole mod.
    for ini_path in ini_files {
        if !has_orig_backup && has_pending_orig_diff(&ini_path) {
            has_orig_backup = true;
        }
        let Ok(doc) = read_ini_document(&ini_path) else {
            continue;
        };
        let ini_rel_path = ini_path
            .strip_prefix(mod_folder)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"));
        let ini_rel_norm = ini_rel_path.as_deref().unwrap_or("").to_ascii_lowercase();

        let mut before_first_section = true;
        let mut explicit_ns: Option<String> = None;
        let mut in_constants = false;
        let mut in_present = false;
        let mut present_if_depth = 0usize;
        let mut current_section_lower = String::new();
        let mut const_decls: BTreeMap<String, ParsedConstDecl> = BTreeMap::new();
        let mut key_section_var_cycles: HashMap<
            String,
            Vec<(String, Vec<ModPreferenceOptionDto>)>,
        > = HashMap::new();
        let mut commandlist_var_cycles: HashMap<String, Vec<ModPreferenceOptionDto>> =
            HashMap::new();

        for (line_idx, line) in doc.raw_lines.iter().enumerate() {
            let trimmed = line.trim();
            if let Some(sec) = parse_ini_section_name(trimmed) {
                before_first_section = false;
                current_section_lower = sec.to_ascii_lowercase();
                in_constants = current_section_lower == "constants";
                in_present = current_section_lower == "present";
                present_if_depth = 0;
                continue;
            }
            if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
                continue;
            }
            if before_first_section {
                if let Some(ns) = parse_explicit_namespace(trimmed) {
                    explicit_ns = Some(ns);
                }
                continue;
            }
            if in_constants {
                if let Some(decl) = parse_constants_decl(trimmed, line_idx) {
                    let key_lower = decl
                        .var_name
                        .trim()
                        .trim_start_matches('$')
                        .to_ascii_lowercase();
                    const_decls.entry(key_lower).or_insert(decl);
                }
                continue;
            }

            if in_present {
                if update_present_if_depth(trimmed, &mut present_if_depth) {
                    continue;
                }
                if present_if_depth == 0 {
                    if let Some(caps) = COMMAND_VAR_CYCLE_RE.captures(trimmed) {
                        let var_lower = caps[1].trim().trim_start_matches('$').to_ascii_lowercase();
                        mod_frame_reset_vars.insert(var_lower);
                    }
                }
            }

            if current_section_lower.starts_with("key")
                || current_section_lower.starts_with("commandlist")
            {
                if let Some(caps) = COMMAND_VAR_CYCLE_RE.captures(trimmed) {
                    let var_lower = caps[1].trim().trim_start_matches('$').to_ascii_lowercase();
                    mod_toggled_vars.insert(var_lower.clone());
                    let values: Vec<&str> = caps[2]
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    if values.len() >= 2 {
                        let options: Vec<ModPreferenceOptionDto> = values
                            .into_iter()
                            .map(|val| ModPreferenceOptionDto {
                                value: val.to_string(),
                                label: None,
                            })
                            .collect();
                        if current_section_lower.starts_with("key") {
                            key_section_var_cycles
                                .entry(current_section_lower.clone())
                                .or_default()
                                .push((var_lower, options));
                        } else {
                            commandlist_var_cycles.entry(var_lower).or_insert(options);
                        }
                    }
                }
            }
        }

        parsed_inis.push(ParsedIniPreferenceData {
            ini_path,
            ini_rel_path,
            ini_rel_norm,
            explicit_ns,
            doc,
            const_decls,
            key_section_var_cycles,
            commandlist_var_cycles,
        });
    }

    // Pass 2: build variables (preserving per-INI bundle isolation), cycles, and live values.
    let mut vars_map: BTreeMap<(String, String), ModPreferenceVarDto> = BTreeMap::new();
    let mut pending_key_bindings: Vec<(KeyBinding, Option<String>)> = Vec::new();
    let mut disable_binding: Option<String> = None;

    for ini in &parsed_inis {
        for (key_lower, decl) in &ini.const_decls {
            let is_toggled = mod_toggled_vars.contains(key_lower);
            let rel_key = (ini.ini_rel_norm.clone(), key_lower.clone());
            let in_user_ini = user_by_rel_and_var.contains_key(&rel_key)
                || user_by_var_fallback.contains_key(key_lower);
            if !decl.is_persisted && !is_toggled && !in_user_ini {
                continue;
            }
            let frame_reset_detected = mod_frame_reset_vars.contains(key_lower);
            let is_local = decl.qualifier.as_deref() == Some("local");
            let can_auto_persist =
                !decl.is_persisted && is_toggled && !frame_reset_detected && !is_local;

            let mut current_value = decl.default_val.clone();
            let mut is_dirty_in_user_ini = false;
            if has_live_mirror
                && decl.is_global
                && !decl.is_persisted
                && !live_mirror_by_const.is_empty()
            {
                if let Some(ns_prefix) = importer_root.and_then(|root| {
                    namespace_prefix_for_ini(root, &ini.ini_path, ini.explicit_ns.as_deref())
                }) {
                    let mirror_const = hash_live_mirror_const_name(&ns_prefix, &decl.var_name);
                    if let Some(live_val) = live_mirror_by_const.get(&mirror_const) {
                        current_value = live_val.clone();
                        is_dirty_in_user_ini = live_val != &decl.default_val;
                    }
                }
            }

            vars_map
                .entry(rel_key)
                .or_insert_with(|| ModPreferenceVarDto {
                    display_label: format_var_label(&decl.var_name),
                    var_name: decl.var_name.clone(),
                    current_value,
                    default_value: decl.default_val.clone(),
                    control_kind: ModPreferenceControlKind::Text,
                    allowed_options: Vec::new(),
                    key_binding: None,
                    raw_user_ini_key: None,
                    is_dirty_in_user_ini,
                    is_persisted: decl.is_persisted,
                    can_auto_persist,
                    frame_reset_detected,
                    ini_rel_path: ini.ini_rel_path.clone(),
                });
        }
    }

    for ini in &parsed_inis {
        let key_controls = analyze_ini_key_controls(&ini.doc.raw_lines, &ini.doc.key_bindings);
        for binding in &ini.doc.key_bindings {
            let sec_lower = binding.section_name.to_ascii_lowercase();
            let summary = key_controls.get(&sec_lower);
            let is_disable = is_disable_key_binding(binding);
            if is_disable && disable_binding.is_none() {
                disable_binding = binding.key.clone();
            }

            if let Some(section_vars) = ini.key_section_var_cycles.get(&sec_lower) {
                let empty_labels: Vec<String> = Vec::new();
                let cycle_labels = summary.map(|s| &s.cycle_labels).unwrap_or(&empty_labels);
                attach_cycle_metadata(
                    &mut vars_map,
                    &ini.ini_rel_norm,
                    binding,
                    section_vars,
                    cycle_labels,
                );
            }

            pending_key_bindings.push((
                binding.clone(),
                summary.and_then(|s| s.value_summary.clone()),
            ));
        }

        for (var_lower, opts) in &ini.commandlist_var_cycles {
            for ((_, candidate_var), var_dto) in vars_map.iter_mut() {
                if candidate_var == var_lower && var_dto.allowed_options.is_empty() {
                    var_dto.allowed_options = opts.clone();
                }
            }
        }
    }

    // Merge direct d3dx_user.ini values (matched per-INI first, skipping .emmm_live_state.ini helper entries).
    let mut matched_raw_keys: HashSet<String> = HashSet::new();
    for ((_, var_lower), var_dto) in vars_map.iter_mut() {
        let rel_norm = var_dto
            .ini_rel_path
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some((live_val, raw_key)) = user_by_rel_and_var.get(&(rel_norm, var_lower.clone())) {
            var_dto.current_value = live_val.clone();
            var_dto.raw_user_ini_key = Some(raw_key.clone());
            var_dto.is_dirty_in_user_ini = live_val != &var_dto.default_value;
            matched_raw_keys.insert(raw_key.to_ascii_lowercase());
        } else if let Some((live_val, raw_key)) = user_by_var_fallback.get(var_lower) {
            if var_dto.is_persisted && !matched_raw_keys.contains(&raw_key.to_ascii_lowercase()) {
                var_dto.current_value = live_val.clone();
                var_dto.raw_user_ini_key = Some(raw_key.clone());
                var_dto.is_dirty_in_user_ini = live_val != &var_dto.default_value;
                matched_raw_keys.insert(raw_key.to_ascii_lowercase());
            }
        }
    }

    for ((rel_norm, var_lower), (live_val, raw_key)) in user_by_rel_and_var {
        if matched_raw_keys.contains(&raw_key.to_ascii_lowercase()) {
            continue;
        }
        vars_map.insert(
            (rel_norm.clone(), var_lower),
            ModPreferenceVarDto {
                display_label: format_var_label(raw_key.rsplit('\\').next().unwrap_or("$var")),
                var_name: raw_key.rsplit('\\').next().unwrap_or("$var").to_string(),
                current_value: live_val.clone(),
                default_value: live_val,
                control_kind: ModPreferenceControlKind::Text,
                allowed_options: Vec::new(),
                key_binding: None,
                raw_user_ini_key: Some(raw_key),
                is_dirty_in_user_ini: true,
                is_persisted: true,
                can_auto_persist: false,
                frame_reset_detected: false,
                ini_rel_path: (!rel_norm.is_empty()).then_some(rel_norm),
            },
        );
    }

    let mut unpersisted_count = 0u32;
    let mut live_values_by_var: HashMap<String, String> = HashMap::new();
    for var_dto in vars_map.values_mut() {
        var_dto.control_kind = infer_control_kind(var_dto);
        if !var_dto.is_persisted && var_dto.can_auto_persist {
            unpersisted_count += 1;
        }
        let key_lower = var_dto
            .var_name
            .trim()
            .trim_start_matches('$')
            .to_ascii_lowercase();
        live_values_by_var
            .entry(key_lower)
            .or_insert_with(|| var_dto.current_value.clone());
    }

    let key_cycles = pending_key_bindings
        .into_iter()
        .map(|(binding, value_summary)| {
            let checks = binding
                .condition
                .as_deref()
                .map(parse_condition_equality_checks)
                .unwrap_or_default();
            let is_condition_met = (!checks.is_empty())
                .then(|| evaluate_condition_checks(&checks, &live_values_by_var));
            let is_disable_binding = is_disable_key_binding(&binding);
            ModPreferenceKeySummaryDto {
                section_name: binding.section_name.clone(),
                display_label: format_ini_control_label(&binding.section_name),
                key: binding.key,
                back: binding.back,
                binding_type: binding.binding_type,
                is_disable_binding,
                value_summary,
                is_condition_met,
            }
        })
        .collect();

    Ok(ModPreferencesDto {
        variables: vars_map.into_values().collect(),
        key_cycles,
        has_user_ini,
        user_ini_path: user_ini_path.map(|p| p.to_string_lossy().to_string()),
        disable_binding,
        unpersisted_count,
        has_orig_backup,
        has_stash,
        has_live_mirror,
    })
}

fn attach_cycle_metadata(
    vars_map: &mut BTreeMap<(String, String), ModPreferenceVarDto>,
    ini_rel_norm: &str,
    binding: &KeyBinding,
    section_vars: &[(String, Vec<ModPreferenceOptionDto>)],
    cycle_labels: &[String],
) {
    let mut label_by_value: HashMap<&str, String> = HashMap::new();
    for entry in cycle_labels {
        if let Some((val, lbl)) = entry.split_once(':') {
            label_by_value.insert(val.trim(), lbl.trim().to_string());
        }
    }

    for (var_lower, opts) in section_vars {
        let labeled_opts: Vec<ModPreferenceOptionDto> = opts
            .iter()
            .map(|opt| ModPreferenceOptionDto {
                value: opt.value.clone(),
                label: opt
                    .label
                    .clone()
                    .or_else(|| label_by_value.get(opt.value.as_str()).cloned()),
            })
            .collect();

        let exact_key = (ini_rel_norm.to_string(), var_lower.clone());
        if let Some(var_dto) = vars_map.get_mut(&exact_key) {
            if var_dto.key_binding.is_none() {
                var_dto.key_binding = binding.key.clone();
            }
            if var_dto.allowed_options.is_empty() {
                var_dto.allowed_options = labeled_opts;
            }
            continue;
        }
        for ((_, candidate_var), var_dto) in vars_map.iter_mut() {
            if candidate_var == var_lower {
                if var_dto.key_binding.is_none() {
                    var_dto.key_binding = binding.key.clone();
                }
                if var_dto.allowed_options.is_empty() {
                    var_dto.allowed_options = labeled_opts.clone();
                }
            }
        }
    }
}

fn is_disable_key_binding(binding: &KeyBinding) -> bool {
    let sec_lower = binding.section_name.to_ascii_lowercase();
    let type_lower = binding
        .binding_type
        .as_deref()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    type_lower == "disable"
        || sec_lower.contains("disable")
        || binding
            .condition
            .as_deref()
            .is_some_and(|c| c.to_ascii_lowercase().contains("disable"))
}

fn infer_control_kind(var: &ModPreferenceVarDto) -> ModPreferenceControlKind {
    if var.allowed_options.len() == 2 {
        let vals: Vec<&str> = var.allowed_options.iter().map(|o| o.value.trim()).collect();
        if (vals == ["0", "1"] || vals == ["1", "0"])
            && var.allowed_options.iter().all(|o| o.label.is_none())
        {
            return ModPreferenceControlKind::Toggle;
        }
    }
    if var.allowed_options.len() >= 2 {
        return ModPreferenceControlKind::Cycle;
    }
    if (var.default_value == "0" || var.default_value == "1")
        && (var.current_value == "0" || var.current_value == "1")
    {
        return ModPreferenceControlKind::Toggle;
    }
    if var.current_value.trim().parse::<f64>().is_ok()
        && var.default_value.trim().parse::<f64>().is_ok()
    {
        return ModPreferenceControlKind::Number;
    }
    ModPreferenceControlKind::Text
}

fn format_var_label(var_name: &str) -> String {
    let bare = var_name
        .trim()
        .trim_start_matches('$')
        .replace(['_', '.'], " ");
    let trimmed = bare.trim();
    if trimmed.is_empty() {
        "Variable".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn apply_mod_preference_updates(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
    entries: &[ModPreferenceUpdateEntry],
) -> Result<usize, AppError> {
    let mut map = HashMap::with_capacity(entries.len());
    for entry in entries {
        let k = entry.key.trim();
        let v = entry.value.trim();
        if k.is_empty() || k.contains(['\r', '\n', '=']) || v.contains(['\r', '\n']) {
            return Err(AppError::Validation(
                "Invalid variable key or value".to_string(),
            ));
        }
        map.insert(k.to_string(), v.to_string());
    }
    write_mod_user_ini_vars(instance_path, mods_path, mod_folder, &map)
}

pub fn reset_preferences_to_defaults(
    instance_path: &Path,
    mods_path: &Path,
    mod_folder: &Path,
) -> Result<usize, AppError> {
    reset_mod_user_ini_vars(instance_path, mods_path, mod_folder)
}

pub fn purge_orphans(instance_path: &Path, mods_path: &Path) -> Result<usize, AppError> {
    purge_orphaned_user_ini_vars(instance_path, mods_path)
}

fn parse_scoped_update_key(raw_key: &str) -> (Option<String>, String) {
    if let Some((scope, var)) = raw_key.split_once("::") {
        let scope_norm = scope.trim().replace('\\', "/").to_ascii_lowercase();
        let var_lower = var.trim().trim_start_matches('$').to_ascii_lowercase();
        return ((!scope_norm.is_empty()).then_some(scope_norm), var_lower);
    }
    let normalized = raw_key.trim().replace('/', "\\");
    if let Some((prefix, tail)) = normalized.rsplit_once('\\') {
        let var_lower = tail.trim().trim_start_matches('$').to_ascii_lowercase();
        let scope_norm = prefix
            .trim_start_matches('$')
            .trim_matches('\\')
            .replace('\\', "/")
            .to_ascii_lowercase();
        return ((!scope_norm.is_empty()).then_some(scope_norm), var_lower);
    }
    let var_lower = normalized
        .trim()
        .trim_start_matches('$')
        .to_ascii_lowercase();
    (None, var_lower)
}

fn scope_matches_ini_rel(scope_norm: &str, ini_rel_norm: &str) -> bool {
    if scope_norm == ini_rel_norm {
        return true;
    }
    scope_norm.ends_with(&format!("/{ini_rel_norm}"))
}

/// Write active/selected variable values permanently as `global persist $var = <val>`
/// in the declaring `.ini`'s `[Constants]` section (after auto-creating `.emmm.orig` + `.bak`),
/// and mirror updates into `d3dx_user.ini` when present.
pub fn save_mod_preferences_to_ini(
    instance_path: Option<&Path>,
    mods_path: &Path,
    mod_folder: &Path,
    entries: &[ModPreferenceUpdateEntry],
) -> Result<(u32, Vec<PathBuf>), AppError> {
    if entries.is_empty() {
        return Ok((0, Vec::new()));
    }
    let mut scoped_updates: Vec<(String, String, String)> = Vec::new();
    let mut unscoped_updates: HashMap<String, String> = HashMap::new();
    let mut user_ini_map: HashMap<String, String> = HashMap::new();
    for entry in entries {
        let raw_key = entry.key.trim();
        let val = entry.value.trim();
        if raw_key.is_empty() || raw_key.contains(['\r', '\n', '=']) || val.contains(['\r', '\n']) {
            return Err(AppError::Validation(
                "Invalid variable key or value".to_string(),
            ));
        }
        let (scope_opt, short_var) = parse_scoped_update_key(raw_key);
        if short_var.is_empty() {
            return Err(AppError::Validation("Invalid variable name".to_string()));
        }
        if let Some(scope) = scope_opt {
            scoped_updates.push((scope, short_var, val.to_string()));
            // `write_mod_user_ini_vars` handles both full `$\...` keys and `ini_rel::var` keys.
            user_ini_map.insert(raw_key.to_string(), val.to_string());
        } else {
            unscoped_updates.insert(short_var, val.to_string());
            user_ini_map.insert(raw_key.to_string(), val.to_string());
        }
    }

    let ini_files = list_ini_files(mod_folder)?;
    let mut updated_count = 0u32;
    let mut touched_paths = Vec::new();

    for ini_path in ini_files {
        let Ok(doc) = read_ini_document(&ini_path) else {
            continue;
        };
        if doc.mode == IniReadMode::RawFallback {
            continue;
        }
        let ini_rel_norm = ini_path
            .strip_prefix(mod_folder)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/").to_ascii_lowercase())
            .unwrap_or_default();
        let (decls, _, _) = analyze_ini_toggle_scope(&doc.raw_lines);
        let mut line_updates = Vec::new();
        for decl in decls {
            if decl.qualifier.as_deref() == Some("local") {
                continue;
            }
            let key_lower = decl
                .var_name
                .trim()
                .trim_start_matches('$')
                .to_ascii_lowercase();
            let scoped_match = scoped_updates
                .iter()
                .rev()
                .find(|(scope, var, _)| {
                    *var == key_lower && scope_matches_ini_rel(scope, &ini_rel_norm)
                })
                .map(|(_, _, v)| v);
            let Some(new_val) = scoped_match.or_else(|| unscoped_updates.get(&key_lower)) else {
                continue;
            };
            let new_line =
                format_constants_var_line(&doc.raw_lines[decl.line_idx], &decl.var_name, new_val);
            if doc.raw_lines[decl.line_idx] != new_line {
                line_updates.push((decl.line_idx, new_line));
            }
        }
        if line_updates.is_empty() {
            continue;
        }
        ensure_orig_backup_for_file(&ini_path)?;
        save_ini_with_updates(&doc, &doc.source_hash, &line_updates)?;
        updated_count += line_updates.len() as u32;
        touched_paths.push(ini_path);
    }

    if let Some(inst) = instance_path.filter(|p| !p.as_os_str().is_empty()) {
        if resolve_user_ini_path(inst).is_ok_and(|p| p.exists()) {
            let _ = write_mod_user_ini_vars(inst, mods_path, mod_folder, &user_ini_map)?;
        }
    }

    Ok((updated_count, touched_paths))
}

mod persist_upgrade;
mod save_batch;
pub(crate) use persist_upgrade::collect_mod_ini_groups;
use persist_upgrade::{
    analyze_ini_toggle_scope, format_constants_var_line, parse_constants_decl,
    update_present_if_depth,
};
pub use persist_upgrade::{
    enable_all_mods_persist, enable_ini_files_persist, enable_mod_ini_persist,
    restore_mod_ini_orig_backups, scan_unpersisted_game_mods,
};
pub use save_batch::{
    save_all_active_mods_preferences, save_all_active_mods_preferences_for_roots,
    scan_active_mods_save_diff, scan_active_mods_save_diff_for_roots, BulkSaveStateReportDto,
    SaveStateVarDiffDto,
};

#[cfg(test)]
#[path = "../tests/mod_preferences_tests.rs"]
mod tests;
