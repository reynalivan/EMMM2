pub mod managed_libs;

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::modules::library::api::mod_health::library_rules;
use crate::modules::system::application::app::post_apply::{
    has_active_debugger_include, invalidate_runtime_preflight_cache,
};
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::AppError;

pub use managed_libs::{
    check_managed_library_updates, install_managed_helper_library, is_managed_helper_supported,
    ManagedLibraryInstallResultDto, ManagedLibraryUpdateDto,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeLibrarySource {
    Core,
    Mods,
    Both,
    Missing,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeToggleTarget {
    DebuggerIni,
    TexFxIncludes,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct LibraryCopyInfoDto {
    pub location: RuntimeLibrarySource,
    pub relative_path: String,
    pub version: Option<String>,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct CoreLibraryStatusDto {
    pub id: String,
    pub display_name: String,
    pub source: RuntimeLibrarySource,
    pub core_paths: Vec<String>,
    pub mods_paths: Vec<String>,
    pub shadowed_in_mods: bool,
    pub duplicate_in_mods: bool,
    pub copies: Vec<LibraryCopyInfoDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct RuntimeLibraryStatusDto {
    pub importer_root: String,
    pub d3dx_ini_present: bool,
    pub debugger_active: bool,
    pub debugger_toggle_available: bool,
    pub texfx_present: bool,
    pub texfx_includes_enabled: bool,
    pub libraries: Vec<CoreLibraryStatusDto>,
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct RuntimeToggleResultDto {
    pub target: RuntimeToggleTarget,
    pub enabled: bool,
    pub backup_path: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ShadowingResolutionDto {
    pub disabled_path: String,
    pub original_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct BundledLibraryMoveDto {
    pub library_id: String,
    pub moved_files: Vec<String>,
    pub target_dir: String,
}

fn locate_texfx_includes_file(importer_root: &Path) -> Option<(PathBuf, bool)> {
    let core_dir = importer_root.join("Core");
    if !core_dir.is_dir() {
        return None;
    }
    for entry in WalkDir::new(&core_dir)
        .follow_links(false)
        .max_depth(5)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let parent_is_texfx = entry
            .path()
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("texfx"));
        if !parent_is_texfx {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if name.eq_ignore_ascii_case("includes.ini") {
            return Some((entry.path().to_path_buf(), true));
        }
        if name.eq_ignore_ascii_case("disabled_includes.ini") {
            return Some((entry.path().to_path_buf(), false));
        }
    }
    None
}

fn has_debugger_include_line(config: &str) -> bool {
    let mut in_include = false;
    for raw in config.lines() {
        let trimmed = raw.trim();
        let uncommented = trimmed.trim_start_matches([';', '#']).trim();
        if uncommented.starts_with('[') && uncommented.ends_with(']') {
            in_include = uncommented[1..uncommented.len() - 1]
                .trim()
                .eq_ignore_ascii_case("include");
            continue;
        }
        if !in_include {
            continue;
        }
        if let Some((key, value)) = uncommented.split_once('=') {
            if key.trim().eq_ignore_ascii_case("include") {
                let normalized = value
                    .trim()
                    .trim_matches(['"', '\''])
                    .replace('/', "\\")
                    .to_ascii_lowercase();
                if normalized == "debugger.ini" || normalized.ends_with("\\debugger.ini") {
                    return true;
                }
            }
        }
    }
    false
}

/// Toggles commented state of `[Include] include = ...Debugger.ini` lines while
/// preserving line endings and surrounding formatting.
fn rewrite_debugger_include_lines(content: &str, enable: bool) -> (String, usize) {
    let line_ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let had_trailing_newline = content.ends_with('\n');
    let mut in_include = false;
    let mut changed = 0usize;
    let mut out_lines: Vec<String> = Vec::new();

    for raw in content.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed = line.trim();
        let uncommented = trimmed.trim_start_matches([';', '#']).trim();
        if uncommented.starts_with('[') && uncommented.ends_with(']') {
            in_include = uncommented[1..uncommented.len() - 1]
                .trim()
                .eq_ignore_ascii_case("include");
            out_lines.push(line.to_string());
            continue;
        }
        let matches_debugger = in_include
            && uncommented.split_once('=').is_some_and(|(key, value)| {
                if !key.trim().eq_ignore_ascii_case("include") {
                    return false;
                }
                let normalized = value
                    .trim()
                    .trim_matches(['"', '\''])
                    .replace('/', "\\")
                    .to_ascii_lowercase();
                normalized == "debugger.ini" || normalized.ends_with("\\debugger.ini")
            });
        if !matches_debugger {
            out_lines.push(line.to_string());
            continue;
        }

        let leading_ws_len = line.len() - line.trim_start().len();
        let leading_ws = &line[..leading_ws_len];
        let body = &line[leading_ws_len..];
        let is_commented = body.starts_with(';') || body.starts_with('#');

        if enable && is_commented {
            let stripped = body.trim_start_matches([';', '#']).trim_start();
            out_lines.push(format!("{leading_ws}{stripped}"));
            changed += 1;
        } else if !enable && !is_commented {
            out_lines.push(format!("{leading_ws};{body}"));
            changed += 1;
        } else {
            out_lines.push(line.to_string());
        }
    }

    let mut joined = out_lines.join(line_ending);
    if had_trailing_newline && !joined.ends_with('\n') {
        joined.push_str(line_ending);
    }
    (joined, changed)
}

fn ensure_backup_once(target: &Path) -> Result<PathBuf, AppError> {
    let backup = target.with_extension(format!(
        "{}.emmm-backup",
        target.extension().and_then(|e| e.to_str()).unwrap_or("ini")
    ));
    if !backup.exists() {
        fs::copy(target, &backup)?;
    }
    Ok(backup)
}

pub fn get_runtime_library_status(
    importer_root: &Path,
    mods_root: &Path,
) -> Result<RuntimeLibraryStatusDto, AppError> {
    let d3dx_path = importer_root.join("d3dx.ini");
    let d3dx_ini_present = d3dx_path.is_file();
    let d3dx_content = if d3dx_ini_present {
        fs::read_to_string(&d3dx_path).unwrap_or_default()
    } else {
        String::new()
    };
    let debugger_active = d3dx_ini_present && has_active_debugger_include(&d3dx_content);
    let debugger_toggle_available = d3dx_ini_present && has_debugger_include_line(&d3dx_content);
    let texfx_state = locate_texfx_includes_file(importer_root);

    let inventory = library_rules::list_active_known_libraries(
        mods_root,
        importer_root.is_dir().then_some(importer_root),
    )?;
    let mut diagnostics = Vec::new();
    if debugger_active {
        diagnostics.push(
            "DebuggerActive: Debugger.ini is enabled in d3dx.ini and adds per-frame debug shader overhead.".to_string(),
        );
    }

    let libraries = inventory
        .into_iter()
        .map(|entry| {
            let logical_core: Vec<String> = library_rules::filter_redundant_companion_paths(
                entry.core_paths.iter().map(String::as_str),
            )
            .into_iter()
            .map(str::to_string)
            .collect();
            let logical_mods: Vec<String> = library_rules::filter_redundant_companion_paths(
                entry.mods_paths.iter().map(String::as_str),
            )
            .into_iter()
            .map(str::to_string)
            .collect();
            let has_core = !logical_core.is_empty();
            let has_mods = !logical_mods.is_empty();
            let source = match (has_core, has_mods) {
                (true, true) => RuntimeLibrarySource::Both,
                (true, false) => RuntimeLibrarySource::Core,
                (false, true) => RuntimeLibrarySource::Mods,
                (false, false) => RuntimeLibrarySource::Missing,
            };
            let shadowed_in_mods = has_core && has_mods;
            let duplicate_in_mods = logical_mods.len() > 1;
            if shadowed_in_mods {
                diagnostics.push(format!(
                    "ShadowedLibrary: {} is active in Core/ and duplicated in Mods/ ({})",
                    entry.display_name,
                    logical_mods.join(", ")
                ));
            } else if duplicate_in_mods {
                diagnostics.push(format!(
                    "DuplicateInMods: {} has {} active copies in Mods/ ({})",
                    entry.display_name,
                    logical_mods.len(),
                    logical_mods.join(", ")
                ));
            }
            let copies =
                build_library_copy_infos(importer_root, mods_root, &logical_core, &logical_mods);
            CoreLibraryStatusDto {
                id: entry.id,
                display_name: entry.display_name,
                source,
                core_paths: logical_core,
                mods_paths: logical_mods,
                shadowed_in_mods,
                duplicate_in_mods,
                copies,
            }
        })
        .collect();

    Ok(RuntimeLibraryStatusDto {
        importer_root: importer_root.to_string_lossy().to_string(),
        d3dx_ini_present,
        debugger_active,
        debugger_toggle_available,
        texfx_present: texfx_state.is_some(),
        texfx_includes_enabled: texfx_state.is_some_and(|(_, enabled)| enabled),
        libraries,
        diagnostics,
    })
}

pub fn set_runtime_include_enabled(
    importer_root: &Path,
    target: RuntimeToggleTarget,
    enabled: bool,
) -> Result<RuntimeToggleResultDto, AppError> {
    if !importer_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Importer root not found: {}",
            importer_root.display()
        )));
    }

    match target {
        RuntimeToggleTarget::DebuggerIni => {
            let d3dx_path =
                ensure_non_symlink_within(importer_root, &importer_root.join("d3dx.ini"))?;
            let current = fs::read_to_string(&d3dx_path)?;
            let (updated, changed) = rewrite_debugger_include_lines(&current, enabled);
            if changed == 0 {
                return Err(AppError::Validation(
                    "No matching [Include] Debugger.ini directive was found in d3dx.ini"
                        .to_string(),
                ));
            }
            let backup_path = ensure_backup_once(&d3dx_path)?;
            atomic_write(&d3dx_path, updated.as_bytes())?;
            invalidate_runtime_preflight_cache();
            Ok(RuntimeToggleResultDto {
                target,
                enabled,
                backup_path: Some(backup_path.to_string_lossy().to_string()),
                message: format!(
                    "Debugger.ini {} in d3dx.ini",
                    if enabled { "enabled" } else { "disabled" }
                ),
            })
        }
        RuntimeToggleTarget::TexFxIncludes => {
            let Some((current_path, currently_enabled)) = locate_texfx_includes_file(importer_root)
            else {
                return Err(AppError::NotFound(
                    "TexFx Includes.ini was not found under Core/".to_string(),
                ));
            };
            let verified = ensure_non_symlink_within(importer_root, &current_path)?;
            if currently_enabled == enabled {
                return Ok(RuntimeToggleResultDto {
                    target,
                    enabled,
                    backup_path: None,
                    message: "TexFx include state already matches requested value".to_string(),
                });
            }
            let target_name = if enabled {
                "Includes.ini"
            } else {
                "DISABLED_Includes.ini"
            };
            let dest = verified
                .parent()
                .ok_or_else(|| {
                    AppError::Validation("TexFx file has no parent directory".to_string())
                })?
                .join(target_name);
            if dest.exists() {
                return Err(AppError::Validation(format!(
                    "Destination already exists: {}",
                    dest.display()
                )));
            }
            fs::rename(&verified, &dest)?;
            invalidate_runtime_preflight_cache();
            Ok(RuntimeToggleResultDto {
                target,
                enabled,
                backup_path: None,
                message: format!("Renamed TexFx include file to {target_name}"),
            })
        }
    }
}

pub fn resolve_shadowing_library(
    importer_root: &Path,
    mods_root: &Path,
    relative_mod_ini_path: &str,
) -> Result<ShadowingResolutionDto, AppError> {
    let rel = Path::new(relative_mod_ini_path);
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(AppError::Security(format!(
            "Invalid relative library path: {relative_mod_ini_path}"
        )));
    }
    let full = ensure_non_symlink_within(mods_root, &mods_root.join(rel))?;
    if !full.is_file() {
        return Err(AppError::NotFound(format!(
            "Shadowing library INI not found: {relative_mod_ini_path}"
        )));
    }
    let inventory = library_rules::list_active_known_libraries(mods_root, Some(importer_root))?;
    let normalized_req = relative_mod_ini_path.replace('\\', "/");
    let confirmed_redundant = inventory.iter().any(|entry| {
        let logical_mods = library_rules::filter_redundant_companion_paths(
            entry.mods_paths.iter().map(String::as_str),
        );
        let matches_requested = entry
            .mods_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&normalized_req));
        matches_requested && (!entry.core_paths.is_empty() || logical_mods.len() > 1)
    });
    if !confirmed_redundant {
        return Err(AppError::Validation(
            "Requested INI is not a shadowing or duplicate active library copy".to_string(),
        ));
    }

    let file_name = full
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::Validation("Invalid INI filename".to_string()))?;
    if crate::modules::workspace::api::domain::normalizer::is_disabled_folder(file_name) {
        return Err(AppError::Validation(
            "Shadowing library file is already disabled".to_string(),
        ));
    }
    let disabled_path = full
        .parent()
        .ok_or_else(|| AppError::Validation("INI has no parent directory".to_string()))?
        .join(format!("DISABLED {file_name}"));
    if disabled_path.exists() {
        return Err(AppError::Validation(format!(
            "Disabled target already exists: {}",
            disabled_path.display()
        )));
    }
    fs::rename(&full, &disabled_path)?;
    // Keep complementary ORFixAPI.ini paired with ORFix.ini so disabling ORFix.ini
    // never leaves an orphan ORFixAPI.ini behind as a ghost duplicate.
    if file_name.eq_ignore_ascii_case("ORFix.ini") {
        if let Some(parent) = full.parent() {
            if let Ok(entries) = fs::read_dir(parent) {
                for entry in entries.flatten() {
                    let sib_name = entry.file_name();
                    let sib_str = sib_name.to_string_lossy();
                    if sib_str.eq_ignore_ascii_case("ORFixAPI.ini") {
                        let sib_path = entry.path();
                        let sib_disabled = parent.join(format!("DISABLED {sib_str}"));
                        if sib_path.is_file() && !sib_disabled.exists() {
                            let _ = fs::rename(&sib_path, &sib_disabled);
                        }
                    }
                }
            }
        }
    }
    invalidate_runtime_preflight_cache();

    let canonical_mods = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let disabled_rel = disabled_path
        .strip_prefix(&canonical_mods)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| disabled_path.to_string_lossy().replace('\\', "/"));
    Ok(ShadowingResolutionDto {
        disabled_path: disabled_rel,
        original_path: normalized_req,
    })
}

