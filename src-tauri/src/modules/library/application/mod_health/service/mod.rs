use super::types::{
    ModControl, ModFileManifestEntry, ModHealthIssue, ModHealthReport, ModHealthSeverity,
    ModHealthSupportLevel,
};
use crate::modules::games::api::domain::models::GameType;
use crate::shared::errors::AppError;
use regex::Regex;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub(super) static RESOURCE_REFERENCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bref\s+(Resource[A-Za-z0-9_.\\/-]*)").expect("valid resource reference regex")
});

#[derive(Debug)]
pub(super) struct ScannedFile {
    absolute_path: PathBuf,
    relative_path: String,
    size_bytes: u64,
    blake3: String,
}

#[derive(Debug)]
pub(super) struct IniFile {
    path: PathBuf,
    relative_path: String,
    inactive: bool,
}

#[derive(Debug)]
pub(super) struct ResourceFileReference {
    resource_path: String,
    source_file: String,
    section: String,
    line: u64,
    inactive: bool,
}

#[derive(Debug)]
pub(super) struct ResourceSymbolReference {
    resource_name: String,
    namespace: String,
    inactive: bool,
    source_file: String,
    section: String,
    line: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct ResourceIdentity {
    namespace: String,
    name: String,
    inactive: bool,
}

#[derive(Debug, Default)]
pub(super) struct ReferencedAsset {
    active_sources: BTreeSet<String>,
    inactive_sources: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub(super) struct ParsedIni {
    issues: Vec<ModHealthIssue>,
    declared_resources: HashSet<ResourceIdentity>,
    resource_files: Vec<ResourceFileReference>,
    resource_symbols: Vec<ResourceSymbolReference>,
    controls: Vec<ModControl>,
    active_lines: Option<Vec<String>>,
}

#[derive(Debug)]
pub(super) struct IniSection {
    name: String,
    fields: Vec<IniField>,
}

#[derive(Debug)]
pub(super) struct IniField {
    key: String,
    value: String,
    line: u64,
}

/// Builds a read-only health report for one canonical mod directory.
///
/// The caller owns user-input validation. This use case never follows links,
/// so a file discovered beneath `mod_root` is guaranteed to be a regular file
/// found by the directory walk rather than a target outside the mod.
pub fn analyze_mod_health(
    mod_root: &Path,
    game_type: GameType,
) -> Result<ModHealthReport, AppError> {
    analyze_mod_health_with_mods_root(mod_root, None, game_type)
}

/// Builds a read-only health report with optional `mods_root` context so cross-mod
/// library dependencies and active namespace collisions can also be checked.
pub fn analyze_mod_health_with_mods_root(
    mod_root: &Path,
    mods_root: Option<&Path>,
    game_type: GameType,
) -> Result<ModHealthReport, AppError> {
    analyze_mod_health_with_runtime_roots(mod_root, mods_root, None, game_type)
}

/// Same as `analyze_mod_health_with_mods_root`, with explicit `importer_root` so
/// `Core/` libraries can satisfy helper references and detect `Mods/` duplicates.
pub fn analyze_mod_health_with_runtime_roots(
    mod_root: &Path,
    mods_root: Option<&Path>,
    importer_root: Option<&Path>,
    game_type: GameType,
) -> Result<ModHealthReport, AppError> {
    let mod_root = canonical_mod_root(mod_root)?;
    let files = scan_regular_files(&mod_root)?;
    let file_manifest = file_manifest_from_scanned(&files);
    let support_level = support_level(game_type);
    let ini_files = collect_ini_files(&mod_root, &files);
    let mut parsed = ParsedIni::default();
    let mut active_ini_lines: Vec<(PathBuf, String, Vec<String>)> = Vec::new();

    for ini in ini_files.iter().filter(|ini| !ini.inactive) {
        let mut ini_parsed = parse_ini_file(&ini.path, &ini.relative_path, false, game_type)?;
        if let Some(lines) = ini_parsed.active_lines.take() {
            active_ini_lines.push((ini.path.clone(), ini.relative_path.clone(), lines));
        }
        merge_parsed_ini(&mut parsed, ini_parsed);
    }
    for ini in ini_files.iter().filter(|ini| ini.inactive) {
        merge_parsed_ini(
            &mut parsed,
            parse_ini_file(&ini.path, &ini.relative_path, true, game_type)?,
        );
    }

    let mut manifest_issues = Vec::new();
    let manifest = build_asset_manifest(&mod_root, &files, &parsed, &mut manifest_issues)?;
    parsed.issues.append(&mut manifest_issues);
    detect_retexture_only_mod(&files, &ini_files, &mut parsed.issues);
    let jf_markers = super::framework_detect::detect_jiggleforge_markers(&mod_root);
    if !jf_markers.is_empty() {
        parsed.issues.push(ModHealthIssue {
            severity: ModHealthSeverity::Info,
            code: "jiggleforge_adapted_mod".to_string(),
            message:
                "Uses JiggleForge physics. Keep its backup and marked sections intact when editing."
                    .to_string(),
            file_path: Some(jf_markers[0].to_string()),
            section: None,
            line: None,
            library_id: None,
        });
    }

    let active_asset_paths: Vec<(&Path, &str)> = files
        .iter()
        .filter(|file| {
            !excluded_from_assets(&file.relative_path)
                && !ini_files
                    .iter()
                    .any(|ini| ini.relative_path == file.relative_path)
        })
        .map(|file| (file.absolute_path.as_path(), file.relative_path.as_str()))
        .collect();
    let active_ini_refs: Vec<(PathBuf, String, &[String])> = active_ini_lines
        .iter()
        .map(|(path, rel, lines)| (path.clone(), rel.clone(), lines.as_slice()))
        .collect();
    super::library_rules::inspect_mod_long_path_and_library_issues_with_importer(
        &mod_root,
        mods_root,
        importer_root,
        &active_ini_refs,
        &active_asset_paths,
        &mut parsed.issues,
    )?;
    let merge_inputs: Vec<crate::modules::library::application::ini::merge::model::MergeFileInput> =
        active_ini_refs
            .iter()
            .map(|(_, rel, lines)| {
                crate::modules::library::application::ini::merge::model::MergeFileInput {
                    rel_path: rel.replace('\\', "/"),
                    text: lines.join("\n"),
                }
            })
            .collect();
    for finding in
        crate::modules::library::application::ini::merge::verify::inspect_mod_ini_invariants(
            &merge_inputs,
        )
    {
        let severity = match finding.code {
            "MUTUAL_INCLUDE_CYCLE" | "LOCAL_VAR_COLLISION" => ModHealthSeverity::Warning,
            _ => ModHealthSeverity::Info,
        };
        parsed.issues.push(ModHealthIssue {
            severity,
            code: finding.code.to_string(),
            message: finding.message,
            file_path: Some(finding.file_path),
            section: None,
            line: Some(finding.line),
            library_id: None,
        });
    }
    detect_ini_compatibility_hints(&active_ini_refs, game_type, &mut parsed.issues);

    parsed.issues.sort_by(issue_order);
    parsed.controls.sort_by(control_order);
    let perf_profile = Some(compute_mod_perf_profile(&files, &active_ini_refs));

    Ok(ModHealthReport {
        support_level,
        issues: parsed.issues,
        manifest,
        file_manifest,
        controls: parsed.controls,
        perf_profile,
    })
}

fn has_extension(relative_path: &str, extensions: &[&str]) -> bool {
    Path::new(relative_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            extensions
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

fn detect_retexture_only_mod(
    files: &[ScannedFile],
    ini_files: &[IniFile],
    issues: &mut Vec<ModHealthIssue>,
) {
    let has_active_ini = ini_files.iter().any(|ini| !ini.inactive);
    if !has_active_ini {
        return;
    }
    let has_geometry = files
        .iter()
        .any(|file| has_extension(&file.relative_path, &["buf", "ib"]));
    if has_geometry {
        return;
    }
    let has_textures = files
        .iter()
        .any(|file| has_extension(&file.relative_path, &["dds", "png", "jpg", "jpeg", "webp"]));
    if !has_textures {
        return;
    }
    issues.push(ModHealthIssue {
        severity: ModHealthSeverity::Info,
        code: "retexture_no_geometry".to_string(),
        message: "Mod contains textures and active INI files with no geometry (.buf/.ib); it may be a retexture that requires a matching base model mod.".to_string(),
        file_path: ini_files
            .iter()
            .find(|ini| !ini.inactive)
            .map(|ini| ini.relative_path.clone()),
        section: None,
        line: None,
        library_id: None,
    });
}

fn canonical_mod_root(mod_root: &Path) -> Result<PathBuf, AppError> {
    if !mod_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Mod Health target is not a directory: {}",
            mod_root.display()
        )));
    }
    mod_root.canonicalize().map_err(AppError::from)
}

