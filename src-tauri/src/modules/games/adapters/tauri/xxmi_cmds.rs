use crate::modules::games::application::xxmi_installer::{
    default_xxmi_install_dir, install_portable_xxmi, XxmiInstallResultDto, XxmiInstallerState,
};
use crate::modules::games::domain::models::GameType;
use crate::platform::fs::file_utils::{is_reparse_or_symlink, is_unc_or_device_path};
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};

const MAX_XXMI_CONFIG_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct XxmiDefaultInstallDirDto {
    pub path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct XxmiRuntimeStatusDto {
    pub config_found: bool,
    pub core_libraries_detected: bool,
    pub unsafe_mode: Option<bool>,
    pub importer_version: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct DirectLoaderConfigStatusDto {
    pub d3dx_ini_found: bool,
    pub includes_shared_mods: bool,
    pub suggested_include_line: String,
    pub has_local_orfix: bool,
    pub has_local_texfx: bool,
}

fn normalize_path_cmp(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    resolved
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn compute_relative_include_value(loader_dir: &Path, mods_dir: &Path) -> String {
    let loader_norm = loader_dir
        .canonicalize()
        .unwrap_or_else(|_| loader_dir.to_path_buf());
    let mods_norm = mods_dir
        .canonicalize()
        .unwrap_or_else(|_| mods_dir.to_path_buf());

    let l_comps: Vec<_> = loader_norm.components().collect();
    let m_comps: Vec<_> = mods_norm.components().collect();

    if l_comps.first() != m_comps.first() {
        return mods_norm
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
    }

    let mut common = 0usize;
    while common < l_comps.len()
        && common < m_comps.len()
        && l_comps[common]
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&m_comps[common].as_os_str().to_string_lossy())
    {
        common += 1;
    }

    let mut rel = PathBuf::new();
    for _ in common..l_comps.len() {
        rel.push("..");
    }
    for comp in &m_comps[common..] {
        rel.push(comp.as_os_str());
    }
    let out = rel.to_string_lossy().to_string();
    if out.is_empty() {
        "Mods".to_string()
    } else {
        out
    }
}

fn d3dx_ini_includes_mods(ini_text: &str, loader_dir: &Path, mods_dir: &Path) -> bool {
    let target_cmp = normalize_path_cmp(mods_dir);
    let mut in_include = false;

    for raw_line in ini_text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_include = trimmed.eq_ignore_ascii_case("[Include]");
            continue;
        }
        if !in_include {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("include_recursive") {
            continue;
        }
        let raw_target = value.trim().trim_matches('"');
        if raw_target.is_empty() {
            continue;
        }
        let candidate = Path::new(raw_target);
        let full = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            loader_dir.join(candidate)
        };
        if normalize_path_cmp(&full) == target_cmp {
            return true;
        }
    }
    false
}

fn dir_contains_library(root: &Path, needle: &str, match_dir_prefix: bool) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("disabled ") {
            continue;
        }
        let path = entry.path();
        if path.is_file() && name == needle {
            return true;
        }
        if path.is_dir() {
            if match_dir_prefix && name.starts_with(needle) {
                return true;
            }
            if dir_contains_library(&path, needle, match_dir_prefix) {
                return true;
            }
        }
    }
    false
}

fn ensure_buffer_values_dir(loader_dir: &Path) -> Result<PathBuf, AppError> {
    let mods_dir = loader_dir.join("Mods");
    if let Ok(meta) = std::fs::symlink_metadata(&mods_dir) {
        if is_reparse_or_symlink(&meta) || !meta.is_dir() {
            return Err(AppError::Validation(
                "Mods folder must be a regular, non-symlink directory.".to_string(),
            ));
        }
    }
    let target_dir = mods_dir.join("BufferValues");
    if let Ok(meta) = std::fs::symlink_metadata(&target_dir) {
        if is_reparse_or_symlink(&meta) || !meta.is_dir() {
            return Err(AppError::Validation(
                "BufferValues folder must be a regular, non-symlink directory.".to_string(),
            ));
        }
    }
    std::fs::create_dir_all(&target_dir)
        .map_err(|err| AppError::Io(format!("Failed to create BufferValues folder: {err}")))?;
    Ok(target_dir)
}

