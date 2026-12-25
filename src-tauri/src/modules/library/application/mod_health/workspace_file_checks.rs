use super::super::ini::syntax::{
    extract_section_header, parse_syntax_diagnostics, strip_3dmigoto_comment,
};
use super::service::{assignment, condition_directive, strip_quotes};
use super::types::{ModHealthIssue, ModHealthSeverity};
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAX_SYNTAX_ISSUES_PER_FILE: usize = 5;
const MAX_ASSET_SCAN_ENTRIES: usize = 50_000;
const ASSET_EXTS: &[&str] = &["dds", "buf", "ib", "vb"];
const BUFFER_EXTS: &[&str] = &["buf", "ib", "vb"];
const SHADER_STAGE_KEYS: &[&str] = &["vs", "ps", "cs", "hs", "ds", "gs"];
const HELPER_DIR_NAMES: &[&str] = &["buffervalues", "shaderfixes", "shaders"];
const DDS_HEADER_MIN_LEN: u64 = 128;
const DDS_DX10_HEADER_MIN_LEN: u64 = 148;
const DDS_HEADER_STRUCT_SIZE: u32 = 124;

#[derive(Debug, Clone)]
pub(super) struct ResourceFileCheck {
    pub section: String,
    pub filename: String,
    pub stride: Option<u64>,
    pub is_shader: bool,
    pub line: u64,
}

#[derive(Debug, Clone, Default)]
pub(super) struct WorkspaceIniAnalysis {
    pub issues: Vec<ModHealthIssue>,
    pub resource_files: Vec<ResourceFileCheck>,
}

struct ParsedSection {
    name: String,
    fields: Vec<(String, String, u64)>,
}

fn make_file_issue(
    severity: ModHealthSeverity,
    code: &str,
    message: String,
    file_path: &str,
    section: Option<&str>,
    line: Option<u64>,
) -> ModHealthIssue {
    ModHealthIssue {
        severity,
        code: code.to_string(),
        message,
        file_path: Some(file_path.to_string()),
        section: section.map(str::to_string),
        line,
        library_id: None,
    }
}

/// Runs pure-content, cacheable diagnostics on a decoded active `Mods/` INI file.
pub(super) fn analyze_workspace_ini_content(
    lines: &[String],
    decoded_text: &str,
    relative_path: &str,
) -> WorkspaceIniAnalysis {
    let mut analysis = WorkspaceIniAnalysis::default();
    if decoded_text.trim().is_empty() {
        analysis.issues.push(make_file_issue(
            ModHealthSeverity::Error,
            "ini_empty",
            "INI file is empty (0 bytes or whitespace only).".to_string(),
            relative_path,
            None,
            None,
        ));
        return analysis;
    }

    let sections = collect_sections(lines);
    let declared_commandlists: HashSet<String> = sections
        .iter()
        .map(|s| s.name.to_ascii_lowercase())
        .filter(|name| name.starts_with("commandlist"))
        .collect();

    for section in &sections {
        inspect_section_conditions(section, relative_path, &mut analysis.issues);
        inspect_section_fields(
            section,
            &declared_commandlists,
            relative_path,
            &mut analysis,
        );
    }

    for diag in parse_syntax_diagnostics(decoded_text)
        .into_iter()
        .take(MAX_SYNTAX_ISSUES_PER_FILE)
    {
        analysis.issues.push(make_file_issue(
            ModHealthSeverity::Error,
            "ini_syntax_error",
            diag.message,
            relative_path,
            None,
            Some(diag.line),
        ));
    }

    inspect_jiggleforge_reserved_params(lines, relative_path, &mut analysis.issues);

    analysis
}