fn support_level(game_type: GameType) -> ModHealthSupportLevel {
    match game_type {
        GameType::Gimi | GameType::Zzmi | GameType::Wwmi => ModHealthSupportLevel::Supported,
        GameType::Srmi => ModHealthSupportLevel::Experimental,
        GameType::Efmi | GameType::Himi => ModHealthSupportLevel::Basic,
    }
}

pub(super) fn supports_semantic_controls(game_type: GameType) -> bool {
    !matches!(game_type, GameType::Efmi | GameType::Himi)
}

fn scan_regular_files(mod_root: &Path) -> Result<Vec<ScannedFile>, AppError> {
    let mut files = Vec::new();
    scan_directory(mod_root, mod_root, &mut files)?;
    files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    Ok(files)
}

fn scan_directory(
    root: &Path,
    directory: &Path,
    output: &mut Vec<ScannedFile>,
) -> Result<(), AppError> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            scan_directory(root, &path, output)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }

        let metadata = entry.metadata()?;
        output.push(ScannedFile {
            relative_path: relative_path(root, &path)?,
            blake3: hash_file(&path)?,
            size_bytes: metadata.len(),
            absolute_path: path,
        });
    }
    Ok(())
}

fn hash_file(path: &Path) -> Result<String, AppError> {
    let mut file = fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn file_manifest_from_scanned(files: &[ScannedFile]) -> Vec<ModFileManifestEntry> {
    files
        .iter()
        .map(|file| ModFileManifestEntry {
            relative_path: file.relative_path.clone(),
            size_bytes: file.size_bytes,
            blake3: file.blake3.clone(),
        })
        .collect()
}

pub(super) fn normalize_resource_name(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

pub(super) fn resource_identity(name: &str, namespace: &str, inactive: bool) -> ResourceIdentity {
    let name = normalize_resource_name(name);
    let slash_normalized = name.replace('/', "\\");
    if let Some((qualified_namespace, suffix)) = slash_normalized
        .strip_prefix("resource\\")
        .and_then(|qualified| qualified.rsplit_once('\\'))
    {
        return ResourceIdentity {
            namespace: qualified_namespace.to_string(),
            name: format!("resource{suffix}"),
            inactive,
        };
    }
    ResourceIdentity {
        namespace: namespace.to_string(),
        name,
        inactive,
    }
}

pub(super) fn without_comment(line: &str) -> &str {
    crate::modules::library::application::ini::syntax::strip_3dmigoto_comment(line)
}

pub(super) fn assignment(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    let value = value.trim();
    (!key.is_empty()).then_some((key, value))
}

pub(super) fn condition_directive(line: &str) -> Option<(&str, &str)> {
    let (keyword, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    if keyword.eq_ignore_ascii_case("if") {
        return Some(("if", rest.trim()));
    }
    if keyword.eq_ignore_ascii_case("elif") {
        return Some(("elif", rest.trim()));
    }
    if keyword.eq_ignore_ascii_case("else") {
        let trimmed_rest = rest.trim_start();
        if trimmed_rest
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("if"))
        {
            let after_if = &trimmed_rest[2..];
            if after_if.is_empty() || after_if.starts_with(char::is_whitespace) {
                return Some(("elif", after_if.trim()));
            }
        }
        return Some(("else", trimmed_rest.trim_end()));
    }
    if keyword.eq_ignore_ascii_case("endif") {
        return Some(("endif", rest.trim()));
    }
    None
}

pub(super) fn resource_reference_directive(line: &str) -> Option<&str> {
    let (keyword, value) = line.split_once(char::is_whitespace)?;
    keyword.eq_ignore_ascii_case("ref").then_some(value.trim())
}

pub(super) fn strip_quotes(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|trimmed| trimmed.strip_suffix('"'))
        .or_else(|| {
            value
                .strip_prefix('\'')
                .and_then(|trimmed| trimmed.strip_suffix('\''))
        })
        .unwrap_or(value)
        .trim()
}

pub(super) fn path_key(value: &str) -> String {
    value.replace('\\', "/").to_ascii_lowercase()
}

pub(super) fn relative_path(root: &Path, path: &Path) -> Result<String, AppError> {
    path.strip_prefix(root)
        .map_err(|_| {
            AppError::Security(format!(
                "Path escaped mod folder during analysis: {}",
                path.display()
            ))
        })
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
}

pub(super) fn issue(
    severity: ModHealthSeverity,
    code: &str,
    message: &str,
    file_path: &str,
    section: Option<&str>,
    line: Option<u64>,
) -> ModHealthIssue {
    ModHealthIssue {
        severity,
        code: code.to_string(),
        message: message.to_string(),
        file_path: Some(file_path.to_string()),
        section: section.map(str::to_string),
        line,
        library_id: None,
    }
}

fn detect_ini_compatibility_hints(
    active_ini_lines: &[(PathBuf, String, &[String])],
    game_type: GameType,
    issues: &mut Vec<ModHealthIssue>,
) {
    let mut resource_filenames: HashMap<String, String> = HashMap::new();
    if game_type == GameType::Gimi {
        for (_, _, lines) in active_ini_lines {
            let mut current_resource: Option<String> = None;
            for raw_line in *lines {
                let trimmed = without_comment(raw_line).trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    let sec = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
                    current_resource = sec.starts_with("resource").then_some(sec);
                    continue;
                }
                if let Some(res_name) = current_resource.as_ref() {
                    if let Some((key, value)) = assignment(trimmed) {
                        if key.eq_ignore_ascii_case("filename") {
                            resource_filenames
                                .insert(res_name.clone(), strip_quotes(value).to_ascii_lowercase());
                        }
                    }
                }
            }
        }
    }

    let mut has_any_orfix = false;
    let mut normal_bind: Option<(&str, u64)> = None;
    let mut color_or_lightmap_bind = false;

    for (_, rel_path, lines) in active_ini_lines {
        let mut reported_help_ini = false;
        let mut in_override_or_command = false;

        for (index, raw_line) in lines.iter().enumerate() {
            let line_no = (index + 1) as u64;
            let trimmed = without_comment(raw_line).trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                let sec = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
                in_override_or_command =
                    sec.starts_with("textureoverride") || sec.starts_with("commandlist");
                continue;
            }

            let normalized = trimmed.replace('/', "\\").to_ascii_lowercase();
            if !reported_help_ini
                && (normalized.contains("shaderfixes\\help.ini")
                    || normalized.contains("resourcenotification"))
            {
                reported_help_ini = true;
                issues.push(issue(
                    ModHealthSeverity::Info,
                    "deprecated_help_ini",
                    "References deprecated ShaderFixes/help.ini notifications; consider migrating overlay hints to KeyViewer.",
                    rel_path,
                    None,
                    Some(line_no),
                ));
            }

            if game_type != GameType::Gimi {
                continue;
            }
            if super::library_rules::is_orfix_reference(&normalized) {
                has_any_orfix = true;
                continue;
            }
            if !in_override_or_command {
                continue;
            }
            let Some((key, value)) = assignment(trimmed) else {
                continue;
            };
            let key_lower = key.trim().to_ascii_lowercase();
            if matches!(key_lower.as_str(), "ps-t0" | "ps-t1" | "ps-t2") {
                let val_lower = value.trim().to_ascii_lowercase();
                let resolved_name = resource_filenames
                    .get(&val_lower)
                    .map(String::as_str)
                    .unwrap_or("");
                if val_lower.contains("normalmap") || resolved_name.contains("normalmap") {
                    normal_bind.get_or_insert((rel_path.as_str(), line_no));
                }
                if val_lower.contains("diffuse")
                    || val_lower.contains("lightmap")
                    || resolved_name.contains("diffuse")
                    || resolved_name.contains("lightmap")
                {
                    color_or_lightmap_bind = true;
                }
            }
        }
    }

    if game_type == GameType::Gimi && !has_any_orfix && color_or_lightmap_bind {
        if let Some((rel_path, line_no)) = normal_bind {
            issues.push(issue(
                ModHealthSeverity::Info,
                "missing_orfix_hint",
                "GIMI TextureOverride binds NormalMap with Diffuse/LightMap without calling ORFix; verify shading in-game.",
                rel_path,
                None,
                Some(line_no),
            ));
        }
    }
}

fn issue_order(left: &ModHealthIssue, right: &ModHealthIssue) -> std::cmp::Ordering {
    left.file_path
        .cmp(&right.file_path)
        .then_with(|| left.line.cmp(&right.line))
        .then_with(|| left.code.cmp(&right.code))
}

fn control_order(left: &ModControl, right: &ModControl) -> std::cmp::Ordering {
    left.file_path
        .cmp(&right.file_path)
        .then_with(|| left.section.cmp(&right.section))
        .then_with(|| format!("{:?}", left.kind).cmp(&format!("{:?}", right.kind)))
}

mod asset_manifest;
mod ini_parser;
pub(crate) mod perf;
use asset_manifest::{build_asset_manifest, excluded_from_assets};
use ini_parser::{collect_ini_files, merge_parsed_ini, parse_ini_file};
use perf::compute_mod_perf_profile;