pub(crate) fn inspect_direct_loader_config_inner(
    loader_exe: &str,
    mods_path: &str,
) -> DirectLoaderConfigStatusDto {
    let loader_trimmed = loader_exe.trim();
    let mods_trimmed = mods_path.trim();
    if loader_trimmed.is_empty() || mods_trimmed.is_empty() {
        return DirectLoaderConfigStatusDto::default();
    }
    let loader_path = PathBuf::from(loader_trimmed);
    let mods_dir = PathBuf::from(mods_trimmed);
    if !loader_path.is_absolute()
        || !mods_dir.is_absolute()
        || is_unc_or_device_path(&loader_path)
        || is_unc_or_device_path(&mods_dir)
    {
        return DirectLoaderConfigStatusDto::default();
    }
    let Some(loader_dir) = loader_path.parent() else {
        return DirectLoaderConfigStatusDto::default();
    };
    let rel_value = compute_relative_include_value(loader_dir, &mods_dir);
    let suggested_include_line = format!("include_recursive = {rel_value}");
    let ini_path = loader_dir.join("d3dx.ini");
    let Ok(meta) = std::fs::symlink_metadata(&ini_path) else {
        return DirectLoaderConfigStatusDto {
            suggested_include_line,
            ..Default::default()
        };
    };
    if is_reparse_or_symlink(&meta) || !meta.is_file() || meta.len() > MAX_XXMI_CONFIG_BYTES {
        return DirectLoaderConfigStatusDto {
            suggested_include_line,
            ..Default::default()
        };
    }
    let ini_text = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let includes_shared_mods = d3dx_ini_includes_mods(&ini_text, loader_dir, &mods_dir);

    let search_roots = [loader_dir.join("Mods"), loader_dir.join("ExtraLibs")];
    let has_local_orfix = search_roots
        .iter()
        .any(|r| dir_contains_library(r, "orfix.ini", false));
    let has_local_texfx = search_roots
        .iter()
        .any(|r| dir_contains_library(r, "texfx", true));

    DirectLoaderConfigStatusDto {
        d3dx_ini_found: true,
        includes_shared_mods,
        suggested_include_line,
        has_local_orfix,
        has_local_texfx,
    }
}

pub(crate) fn patch_direct_loader_include_mods_inner(
    loader_exe: &str,
    mods_path: &str,
) -> Result<bool, AppError> {
    let loader_path = PathBuf::from(loader_exe.trim());
    let mods_dir = PathBuf::from(mods_path.trim());
    if !loader_path.is_absolute()
        || !mods_dir.is_absolute()
        || is_unc_or_device_path(&loader_path)
        || is_unc_or_device_path(&mods_dir)
    {
        return Err(AppError::Validation(
            "Loader and Mods paths must be local absolute paths.".to_string(),
        ));
    }
    let loader_dir = loader_path
        .parent()
        .ok_or_else(|| AppError::Validation("Invalid loader path.".to_string()))?;
    let ini_path = loader_dir.join("d3dx.ini");
    let meta = std::fs::symlink_metadata(&ini_path)
        .map_err(|_| AppError::NotFound(format!("d3dx.ini not found at {}", ini_path.display())))?;
    if is_reparse_or_symlink(&meta) || !meta.is_file() || meta.len() > MAX_XXMI_CONFIG_BYTES {
        return Err(AppError::Validation(
            "d3dx.ini must be a regular, non-symlink file.".to_string(),
        ));
    }

    let ini_text = std::fs::read_to_string(&ini_path)
        .map_err(|err| AppError::Io(format!("Failed to read d3dx.ini: {err}")))?;
    if let Ok(loader_meta) = std::fs::symlink_metadata(&loader_path) {
        if !is_reparse_or_symlink(&loader_meta) && loader_meta.is_file() {
            let _ = ensure_buffer_values_dir(loader_dir);
        }
    }
    if d3dx_ini_includes_mods(&ini_text, loader_dir, &mods_dir) {
        return Ok(false);
    }

    let backup_path = loader_dir.join("d3dx.ini.emmm.bak");
    if !backup_path.exists() {
        std::fs::copy(&ini_path, &backup_path)
            .map_err(|err| AppError::Io(format!("Failed to back up d3dx.ini: {err}")))?;
    }

    let eol = if ini_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let include_line = format!(
        "include_recursive = {}",
        compute_relative_include_value(loader_dir, &mods_dir)
    );
    let mut lines: Vec<String> = ini_text.lines().map(ToOwned::to_owned).collect();
    let mut insert_at: Option<usize> = None;
    let mut in_include = false;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if trimmed.eq_ignore_ascii_case("[Include]") {
                in_include = true;
                insert_at = Some(idx + 1);
            } else if in_include {
                break;
            }
            continue;
        }
        if in_include {
            if let Some((key, _)) = trimmed.split_once('=') {
                if key.trim().eq_ignore_ascii_case("include_recursive") {
                    insert_at = Some(idx + 1);
                }
            }
        }
    }

    if let Some(pos) = insert_at {
        lines.insert(pos, include_line);
    } else {
        lines.push(String::new());
        lines.push("[Include]".to_string());
        lines.push(include_line);
    }

    let mut updated = lines.join(eol);
    if ini_text.ends_with('\n') {
        updated.push_str(eol);
    }
    std::fs::write(&ini_path, updated)
        .map_err(|err| AppError::Io(format!("Failed to write d3dx.ini: {err}")))?;
    Ok(true)
}

#[tauri::command]
#[specta::specta]
pub fn inspect_direct_loader_config(
    loader_exe: String,
    mods_path: String,
) -> DirectLoaderConfigStatusDto {
    inspect_direct_loader_config_inner(&loader_exe, &mods_path)
}

#[tauri::command]
#[specta::specta]
pub fn patch_direct_loader_include_mods(
    loader_exe: String,
    mods_path: String,
) -> Result<bool, AppError> {
    patch_direct_loader_include_mods_inner(&loader_exe, &mods_path)
}