fn inspect_jiggleforge_reserved_params(
    lines: &[String],
    relative_path: &str,
    issues: &mut Vec<ModHealthIssue>,
) {
    for (idx, raw) in lines.iter().enumerate() {
        let code = strip_3dmigoto_comment(raw).trim();
        let Some((lhs, _)) = code.split_once('=') else {
            continue;
        };
        let raw_key = lhs.trim().to_ascii_lowercase();
        let key = raw_key
            .strip_prefix("pre ")
            .or_else(|| raw_key.strip_prefix("post "))
            .map(str::trim)
            .unwrap_or(&raw_key);
        if key == "x112" {
            issues.push(make_file_issue(
                ModHealthSeverity::Info,
                "jiggleforge_reserved_x112",
                "Uses x112, which JiggleForge reserves for its global on/off toggle.".to_string(),
                relative_path,
                None,
                Some((idx + 1) as u64),
            ));
        } else if key == "z112" {
            issues.push(make_file_issue(
                ModHealthSeverity::Info,
                "jiggleforge_bypass_z112",
                "Uses z112 to skip JiggleForge physics for a part. Make sure it resets to 0 right after.".to_string(),
                relative_path,
                None,
                Some((idx + 1) as u64),
            ));
        }
    }
}

fn collect_sections(lines: &[String]) -> Vec<ParsedSection> {
    let mut sections: Vec<ParsedSection> = Vec::new();
    let mut current: Option<ParsedSection> = None;

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = (idx + 1) as u64;
        let cleaned = strip_3dmigoto_comment(raw).trim();
        if cleaned.is_empty() {
            continue;
        }
        if let Some(header) = extract_section_header(cleaned) {
            if let Some(prev) = current.take() {
                sections.push(prev);
            }
            current = Some(ParsedSection {
                name: header.trim().to_string(),
                fields: Vec::new(),
            });
            continue;
        }
        let Some(section) = current.as_mut() else {
            continue;
        };
        if let Some((directive, rest)) = condition_directive(cleaned) {
            section
                .fields
                .push((directive.to_string(), rest.to_string(), line_no));
            continue;
        }
        if let Some((key, value)) = assignment(cleaned) {
            section
                .fields
                .push((key.to_ascii_lowercase(), value.to_string(), line_no));
        }
    }
    if let Some(prev) = current {
        sections.push(prev);
    }
    sections
}

fn inspect_section_conditions(
    section: &ParsedSection,
    relative_path: &str,
    issues: &mut Vec<ModHealthIssue>,
) {
    let mut stack: Vec<(u64, bool)> = Vec::new();
    for (key, _, line_no) in &section.fields {
        match key.as_str() {
            "if" => stack.push((*line_no, false)),
            "elif" => {
                if stack.is_empty() || stack.last().is_some_and(|(_, seen_else)| *seen_else) {
                    issues.push(make_file_issue(
                        ModHealthSeverity::Error,
                        "condition_order",
                        "elif must follow an open if before else".to_string(),
                        relative_path,
                        Some(&section.name),
                        Some(*line_no),
                    ));
                }
            }
            "else" => {
                let Some((_, seen_else)) = stack.last_mut() else {
                    issues.push(make_file_issue(
                        ModHealthSeverity::Error,
                        "condition_order",
                        "else must follow an open if".to_string(),
                        relative_path,
                        Some(&section.name),
                        Some(*line_no),
                    ));
                    continue;
                };
                if *seen_else {
                    issues.push(make_file_issue(
                        ModHealthSeverity::Error,
                        "condition_order",
                        "if blocks may contain only one else".to_string(),
                        relative_path,
                        Some(&section.name),
                        Some(*line_no),
                    ));
                }
                *seen_else = true;
            }
            "endif" if stack.pop().is_none() => {
                issues.push(make_file_issue(
                    ModHealthSeverity::Error,
                    "condition_order",
                    "endif has no matching if".to_string(),
                    relative_path,
                    Some(&section.name),
                    Some(*line_no),
                ));
            }
            _ => {}
        }
    }
    for (line_no, _) in stack {
        issues.push(make_file_issue(
            ModHealthSeverity::Error,
            "condition_unbalanced",
            "if has no matching endif".to_string(),
            relative_path,
            Some(&section.name),
            Some(line_no),
        ));
    }
}

