//! Optional non-destructive In-Game Hotkey Toggle Variant sidecar generator.
//!
//! Writes styled DDS files into `.emmm_glossy_variant/` and generates
//! `.emmm_glossy_variant.ini` with a persistent toggle variable so players can
//! switch Normal <-> Styled live in-game without overwriting original mod DDS files.

use super::detector::try_rel_unix_inside;
use super::processor::write_atomic;
use crate::shared::errors::AppError;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use walkdir::WalkDir;

pub const GLOSSY_VARIANT_INI: &str = ".emmm_glossy_variant.ini";
pub const GLOSSY_VARIANT_DIR: &str = ".emmm_glossy_variant";
pub const DEFAULT_VARIANT_HOTKEY: &str = "ctrl alt g";

fn re_section() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^\s*\[([^\]]+)\]\s*$").expect("valid section regex"))
}

fn re_filename() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*filename\s*=\s*(.+?)\s*$").expect("valid filename regex")
    })
}

fn re_hash() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^\s*hash\s*=\s*([0-9a-f]{8})\b").expect("valid hash regex"))
}

/// Validates and normalizes an INI hotkey string (e.g. `"ctrl alt g"`, `"f8"`, `"shift k"`).
/// Falls back to `DEFAULT_VARIANT_HOTKEY` if empty or invalid.
pub fn sanitize_variant_hotkey(raw: Option<&str>) -> String {
    sanitize_variant_hotkey_with_default(raw, DEFAULT_VARIANT_HOTKEY)
}

/// Configuration for generating a non-destructive 3DMigoto hotkey toggle sidecar INI.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VariantSidecarSpec<'a> {
    pub ini_filename: &'a str,
    pub dir_name: &'a str,
    pub comment: &'a str,
    pub namespace: &'a str,
    pub toggle_var: &'a str,
    pub key_section: &'a str,
    pub resource_prefix: &'a str,
    pub command_list: &'a str,
    pub default_hotkey: &'a str,
}

const GLOSSY_SIDE_SPEC: VariantSidecarSpec<'static> = VariantSidecarSpec {
    ini_filename: GLOSSY_VARIANT_INI,
    dir_name: GLOSSY_VARIANT_DIR,
    comment: "; Managed by EMMM Skin & Material Studio (In-Game Hotkey Toggle Variant)",
    namespace: "EMMM\\GlossyVariant",
    toggle_var: "$emmm_gloss",
    key_section: "KeyEMMM_GlossToggle",
    resource_prefix: "EMMM_Gloss",
    command_list: "CommandListEMMM_GlossSwap",
    default_hotkey: DEFAULT_VARIANT_HOTKEY,
};

/// Validates and normalizes an INI hotkey string (e.g. `"ctrl alt g"`, `"f8"`, `"shift k"`).
/// Falls back to `fallback` if empty or invalid.
pub(crate) fn sanitize_variant_hotkey_with_default(raw: Option<&str>, fallback: &str) -> String {
    let candidate = raw.unwrap_or("").trim().to_ascii_lowercase();
    if candidate.is_empty() {
        return fallback.to_string();
    }
    let tokens: Vec<&str> = candidate.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 4 {
        return fallback.to_string();
    }
    let valid_token = |tok: &str| -> bool {
        if matches!(
            tok,
            "ctrl"
                | "alt"
                | "shift"
                | "no_ctrl"
                | "no_alt"
                | "no_shift"
                | "no_modifiers"
                | "tab"
                | "space"
                | "enter"
                | "backspace"
                | "up"
                | "down"
                | "left"
                | "right"
                | "home"
                | "end"
                | "pgup"
                | "pgdn"
        ) {
            return true;
        }
        if tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphanumeric() {
            return true;
        }
        if let Some(rest) = tok.strip_prefix('f') {
            if let Ok(num) = rest.parse::<u8>() {
                return (1..=12).contains(&num);
            }
        }
        false
    };
    if tokens.iter().all(|t| valid_token(t)) {
        tokens.join(" ")
    } else {
        fallback.to_string()
    }
}