#[tauri::command]
#[specta::specta]
pub fn open_direct_loader_helpers_folder(loader_exe: String) -> Result<String, AppError> {
    let loader_path = PathBuf::from(loader_exe.trim());
    if !loader_path.is_absolute() || is_unc_or_device_path(&loader_path) {
        return Err(AppError::Validation(
            "Loader path must be a local absolute path.".to_string(),
        ));
    }
    let meta = std::fs::symlink_metadata(&loader_path)
        .map_err(|_| AppError::NotFound("Loader executable not found.".to_string()))?;
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return Err(AppError::Validation(
            "Loader path must point to a regular file.".to_string(),
        ));
    }
    let loader_dir = loader_path
        .parent()
        .ok_or_else(|| AppError::Validation("Invalid loader path.".to_string()))?;
    let target_dir = ensure_buffer_values_dir(loader_dir)?;
    crate::platform::process::reveal_in_file_manager(&target_dir)?;
    Ok(target_dir.to_string_lossy().into_owned())
}

fn find_xxmi_root_from_launcher(launcher_exe: &Path) -> Option<PathBuf> {
    let mut current = if launcher_exe.is_file() {
        launcher_exe.parent()
    } else {
        Some(launcher_exe)
    };
    for _ in 0..4 {
        let dir = current?;
        let candidate = dir.join("XXMI Launcher Config.json");
        if let Ok(meta) = std::fs::symlink_metadata(&candidate) {
            if !is_reparse_or_symlink(&meta)
                && meta.is_file()
                && meta.len() <= MAX_XXMI_CONFIG_BYTES
            {
                return Some(dir.to_path_buf());
            }
        }
        current = dir.parent();
    }
    None
}

/// Strictly read-only inspection of XXMI Launcher config and Core/ libraries.
/// Never writes to disk and never reads or returns tokens or signatures.
pub(crate) fn inspect_xxmi_runtime_status_inner(
    xxmi_launcher_exe: &str,
    game_type: GameType,
) -> XxmiRuntimeStatusDto {
    let trimmed = xxmi_launcher_exe.trim();
    if trimmed.is_empty() {
        return XxmiRuntimeStatusDto::default();
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() || is_unc_or_device_path(&path) {
        return XxmiRuntimeStatusDto::default();
    }
    let Some(xxmi_root) = find_xxmi_root_from_launcher(&path) else {
        return XxmiRuntimeStatusDto::default();
    };
    let config_path = xxmi_root.join("XXMI Launcher Config.json");
    let Ok(raw) = std::fs::read_to_string(&config_path) else {
        return XxmiRuntimeStatusDto::default();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return XxmiRuntimeStatusDto {
            config_found: true,
            ..Default::default()
        };
    };

    let importer_key = game_type.to_string();
    let importer_node = json.get("Importers").and_then(|v| v.get(&importer_key));
    let unsafe_mode = importer_node
        .and_then(|v| v.get("Migoto"))
        .and_then(|v| v.get("unsafe_mode"))
        .and_then(|v| v.as_bool());
    let importer_version = json
        .get("Packages")
        .and_then(|v| v.get("packages"))
        .and_then(|v| v.get(&importer_key))
        .and_then(|v| v.get("deployed_version"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let importer_dir = importer_node
        .and_then(|v| v.get("Importer"))
        .and_then(|v| v.get("importer_folder"))
        .and_then(|v| v.as_str())
        .map(|raw_folder| {
            let p = PathBuf::from(raw_folder.trim());
            if p.is_absolute() {
                p
            } else {
                xxmi_root.join(p)
            }
        })
        .unwrap_or_else(|| xxmi_root.join(&importer_key));

    let core_libraries_detected = importer_dir
        .join("Core")
        .join(&importer_key)
        .join("Libraries")
        .is_dir()
        || importer_dir.join("Core").is_dir();

    XxmiRuntimeStatusDto {
        config_found: true,
        core_libraries_detected,
        unsafe_mode,
        importer_version,
    }
}

#[tauri::command]
#[specta::specta]
pub fn inspect_xxmi_runtime_status(
    xxmi_launcher_exe: String,
    game_type: GameType,
) -> XxmiRuntimeStatusDto {
    inspect_xxmi_runtime_status_inner(&xxmi_launcher_exe, game_type)
}

#[tauri::command]
#[specta::specta]
pub fn get_default_xxmi_install_dir() -> XxmiDefaultInstallDirDto {
    XxmiDefaultInstallDirDto {
        path: default_xxmi_install_dir().map(|p| p.to_string_lossy().to_string()),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn install_portable_xxmi_cmd(
    app: AppHandle,
    destination: Option<String>,
    state: State<'_, XxmiInstallerState>,
) -> Result<XxmiInstallResultDto, AppError> {
    let cancel_flag = state.reset();
    install_portable_xxmi(&app, destination.as_deref(), cancel_flag).await
}

#[tauri::command]
#[specta::specta]
pub fn cancel_xxmi_install(state: State<'_, XxmiInstallerState>) -> Result<(), AppError> {
    state.cancel();
    Ok(())
}