fn is_override_section(section_name: &str) -> bool {
    let lower = section_name.to_ascii_lowercase();
    lower.starts_with("textureoverride")
        || lower.starts_with("shaderoverride")
        || lower.starts_with("shaderregex")
}

fn is_valid_3dmigoto_hash(value: &str) -> bool {
    let trimmed = value.trim();
    matches!(trimmed.len(), 8 | 16) && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

fn inspect_section_fields(
    section: &ParsedSection,
    declared_commandlists: &HashSet<String>,
    relative_path: &str,
    analysis: &mut WorkspaceIniAnalysis,
) {
    let lower_section = section.name.to_ascii_lowercase();
    let is_resource = lower_section.starts_with("resource");
    let is_custom_shader = lower_section.starts_with("customshader");
    let is_override = is_override_section(&section.name);
    let stride = if is_resource {
        section
            .fields
            .iter()
            .find(|(k, _, _)| k == "stride")
            .and_then(|(_, v, _)| v.trim().parse::<u64>().ok())
            .filter(|&s| s > 0)
    } else {
        None
    };

    for (key, value, line_no) in &section.fields {
        if is_resource && key == "filename" {
            let cleaned = strip_quotes(value).trim();
            if !cleaned.is_empty() && !is_dynamic_filename(cleaned) {
                analysis.resource_files.push(ResourceFileCheck {
                    section: section.name.clone(),
                    filename: cleaned.to_string(),
                    stride,
                    is_shader: false,
                    line: *line_no,
                });
            }
            continue;
        }
        if is_custom_shader && SHADER_STAGE_KEYS.contains(&key.as_str()) {
            let cleaned = strip_quotes(value).trim();
            if !cleaned.is_empty() && !is_dynamic_filename(cleaned) {
                analysis.resource_files.push(ResourceFileCheck {
                    section: section.name.clone(),
                    filename: cleaned.to_string(),
                    stride: None,
                    is_shader: true,
                    line: *line_no,
                });
            }
            continue;
        }
        if is_override && key == "hash" && !is_valid_3dmigoto_hash(value) {
            analysis.issues.push(make_file_issue(
                ModHealthSeverity::Error,
                "invalid_hash",
                format!("Invalid or empty hash '{value}' (expected 8 or 16 hex digits)."),
                relative_path,
                Some(&section.name),
                Some(*line_no),
            ));
            continue;
        }
        if matches!(key.as_str(), "run" | "pre run" | "post run") {
            let target = value.trim();
            if target.contains(['\\', '/']) {
                continue;
            }
            let lower = target.to_ascii_lowercase();
            if lower.starts_with("commandlist") && !declared_commandlists.contains(&lower) {
                analysis.issues.push(make_file_issue(
                    ModHealthSeverity::Warning,
                    "missing_commandlist_target",
                    format!("CommandList target '{target}' is not declared in this INI file"),
                    relative_path,
                    Some(&section.name),
                    Some(*line_no),
                ));
            }
        }
    }
}

fn is_dynamic_filename(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    raw.contains(['*', '?', '$', '<', '>', '\0'])
        || lower.starts_with("http://")
        || lower.starts_with("https://")
}

fn resolve_safe_relative_asset(ini_dir: &Path, mods_root: &Path, raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('/', "\\");
    let candidate_rel = Path::new(&normalized);
    if candidate_rel.is_absolute() {
        return None;
    }
    let joined = ini_dir.join(candidate_rel.to_string_lossy().replace('\\', "/"));
    let mut normalized_abs = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized_abs.pop();
            }
            other => normalized_abs.push(other),
        }
    }
    normalized_abs
        .starts_with(mods_root)
        .then_some(normalized_abs)
}