/// Safely moves a known helper library INI (plus known companion files in the same folder)
/// out of a regular mod folder into `<mods_root>/BufferValues/`.
/// Refuses if `Core/` or another active `Mods/` copy already provides the library, or if
/// a destination file with the same name already exists.
pub fn move_bundled_library_to_buffer_values(
    importer_root: &Path,
    mods_root: &Path,
    relative_mod_ini_path: &str,
) -> Result<BundledLibraryMoveDto, AppError> {
    let rel = Path::new(relative_mod_ini_path);
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(AppError::Security(format!(
            "Invalid relative library path: {relative_mod_ini_path}"
        )));
    }
    let normalized_req = relative_mod_ini_path.replace('\\', "/");
    if normalized_req
        .to_ascii_lowercase()
        .starts_with("buffervalues/")
    {
        return Err(AppError::Validation(
            "Library is already inside BufferValues/".to_string(),
        ));
    }
    let full = ensure_non_symlink_within(mods_root, &mods_root.join(rel))?;
    if !full.is_file() {
        return Err(AppError::NotFound(format!(
            "Library INI not found: {relative_mod_ini_path}"
        )));
    }
    let inventory = library_rules::list_active_known_libraries(mods_root, Some(importer_root))?;
    let entry = inventory
        .iter()
        .find(|item| {
            item.mods_paths
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&normalized_req))
        })
        .ok_or_else(|| {
            AppError::Validation("Requested INI is not an active known helper library".to_string())
        })?;
    if !entry.core_paths.is_empty() {
        return Err(AppError::Validation(format!(
            "{} is already active in Core/. Disable this bundled copy instead of moving it.",
            entry.display_name
        )));
    }
    let logical_mods = library_rules::filter_redundant_companion_paths(
        entry.mods_paths.iter().map(String::as_str),
    );
    if logical_mods.len() > 1 {
        return Err(AppError::Validation(format!(
            "Another active copy of {} already exists in Mods/. Disable this bundled copy instead of moving it.",
            entry.display_name
        )));
    }

    let parent = full
        .parent()
        .ok_or_else(|| AppError::Validation("INI has no parent directory".to_string()))?;
    let file_name = full
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::Validation("Invalid INI filename".to_string()))?
        .to_string();
    let mut to_move = vec![(full.clone(), file_name.clone())];
    if let Ok(entries) = fs::read_dir(parent) {
        for sib in entries.flatten() {
            let sib_name = sib.file_name().to_string_lossy().to_string();
            let is_companion = (file_name.eq_ignore_ascii_case("ORFix.ini")
                && sib_name.eq_ignore_ascii_case("ORFixAPI.ini"))
                || (entry.id == "texdebugger" && sib_name.eq_ignore_ascii_case("draw_2d.hlsl"));
            if is_companion && sib.path().is_file() {
                to_move.push((sib.path(), sib_name));
            }
        }
    }

    let target_dir = mods_root.join("BufferValues");
    fs::create_dir_all(&target_dir)?;
    let safe_target_dir = ensure_non_symlink_within(mods_root, &target_dir)?;
    for (_, name) in &to_move {
        let dest = safe_target_dir.join(name);
        if dest.exists() {
            return Err(AppError::Validation(format!(
                "Destination already exists: BufferValues/{name}"
            )));
        }
    }

    let mut moved: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    for (src, name) in to_move {
        let dest = safe_target_dir.join(&name);
        if let Err(err) = fs::rename(&src, &dest) {
            for (prev_src, prev_dest, _) in moved.into_iter().rev() {
                let _ = fs::rename(&prev_dest, &prev_src);
            }
            return Err(AppError::from(err));
        }
        moved.push((src, dest, format!("BufferValues/{name}")));
    }
    invalidate_runtime_preflight_cache();

    Ok(BundledLibraryMoveDto {
        library_id: entry.id.clone(),
        moved_files: moved.into_iter().map(|(_, _, rel)| rel).collect(),
        target_dir: "BufferValues".to_string(),
    })
}