/// Flat, collision-safe relative filename inside a variant sidecar directory (preserves extension).
pub(crate) fn variant_asset_filename(rel_path: &str, default_ext: &str) -> String {
    let sanitized: String = rel_path
        .replace(['/', '\\'], "__")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.contains('.') {
        sanitized
    } else {
        format!("{sanitized}.{default_ext}")
    }
}

/// Ensures `dir_name/` exists inside `mod_root` and returns the output path for `rel_path`.
pub(crate) fn variant_asset_path(
    mod_root: &Path,
    dir_name: &str,
    rel_path: &str,
    default_ext: &str,
) -> Result<PathBuf, AppError> {
    let dir = mod_root.join(dir_name);
    fs::create_dir_all(&dir).map_err(|e| AppError::Io(e.to_string()))?;
    Ok(dir.join(variant_asset_filename(rel_path, default_ext)))
}

/// Flat, collision-safe relative filename inside `.emmm_glossy_variant/`.
pub fn variant_dds_filename(rel_path: &str) -> String {
    let sanitized = variant_asset_filename(rel_path, "dds");
    if sanitized.to_ascii_lowercase().ends_with(".dds") {
        sanitized
    } else {
        format!("{sanitized}.dds")
    }
}

/// Ensures `.emmm_glossy_variant/` exists and returns the output DDS path for `rel_path`.
pub fn variant_dds_path(mod_root: &Path, rel_path: &str) -> Result<PathBuf, AppError> {
    let dir = mod_root.join(GLOSSY_VARIANT_DIR);
    fs::create_dir_all(&dir).map_err(|e| AppError::Io(e.to_string()))?;
    Ok(dir.join(variant_dds_filename(rel_path)))
}

#[derive(Debug, Clone)]
struct IniResourceMatch {
    qualified_target: String,
    variant_rel_win: String,
    orig_rel_win: String,
}

fn re_namespace() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*namespace\s*=\s*(.+?)\s*$").expect("valid namespace regex")
    })
}

fn normalize_slash_lower(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_start_matches(".\\")
        .to_ascii_lowercase()
}