/// Checks referenced `filename = ...` / `[CustomShader*]` targets live on disk
/// (existence, 0-byte shaders, and `.buf` size divisibility by `stride`).
pub(super) fn check_resource_files(
    ini_abs_path: &Path,
    relative_path: &str,
    mods_root: &Path,
    resource_files: &[ResourceFileCheck],
    issues: &mut Vec<ModHealthIssue>,
) {
    let Some(ini_dir) = ini_abs_path.parent() else {
        return;
    };
    for check in resource_files {
        let Some(candidate) = resolve_safe_relative_asset(ini_dir, mods_root, &check.filename)
        else {
            continue;
        };
        let Ok(meta) = fs::metadata(&candidate) else {
            issues.push(make_file_issue(
                ModHealthSeverity::Error,
                "resource_missing",
                if check.is_shader {
                    format!("Referenced shader '{}' is missing on disk.", check.filename)
                } else {
                    format!("Referenced file '{}' is missing on disk.", check.filename)
                },
                relative_path,
                Some(&check.section),
                Some(check.line),
            ));
            continue;
        };
        if check.is_shader && meta.len() == 0 {
            issues.push(make_file_issue(
                ModHealthSeverity::Error,
                "asset_corrupt",
                format!("Referenced shader '{}' is empty (0 bytes).", check.filename),
                relative_path,
                Some(&check.section),
                Some(check.line),
            ));
            continue;
        }
        if let Some(stride) = check.stride {
            let is_buf = candidate
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("buf"));
            if is_buf && meta.len() > 0 && meta.len() % stride != 0 {
                issues.push(make_file_issue(
                    ModHealthSeverity::Error,
                    "asset_corrupt",
                    format!(
                        "Buffer '{}' ({} bytes) is not divisible by stride {} — likely truncated or corrupt.",
                        check.filename,
                        meta.len(),
                        stride
                    ),
                    relative_path,
                    Some(&check.section),
                    Some(check.line),
                ));
            }
        }
    }
}

fn is_helper_dir(path: &Path, mods_root: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(mods_root) else {
        return false;
    };
    rel.components().any(|component| {
        let Component::Normal(name) = component else {
            return false;
        };
        let lower = name.to_string_lossy().to_ascii_lowercase();
        HELPER_DIR_NAMES.contains(&lower.as_str())
    })
}

fn has_active_ini_ancestor(
    dir: &Path,
    mods_root: &Path,
    active_ini_dirs: &HashSet<PathBuf>,
) -> bool {
    let mut cursor = dir;
    loop {
        if active_ini_dirs.contains(cursor) {
            return true;
        }
        if cursor == mods_root {
            return false;
        }
        let Some(parent) = cursor.parent() else {
            return false;
        };
        cursor = parent;
    }
}

fn validate_dds_header(path: &Path, len: u64, relative_path: &str) -> Option<ModHealthIssue> {
    if len < DDS_HEADER_MIN_LEN {
        return Some(make_file_issue(
            ModHealthSeverity::Error,
            "asset_corrupt",
            format!("DDS texture is truncated/corrupt ({len} bytes, expected >= {DDS_HEADER_MIN_LEN}): {relative_path}"),
            relative_path,
            None,
            None,
        ));
    }
    let Ok(mut file) = fs::File::open(path) else {
        return Some(make_file_issue(
            ModHealthSeverity::Error,
            "asset_corrupt",
            format!("DDS texture could not be opened: {relative_path}"),
            relative_path,
            None,
            None,
        ));
    };
    let mut header = [0_u8; 128];
    if file.read_exact(&mut header).is_err() || &header[0..4] != b"DDS " {
        return Some(make_file_issue(
            ModHealthSeverity::Error,
            "asset_corrupt",
            format!("DDS texture header is corrupt (missing 'DDS ' magic): {relative_path}"),
            relative_path,
            None,
            None,
        ));
    }
    let dw_size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    let dw_height = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    let dw_width = u32::from_le_bytes([header[16], header[17], header[18], header[19]]);
    if dw_size != DDS_HEADER_STRUCT_SIZE || dw_width == 0 || dw_height == 0 {
        return Some(make_file_issue(
            ModHealthSeverity::Error,
            "asset_corrupt",
            format!(
                "DDS header is invalid (dwSize={dw_size}, {dw_width}x{dw_height}): {relative_path}"
            ),
            relative_path,
            None,
            None,
        ));
    }
    if &header[84..88] == b"DX10" && len < DDS_DX10_HEADER_MIN_LEN {
        return Some(make_file_issue(
            ModHealthSeverity::Error,
            "asset_corrupt",
            format!(
                "DX10 DDS texture is truncated ({len} bytes, expected >= {DDS_DX10_HEADER_MIN_LEN}): {relative_path}"
            ),
            relative_path,
            None,
            None,
        ));
    }
    None
}