fn read_version_label(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let (decoded, _, _) = crate::modules::library::api::ini::encoding::decode_ini_bytes(&bytes);
    managed_libs::extract_primary_version_label(&decoded)
}

fn parse_dotted_version(raw: &str) -> Vec<u64> {
    raw.split('.')
        .filter_map(|part| part.trim().parse::<u64>().ok())
        .collect()
}

fn common_core_package_dir(core_paths: &[String]) -> Option<String> {
    if core_paths.len() <= 1 {
        return None;
    }
    let split_dirs: Vec<Vec<String>> = core_paths
        .iter()
        .map(|p| {
            let norm = p.replace('\\', "/");
            let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            dir.split('/')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .collect();
    let first = split_dirs.first()?;
    let mut common_len = first.len();
    for parts in &split_dirs[1..] {
        let matched = first
            .iter()
            .zip(parts.iter())
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count();
        common_len = common_len.min(matched);
    }
    // Require a dedicated library folder below Core/<Importer>/Libraries/ (e.g. Core/GIMI/Libraries/TexFx).
    let last = common_len.checked_sub(1).and_then(|i| first.get(i))?;
    if common_len < 4 || last.eq_ignore_ascii_case("libraries") {
        return None;
    }
    Some(first[..common_len].join("/"))
}

fn build_library_copy_infos(
    importer_root: &Path,
    mods_root: &Path,
    core_paths: &[String],
    mods_paths: &[String],
) -> Vec<LibraryCopyInfoDto> {
    let mut copies: Vec<LibraryCopyInfoDto> =
        Vec::with_capacity(core_paths.len() + mods_paths.len());
    if let Some(pkg_dir) = common_core_package_dir(core_paths) {
        let version = core_paths
            .iter()
            .find_map(|rel| read_version_label(&importer_root.join(rel)));
        copies.push(LibraryCopyInfoDto {
            location: RuntimeLibrarySource::Core,
            relative_path: format!("{pkg_dir}/ ({} files)", core_paths.len()),
            version,
            recommended: false,
        });
    } else {
        for rel in core_paths {
            copies.push(LibraryCopyInfoDto {
                location: RuntimeLibrarySource::Core,
                relative_path: rel.clone(),
                version: read_version_label(&importer_root.join(rel)),
                recommended: false,
            });
        }
    }
    for rel in mods_paths {
        copies.push(LibraryCopyInfoDto {
            location: RuntimeLibrarySource::Mods,
            relative_path: rel.clone(),
            version: read_version_label(&mods_root.join(rel)),
            recommended: false,
        });
    }
    if copies.len() > 1 {
        let best_idx = (0..copies.len())
            .max_by(|&a, &b| {
                let ca = &copies[a];
                let cb = &copies[b];
                let rank = |c: &LibraryCopyInfoDto| -> u8 {
                    if c.location == RuntimeLibrarySource::Core {
                        2
                    } else if c
                        .relative_path
                        .to_ascii_lowercase()
                        .starts_with("buffervalues/")
                    {
                        1
                    } else {
                        0
                    }
                };
                rank(ca)
                    .cmp(&rank(cb))
                    .then_with(|| {
                        let va = ca.version.as_deref().map(parse_dotted_version);
                        let vb = cb.version.as_deref().map(parse_dotted_version);
                        match (va, vb) {
                            (Some(a_parts), Some(b_parts)) => a_parts.cmp(&b_parts),
                            (Some(_), None) => std::cmp::Ordering::Greater,
                            (None, Some(_)) => std::cmp::Ordering::Less,
                            (None, None) => std::cmp::Ordering::Equal,
                        }
                    })
                    .then_with(|| cb.relative_path.cmp(&ca.relative_path))
            })
            .unwrap_or(0);
        copies[best_idx].recommended = true;
    } else if let Some(only) = copies.first_mut() {
        only.recommended = true;
    }
    copies
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn toggles_debugger_include_with_backup_and_preserves_crlf() {
        let dir = TempDir::new().unwrap();
        let d3dx = dir.path().join("d3dx.ini");
        fs::write(
            &d3dx,
            "[Include]\r\ninclude = Core\\Debugger\\Debugger.ini\r\ninclude_recursive = Mods\r\n",
        )
        .unwrap();

        let off = set_runtime_include_enabled(dir.path(), RuntimeToggleTarget::DebuggerIni, false)
            .unwrap();
        assert!(!off.enabled);
        let after_off = fs::read_to_string(&d3dx).unwrap();
        assert!(after_off.contains(";include = Core\\Debugger\\Debugger.ini\r\n"));
        assert!(PathBuf::from(off.backup_path.unwrap()).is_file());

        let on = set_runtime_include_enabled(dir.path(), RuntimeToggleTarget::DebuggerIni, true)
            .unwrap();
        assert!(on.enabled);
        let after_on = fs::read_to_string(&d3dx).unwrap();
        assert!(after_on.contains("\r\ninclude = Core\\Debugger\\Debugger.ini\r\n"));
    }

    #[test]
    fn toggles_texfx_and_quarantines_shadowing_mods_copy() {
        let dir = TempDir::new().unwrap();
        let importer = dir.path();
        let core_libs = importer.join("Core").join("GIMI").join("Libraries");
        let texfx = core_libs.join("TexFx");
        let mods_lib = importer.join("Mods").join("Libs");
        fs::create_dir_all(&texfx).unwrap();
        fs::create_dir_all(&mods_lib).unwrap();
        fs::write(
            importer.join("d3dx.ini"),
            "[Include]\ninclude_recursive = Mods\n",
        )
        .unwrap();
        fs::write(core_libs.join("ORFix.ini"), "namespace = global\\ORFix\n").unwrap();
        fs::write(texfx.join("DISABLED_Includes.ini"), "; disabled").unwrap();
        fs::write(mods_lib.join("ORFix.ini"), "namespace = global\\ORFix\n").unwrap();

        let status = get_runtime_library_status(importer, &importer.join("Mods")).unwrap();
        assert!(status.texfx_present);
        assert!(!status.texfx_includes_enabled);
        assert!(status
            .libraries
            .iter()
            .any(|l| l.id == "orfix" && l.shadowed_in_mods));

        set_runtime_include_enabled(importer, RuntimeToggleTarget::TexFxIncludes, true).unwrap();
        assert!(texfx.join("Includes.ini").is_file());

        let res =
            resolve_shadowing_library(importer, &importer.join("Mods"), "Libs/ORFix.ini").unwrap();
        assert_eq!(res.disabled_path, "Libs/DISABLED ORFix.ini");
        assert!(mods_lib.join("DISABLED ORFix.ini").is_file());

        assert!(
            resolve_shadowing_library(importer, &importer.join("Mods"), "../d3dx.ini").is_err()
        );
    }

    #[test]
    fn ignores_orfix_companion_pair_and_handles_mods_only_subfolder_duplicates() {
        let dir = TempDir::new().unwrap();
        let importer = dir.path();
        let mods = importer.join("Mods");
        let buf = mods.join("BufferValues");
        let old_sub = mods.join("Raiden").join("OldSkin");
        fs::create_dir_all(&buf).unwrap();
        fs::create_dir_all(&old_sub).unwrap();
        fs::write(
            importer.join("d3dx.ini"),
            "[Include]\ninclude_recursive = Mods\n",
        )
        .unwrap();

        fs::write(
            buf.join("ORFix.ini"),
            "namespace = global\\ORFix\n; ORFix.ini Version 0.9.22\n",
        )
        .unwrap();
        fs::write(
            buf.join("ORFixAPI.ini"),
            "namespace = global\\ORFix\n; ORFixAPI.ini Version 0.9.22\n",
        )
        .unwrap();

        let clean = get_runtime_library_status(importer, &mods).unwrap();
        let clean_orfix = clean.libraries.iter().find(|l| l.id == "orfix").unwrap();
        assert!(!clean_orfix.duplicate_in_mods);
        assert!(!clean_orfix.shadowed_in_mods);
        assert_eq!(clean_orfix.mods_paths.len(), 1);
        assert!(resolve_shadowing_library(importer, &mods, "BufferValues/ORFix.ini").is_err());

        fs::write(
            old_sub.join("ORFix.ini"),
            "namespace = global\\ORFix\n; ORFix.ini Version 0.9.20\n",
        )
        .unwrap();
        let dup = get_runtime_library_status(importer, &mods).unwrap();
        let dup_orfix = dup.libraries.iter().find(|l| l.id == "orfix").unwrap();
        assert!(dup_orfix.duplicate_in_mods);
        assert!(!dup_orfix.shadowed_in_mods);
        assert_eq!(dup_orfix.copies.len(), 2);
        let rec = dup_orfix.copies.iter().find(|c| c.recommended).unwrap();
        assert_eq!(rec.relative_path, "BufferValues/ORFix.ini");
        assert_eq!(rec.version.as_deref(), Some("0.9.22"));

        let res = resolve_shadowing_library(importer, &mods, "Raiden/OldSkin/ORFix.ini").unwrap();
        assert_eq!(res.disabled_path, "Raiden/OldSkin/DISABLED ORFix.ini");
        assert!(old_sub.join("DISABLED ORFix.ini").is_file());
        // Cannot disable the last remaining copy in Mods/ when Core/ does not provide it.
        assert!(resolve_shadowing_library(importer, &mods, "BufferValues/ORFix.ini").is_err());

        // Add another copy and disable BufferValues/ORFix.ini -> companion ORFixAPI.ini is also disabled.
        let other = mods.join("Other").join("ORFix.ini");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(
            &other,
            "namespace = global\\ORFix\n; ORFix.ini Version 0.9.21\n",
        )
        .unwrap();
        resolve_shadowing_library(importer, &mods, "BufferValues/ORFix.ini").unwrap();
        assert!(buf.join("DISABLED ORFix.ini").is_file());
        assert!(buf.join("DISABLED ORFixAPI.ini").is_file());
        let after = get_runtime_library_status(importer, &mods).unwrap();
        let after_orfix = after.libraries.iter().find(|l| l.id == "orfix").unwrap();
        assert!(!after_orfix.duplicate_in_mods);
        assert_eq!(after_orfix.mods_paths.len(), 1);
    }

    #[test]
    fn moves_bundled_library_with_companion_to_buffer_values_and_refuses_duplicates() {
        let dir = TempDir::new().unwrap();
        let importer = dir.path();
        let mods = importer.join("Mods");
        let skin = mods.join("Raiden").join("Skin");
        fs::create_dir_all(&skin).unwrap();
        fs::write(
            importer.join("d3dx.ini"),
            "[Include]\ninclude_recursive = Mods\n",
        )
        .unwrap();
        fs::write(skin.join("ORFix.ini"), "namespace = global\\ORFix\n").unwrap();
        fs::write(skin.join("ORFixAPI.ini"), "namespace = global\\ORFix\n").unwrap();

        let moved = move_bundled_library_to_buffer_values(importer, &mods, "Raiden/Skin/ORFix.ini")
            .unwrap();
        assert_eq!(moved.library_id, "orfix");
        assert!(mods.join("BufferValues").join("ORFix.ini").is_file());
        assert!(mods.join("BufferValues").join("ORFixAPI.ini").is_file());
        assert!(!skin.join("ORFix.ini").exists());

        // Refuses when already inside BufferValues/ or when Core/ provides it.
        assert!(
            move_bundled_library_to_buffer_values(importer, &mods, "BufferValues/ORFix.ini")
                .is_err()
        );
        let core_libs = importer.join("Core").join("GIMI").join("Libraries");
        let skin2 = mods.join("Ayaka").join("Skin");
        fs::create_dir_all(&core_libs).unwrap();
        fs::create_dir_all(&skin2).unwrap();
        fs::write(core_libs.join("RabbitFX.ini"), "namespace = RabbitFX\n").unwrap();
        fs::write(skin2.join("RabbitFX.ini"), "namespace = RabbitFX\n").unwrap();
        assert!(
            move_bundled_library_to_buffer_values(importer, &mods, "Ayaka/Skin/RabbitFX.ini")
                .is_err()
        );
    }

    #[test]
    fn collapses_multi_file_core_library_package_and_ignores_zero_version() {
        let dir = TempDir::new().unwrap();
        let importer = dir.path();
        let mods = importer.join("Mods");
        let texfx_dir = importer
            .join("Core")
            .join("GIMI")
            .join("Libraries")
            .join("TexFx");
        let texfx_sub = texfx_dir.join("hic_sunt_dracones");
        let mod_dup = mods.join("SomeMod");
        fs::create_dir_all(&texfx_sub).unwrap();
        fs::create_dir_all(&mod_dup).unwrap();
        fs::write(
            importer.join("d3dx.ini"),
            "[Include]\ninclude_recursive = Mods\n",
        )
        .unwrap();
        fs::write(
            texfx_dir.join("Config.ini"),
            "namespace = TexFx\nglobal $ver = 0\n",
        )
        .unwrap();
        fs::write(
            texfx_dir.join("Main.ini"),
            "namespace = TexFx\nglobal $version = 0.0\n",
        )
        .unwrap();
        fs::write(texfx_sub.join("Legacy.ini"), "namespace = TexFx\n").unwrap();
        fs::write(mod_dup.join("TexFx.ini"), "namespace = TexFx\n").unwrap();

        let status = get_runtime_library_status(importer, &mods).unwrap();
        let texfx = status.libraries.iter().find(|l| l.id == "texfx").unwrap();
        assert!(texfx.shadowed_in_mods);
        assert_eq!(texfx.copies.len(), 2, "{:?}", texfx.copies);
        assert_eq!(
            texfx.copies[0].relative_path,
            "Core/GIMI/Libraries/TexFx/ (3 files)"
        );
        assert_eq!(texfx.copies[0].version, None);
        assert!(texfx.copies[0].recommended);
    }
}