/// Scans non-sidecar mod `.ini` files for `[Resource...]` sections whose `filename` matches
/// one of `styled_map` (`orig_rel_path -> variant_filename`).
fn discover_matching_resources(
    mod_root: &Path,
    variant_dir_name: &str,
    styled_map: &BTreeMap<String, String>,
) -> (Vec<IniResourceMatch>, Option<String>) {
    // Build lookup by normalized full path and by bare filename fallback.
    let mut by_full: BTreeMap<String, (&str, &str)> = BTreeMap::new();
    let mut by_name: BTreeMap<String, (&str, &str)> = BTreeMap::new();
    for (orig, var_name) in styled_map {
        by_full.insert(
            normalize_slash_lower(orig),
            (orig.as_str(), var_name.as_str()),
        );
        if let Some(fname) = orig.rsplit(['/', '\\']).next() {
            by_name
                .entry(fname.to_ascii_lowercase())
                .or_insert((orig.as_str(), var_name.as_str()));
        }
    }

    let mut matches = Vec::new();
    let mut seen_resources = BTreeSet::new();
    let mut active_hash: Option<String> = None;

    for entry in WalkDir::new(mod_root)
        .max_depth(6)
        .into_iter()
        .filter_map(Result::ok)
        .take(500)
    {
        if !entry.file_type().is_file() || entry.file_type().is_symlink() {
            continue;
        }
        let path = entry.path();
        if path
            .ancestors()
            .skip(1)
            .take_while(|a| *a != mod_root)
            .any(|a| {
                let n = a
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                n.starts_with("disabled") || n.starts_with(".emmm_")
            })
        {
            continue;
        }
        let Some(rel_unix) = try_rel_unix_inside(mod_root, path) else {
            continue;
        };
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let name_lower = name.to_ascii_lowercase();
        if !name_lower.ends_with(".ini")
            || name_lower.starts_with("disabled")
            || name_lower.starts_with(".emmm_")
        {
            continue;
        }
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        let rel_dir = rel_unix
            .rsplit_once('/')
            .map(|(d, _)| normalize_slash_lower(d))
            .unwrap_or_default();

        let mut current_section: Option<String> = None;
        let mut file_namespace: Option<String> = None;
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }
            if current_section.is_none() {
                if let Some(cap) = re_namespace().captures(trimmed) {
                    let ns = cap[1].trim();
                    if !ns.is_empty() {
                        file_namespace = Some(ns.to_string());
                    }
                    continue;
                }
            }
            if let Some(cap) = re_section().captures(trimmed) {
                current_section = Some(cap[1].trim().to_string());
                continue;
            }
            let Some(sec) = current_section.as_deref() else {
                continue;
            };
            let sec_lower = sec.to_ascii_lowercase();
            if active_hash.is_none()
                && sec_lower.starts_with("textureoverride")
                && sec_lower.contains("position")
            {
                if let Some(cap) = re_hash().captures(trimmed) {
                    active_hash = Some(cap[1].to_ascii_lowercase());
                }
            }
            if !sec_lower.starts_with("resource") {
                continue;
            }
            if let Some(cap) = re_filename().captures(trimmed) {
                let fn_norm = normalize_slash_lower(&cap[1]);
                let joined = if rel_dir.is_empty() {
                    fn_norm.clone()
                } else {
                    format!("{rel_dir}\\{fn_norm}")
                };
                let hit = by_full
                    .get(&joined)
                    .or_else(|| fn_norm.rsplit('\\').next().and_then(|f| by_name.get(f)));
                if let Some((orig_rel, var_fname)) = hit {
                    let qualified_target = match file_namespace.as_deref() {
                        Some(ns) => {
                            let bare = if sec_lower.starts_with("resource") && sec.len() >= 8 {
                                &sec[8..]
                            } else {
                                sec
                            };
                            format!("Resource\\{ns}\\{bare}")
                        }
                        None => sec.to_string(),
                    };
                    if seen_resources.insert(qualified_target.to_ascii_lowercase()) {
                        let orig_win = orig_rel.replace('/', "\\");
                        let var_win = format!("{variant_dir_name}\\{var_fname}");
                        matches.push(IniResourceMatch {
                            qualified_target,
                            variant_rel_win: var_win,
                            orig_rel_win: orig_win,
                        });
                    }
                }
            }
        }
    }

    (matches, active_hash)
}

/// Generalized sidecar INI generator supporting arbitrary 3DMigoto `[Resource...]` assets (`.dds`, `.buf`, `.vb`).
pub(crate) fn write_resource_variant_sidecar_ini(
    mod_root: &Path,
    spec: &VariantSidecarSpec<'_>,
    hotkey: &str,
    styled_map: &BTreeMap<String, String>,
) -> Result<Option<String>, AppError> {
    if styled_map.is_empty() {
        return Ok(None);
    }
    let clean_key = sanitize_variant_hotkey_with_default(Some(hotkey), spec.default_hotkey);
    let (matches, _active_hash) = discover_matching_resources(mod_root, spec.dir_name, styled_map);

    if matches.is_empty() {
        return Ok(Some(format!(
            "Variant mode saved modified assets in {}/, but no matching [Resource...] INI sections were found for auto-toggle wiring.",
            spec.dir_name
        )));
    }

    let mut lines = vec![
        spec.comment.to_string(),
        format!("namespace = {}", spec.namespace),
        String::new(),
        "[Constants]".to_string(),
        format!("global persist {} = 1", spec.toggle_var),
        String::new(),
        format!("[{}]", spec.key_section),
        format!("key = {clean_key}"),
        "type = cycle".to_string(),
        format!("{} = 0,1", spec.toggle_var),
        String::new(),
    ];

    for (idx, item) in matches.iter().enumerate() {
        let orig_res = format!("Resource{}Orig_{idx}", spec.resource_prefix);
        let var_res = format!("Resource{}Var_{idx}", spec.resource_prefix);
        lines.push(format!("[{orig_res}]"));
        lines.push(format!("filename = {}", item.orig_rel_win));
        lines.push(String::new());
        lines.push(format!("[{var_res}]"));
        lines.push(format!("filename = {}", item.variant_rel_win));
        lines.push(String::new());
    }

    lines.push("[Present]".to_string());
    lines.push(format!("run = {}", spec.command_list));
    lines.push(String::new());
    lines.push(format!("[{}]", spec.command_list));
    lines.push(format!("if {} == 1", spec.toggle_var));
    for (idx, item) in matches.iter().enumerate() {
        lines.push(format!(
            "    {} = ref Resource\\{}\\{}Var_{idx}",
            item.qualified_target, spec.namespace, spec.resource_prefix
        ));
    }
    lines.push("else".to_string());
    for (idx, item) in matches.iter().enumerate() {
        lines.push(format!(
            "    {} = ref Resource\\{}\\{}Orig_{idx}",
            item.qualified_target, spec.namespace, spec.resource_prefix
        ));
    }
    lines.push("endif".to_string());
    lines.push(String::new());

    write_atomic(
        &mod_root.join(spec.ini_filename),
        lines.join("\n").as_bytes(),
    )?;
    Ok(None)
}