fn check_asset_file_integrity(
    path: &Path,
    ext_lower: &str,
    relative_path: &str,
) -> Option<ModHealthIssue> {
    let Ok(meta) = fs::metadata(path) else {
        return Some(make_file_issue(
            ModHealthSeverity::Error,
            "asset_corrupt",
            "Asset file could not be read on disk.".to_string(),
            relative_path,
            None,
            None,
        ));
    };
    let len = meta.len();
    if BUFFER_EXTS.contains(&ext_lower) {
        if len == 0 {
            return Some(make_file_issue(
                ModHealthSeverity::Error,
                "asset_corrupt",
                format!("Mesh/buffer file is empty (0 bytes): {relative_path}"),
                relative_path,
                None,
                None,
            ));
        }
        return None;
    }
    if ext_lower == "dds" {
        return validate_dds_header(path, len, relative_path);
    }
    None
}

/// Scans active `Mods/` asset files for 0-byte/corrupt headers and asset folders missing any active INI.
pub(super) fn scan_corrupt_assets_and_missing_inis(
    mods_root: &Path,
    active_ini_dirs: &HashSet<PathBuf>,
) -> Vec<ModHealthIssue> {
    let canonical_root = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let mut stack = vec![canonical_root.clone()];
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut asset_candidates: Vec<(PathBuf, String, String)> = Vec::new();
    let mut asset_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut visited = 0_usize;

    while let Some(dir) = stack.pop() {
        let canonical_dir = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if !visited_dirs.insert(canonical_dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_ASSET_SCAN_ENTRIES {
                break;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let name_str = entry.file_name().to_string_lossy().into_owned();
            if name_str.starts_with('.') || is_disabled_folder(&name_str) {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                stack.push(path);
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let Some(ext_lower) = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
            else {
                continue;
            };
            if !ASSET_EXTS.contains(&ext_lower.as_str()) {
                continue;
            }
            let rel = path
                .strip_prefix(&canonical_root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| name_str);
            if let Some(parent) = path.parent() {
                asset_dirs.insert(parent.to_path_buf());
            }
            asset_candidates.push((path, ext_lower, rel));
        }
    }

    let mut issues: Vec<ModHealthIssue> = asset_candidates
        .par_iter()
        .filter_map(|(path, ext_lower, rel)| check_asset_file_integrity(path, ext_lower, rel))
        .collect();

    for dir in asset_dirs {
        if dir == canonical_root || is_helper_dir(&dir, &canonical_root) {
            continue;
        }
        if has_active_ini_ancestor(&dir, &canonical_root, active_ini_dirs) {
            continue;
        }
        let rel_dir = dir
            .strip_prefix(&canonical_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| dir.to_string_lossy().into_owned());
        issues.push(make_file_issue(
            ModHealthSeverity::Warning,
            "missing_mod_ini",
            format!("Active mod folder '{rel_dir}' contains texture/mesh assets but no active .ini file."),
            &rel_dir,
            None,
            None,
        ));
    }

    issues
}