/// Removes a variant sidecar INI and its sibling asset directory if present.
pub(crate) fn remove_resource_variant_sidecar(
    mod_root: &Path,
    ini_filename: &str,
    dir_name: &str,
) -> bool {
    let mut removed = false;
    let ini_path = mod_root.join(ini_filename);
    if ini_path.is_file() && fs::remove_file(&ini_path).is_ok() {
        removed = true;
    }
    let dir_path = mod_root.join(dir_name);
    if dir_path.is_dir() && fs::remove_dir_all(&dir_path).is_ok() {
        removed = true;
    }
    removed
}

/// Generates `.emmm_glossy_variant.ini` wired to all matched `[Resource...]` DDS sections.
pub fn write_variant_sidecar_ini(
    mod_root: &Path,
    hotkey: &str,
    styled_map: &BTreeMap<String, String>,
) -> Result<Option<String>, AppError> {
    write_resource_variant_sidecar_ini(mod_root, &GLOSSY_SIDE_SPEC, hotkey, styled_map)
}

/// Removes `.emmm_glossy_variant.ini` and `.emmm_glossy_variant/` if present.
pub fn remove_variant_sidecar(mod_root: &Path) -> bool {
    remove_resource_variant_sidecar(mod_root, GLOSSY_VARIANT_INI, GLOSSY_VARIANT_DIR)
}

/// Writes a single unified `.emmm_glossy_variant.ini` cycling `$emmm_variant` across
/// `0 = Original` and `1..=variants.len()` isolated folders inside `.emmm_variants/<id>/`.
pub fn write_multi_variant_sidecar_ini(
    mod_root: &Path,
    dir_name: &str,
    cycle_key: &str,
    cycle_back: &str,
    variants: &[(String, BTreeMap<String, String>)],
) -> Result<Option<String>, AppError> {
    if variants.is_empty() {
        let ini_path = mod_root.join(GLOSSY_VARIANT_INI);
        if ini_path.is_file() {
            let _ = fs::remove_file(&ini_path);
        }
        return Ok(None);
    }

    let clean_key = sanitize_variant_hotkey_with_default(Some(cycle_key), "ctrl alt v");
    let clean_back = sanitize_variant_hotkey_with_default(Some(cycle_back), "ctrl alt shift v");
    let cycle_vals: Vec<String> = (0..=variants.len()).map(|i| i.to_string()).collect();

    // Build union map of all modified relative paths across every variant so Original restores cleanly.
    let mut union_map: BTreeMap<String, String> = BTreeMap::new();
    for (var_id, files) in variants {
        for (orig_rel, var_fname) in files {
            union_map
                .entry(orig_rel.clone())
                .or_insert_with(|| format!("{var_id}\\{var_fname}"));
        }
    }
    let (matches, _) = discover_matching_resources(mod_root, dir_name, &union_map);
    if matches.is_empty() {
        return Ok(Some(format!(
            "Saved {} variant(s) in {dir_name}/, but no matching [Resource...] INI sections were found for auto-cycle wiring.",
            variants.len()
        )));
    }

    let mut lines = vec![
        "; Managed by EMMM Mods Studio (Multi-Variant Hotkey Cycle)".to_string(),
        "namespace = EMMM\\StudioVariants".to_string(),
        String::new(),
        "[Constants]".to_string(),
        "global persist $emmm_variant = 1".to_string(),
        String::new(),
        "[KeyEMMM_VariantCycle]".to_string(),
        format!("key = {clean_key}"),
        format!("back = {clean_back}"),
        "type = cycle".to_string(),
        format!("$emmm_variant = {}", cycle_vals.join(",")),
        String::new(),
    ];

    // Emit Original baseline resources.
    for (idx, item) in matches.iter().enumerate() {
        lines.push(format!("[ResourceEMMM_VarOrig_{idx}]"));
        lines.push(format!("filename = {}", item.orig_rel_win));
        lines.push(String::new());
    }

    // Emit per-variant resource sections referencing `.emmm_variants\<id>\<file>`.
    for (slot_idx, (var_id, files)) in variants.iter().enumerate() {
        let slot_num = slot_idx + 1;
        for (idx, item) in matches.iter().enumerate() {
            let orig_key = item.orig_rel_win.replace('\\', "/").to_ascii_lowercase();
            let matched_file = files.iter().find_map(|(k, v)| {
                let k_norm = k.replace('\\', "/").to_ascii_lowercase();
                if k_norm == orig_key
                    || k_norm
                        .rsplit('/')
                        .next()
                        .zip(orig_key.rsplit('/').next())
                        .is_some_and(|(a, b)| a == b)
                {
                    Some(v.as_str())
                } else {
                    None
                }
            });
            let Some(var_fname) = matched_file else {
                continue;
            };
            lines.push(format!("[ResourceEMMM_Var{slot_num}_{idx}]"));
            lines.push(format!("filename = {dir_name}\\{var_id}\\{var_fname}"));
            lines.push(String::new());
        }
    }

    lines.push("[Present]".to_string());
    lines.push("run = CommandListEMMM_MultiVariantSwap".to_string());
    lines.push(String::new());
    lines.push("[CommandListEMMM_MultiVariantSwap]".to_string());
    for (slot_idx, (var_id, files)) in variants.iter().enumerate() {
        let slot_num = slot_idx + 1;
        let kw = if slot_idx == 0 { "if" } else { "else if" };
        lines.push(format!("{kw} $emmm_variant == {slot_num}"));
        let _ = var_id;
        for (idx, item) in matches.iter().enumerate() {
            let orig_key = item.orig_rel_win.replace('\\', "/").to_ascii_lowercase();
            let has_override = files.keys().any(|k| {
                let k_norm = k.replace('\\', "/").to_ascii_lowercase();
                k_norm == orig_key
                    || k_norm
                        .rsplit('/')
                        .next()
                        .zip(orig_key.rsplit('/').next())
                        .is_some_and(|(a, b)| a == b)
            });
            if has_override {
                lines.push(format!(
                    "    {} = ref Resource\\EMMM\\StudioVariants\\ResourceEMMM_Var{slot_num}_{idx}",
                    item.qualified_target
                ));
            } else {
                lines.push(format!(
                    "    {} = ref Resource\\EMMM\\StudioVariants\\ResourceEMMM_VarOrig_{idx}",
                    item.qualified_target
                ));
            }
        }
    }
    lines.push("else".to_string());
    for (idx, item) in matches.iter().enumerate() {
        lines.push(format!(
            "    {} = ref Resource\\EMMM\\StudioVariants\\ResourceEMMM_VarOrig_{idx}",
            item.qualified_target
        ));
    }
    lines.push("endif".to_string());
    lines.push(String::new());

    write_atomic(
        &mod_root.join(GLOSSY_VARIANT_INI),
        lines.join("\n").as_bytes(),
    )?;
    Ok(None)
}
