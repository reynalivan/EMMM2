use crate::modules::library::application::mod3d::{
    augment_manifest_with_base_assets, base_assets_cache_root, clear_base_assets_cache,
    get_base_assets_cache_stats, get_cached_snapshot_path, import_face_from_frame_dump,
    read_mod_3d_buffer_bytes, resolve_effective_base_assets_dir, resolve_mod_3d_manifest,
    resolve_mod_3d_texture_preview_path, save_cached_snapshot, BaseAssetsCacheStats,
    FrameDumpImportResult, Mod3dManifest, BASE_ASSET_PREFIX, CACHED_BASE_ASSET_PREFIX,
    CROSS_MOD_ASSET_PREFIX,
};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use std::path::{Path, PathBuf};
use tauri::{Manager, State};

fn resolve_mod_3d_target_root(
    config: &ConfigService,
    app_data_dir: &Path,
    game_id: &str,
    folder_path: &str,
    rel_path: &str,
) -> Result<(PathBuf, String), AppError> {
    if let Some(stripped) = rel_path.strip_prefix(BASE_ASSET_PREFIX) {
        let configured_base_dir =
            config.with_settings(|settings| settings.external_tools.mod_3d_base_assets_dir.clone());
        let base_dir = resolve_effective_base_assets_dir(configured_base_dir.as_deref())
            .ok_or_else(|| {
                AppError::NotFound("3D base assets directory is not configured".to_string())
            })?;
        return Ok((base_dir, stripped.to_string()));
    }
    if let Some(stripped) = rel_path.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
        return Ok((base_assets_cache_root(app_data_dir), stripped.to_string()));
    }
    if let Some(stripped) = rel_path.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
        let mods_root = config
            .with_settings(|settings| {
                settings
                    .games
                    .iter()
                    .find(|game| game.id == game_id)
                    .map(|game| game.mod_path.clone())
            })
            .ok_or_else(|| AppError::NotFound(format!("Game not found: {game_id}")))?;
        return Ok((mods_root, stripped.to_string()));
    }
    let validated = validate_path(config, game_id, folder_path)?;
    Ok((validated.as_ref().to_path_buf(), rel_path.to_string()))
}

#[specta::specta]
#[tauri::command]
pub async fn resolve_mod_3d_manifest_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Mod3dManifest, AppError> {
    let (game_type, mods_root, configured_base_dir, auto_download) = config
        .with_settings(|settings| {
            let game = settings.games.iter().find(|game| game.id == game_id)?;
            Some((
                game.game_type,
                game.mod_path.clone(),
                settings.external_tools.mod_3d_base_assets_dir.clone(),
                settings.external_tools.mod_3d_auto_download_base_assets,
            ))
        })
        .ok_or_else(|| AppError::NotFound(format!("Game not found: {game_id}")))?;
    let validated = validate_path(&config, &game_id, &folder_path)?;
    let root = validated.as_ref().to_path_buf();
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    let effective_base_dir = resolve_effective_base_assets_dir(configured_base_dir.as_deref());
    tokio::task::spawn_blocking(move || {
        let mut manifest = resolve_mod_3d_manifest(&root, game_type)?;
        augment_manifest_with_base_assets(
            &mut manifest,
            &root,
            Some(&mods_root),
            game_type,
            &app_data_dir,
            effective_base_dir.as_deref(),
            auto_download,
        );
        crate::modules::library::application::mod3d::resolver::finalize_augmented_manifest_fingerprint(
            &mut manifest,
        );
        Ok(manifest)
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn read_mod_3d_buffer_base64_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    rel_path: String,
) -> Result<String, AppError> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    let (target_root, target_rel) =
        resolve_mod_3d_target_root(&config, &app_data_dir, &game_id, &folder_path, &rel_path)?;
    let bytes =
        tokio::task::spawn_blocking(move || read_mod_3d_buffer_bytes(&target_root, &target_rel))
            .await
            .map_err(|err| AppError::Io(err.to_string()))??;
    Ok(BASE64.encode(bytes))
}

#[specta::specta]
#[tauri::command]
pub async fn download_mod_3d_face_assets_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<bool, AppError> {
    let (game_type, mods_root) =
        config.require_game(&game_id, |game| (game.game_type, game.mod_path.clone()))?;
    let validated = validate_path(&config, &game_id, &folder_path)?;
    let root = validated.as_ref().to_path_buf();
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::mod3d::base_assets::download_character_face_assets(
            &root,
            Some(&mods_root),
            game_type,
            &app_data_dir,
        )
        .map_err(AppError::Io)
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn import_mod_3d_face_from_frame_dump_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    character_name: String,
    dump_dir: Option<String>,
    mod_folder_path: Option<String>,
) -> Result<FrameDumpImportResult, AppError> {
    let (game_type, mods_root, game_exe) = config.require_game(&game_id, |game| {
        (game.game_type, game.mod_path.clone(), game.game_exe.clone())
    })?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    let validated_mod = match mod_folder_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        Some(path) => Some(
            validate_path(&config, &game_id, &path)?
                .as_ref()
                .to_path_buf(),
        ),
        None => None,
    };
    let explicit = dump_dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    tokio::task::spawn_blocking(move || {
        import_face_from_frame_dump(
            &app_data_dir,
            Some(&mods_root),
            game_exe.as_deref(),
            game_type,
            &character_name,
            explicit.as_deref(),
            validated_mod.as_deref(),
        )
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn get_mod_3d_base_assets_cache_stats_cmd(
    app: tauri::AppHandle,
) -> Result<BaseAssetsCacheStats, AppError> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    tokio::task::spawn_blocking(move || Ok(get_base_assets_cache_stats(&app_data_dir)))
        .await
        .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn clear_mod_3d_base_assets_cache_cmd(app: tauri::AppHandle) -> Result<u32, AppError> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    tokio::task::spawn_blocking(move || clear_base_assets_cache(&app_data_dir))
        .await
        .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn get_mod_3d_snapshot_path_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    fingerprint: String,
    preset_id: String,
) -> Result<Option<String>, AppError> {
    let validated = validate_path(&config, &game_id, &folder_path)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    let key_path = validated.to_string_lossy().to_string();
    Ok(
        get_cached_snapshot_path(&app_data_dir, &key_path, &fingerprint, &preset_id)
            .map(|p| p.to_string_lossy().to_string()),
    )
}

#[specta::specta]
#[tauri::command]
pub async fn save_mod_3d_snapshot_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    fingerprint: String,
    preset_id: String,
    image_base64: String,
) -> Result<String, AppError> {
    let validated = validate_path(&config, &game_id, &folder_path)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    // Base64 expands 3 bytes into 4 characters; reject oversized payloads before allocating.
    let encoded = image_base64.trim();
    let max_encoded_len =
        crate::modules::library::application::mod3d::MAX_SNAPSHOT_BYTES.div_ceil(3) * 4 + 4;
    if encoded.len() > max_encoded_len {
        return Err(AppError::Validation(
            "Snapshot image is larger than the allowed size".to_string(),
        ));
    }
    let bytes = BASE64
        .decode(encoded)
        .map_err(|err| AppError::Validation(format!("Invalid snapshot base64: {err}")))?;
    let key_path = validated.to_string_lossy().to_string();
    let saved = tokio::task::spawn_blocking(move || {
        save_cached_snapshot(&app_data_dir, &key_path, &fingerprint, &preset_id, &bytes)
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))??;
    Ok(saved.to_string_lossy().to_string())
}

#[specta::specta]
#[tauri::command]
pub async fn resolve_mod_3d_texture_preview_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    rel_path: String,
    max_dimension: u32,
    fix_zero_alpha: bool,
) -> Result<String, AppError> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    let (root, target_rel) =
        resolve_mod_3d_target_root(&config, &app_data_dir, &game_id, &folder_path, &rel_path)?;
    let textures_dir = app_data_dir.join("mod3d-textures");
    let resolved = tokio::task::spawn_blocking(move || {
        resolve_mod_3d_texture_preview_path(
            &app_data_dir,
            &root,
            &target_rel,
            max_dimension,
            fix_zero_alpha,
        )
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))??;
    if !resolved.starts_with(&textures_dir)
        && app.asset_protocol_scope().allow_file(&resolved).is_ok()
    {
        crate::modules::system::api::app::app_service::track_allowed_mod3d_texture_file(
            resolved.clone(),
        );
    }
    Ok(resolved.to_string_lossy().to_string())
}

fn find_installed_blender_exe() -> Option<PathBuf> {
    if let Ok(path_var) = std::env::var("PATH") {
        let exe_name = if cfg!(windows) {
            "blender.exe"
        } else {
            "blender"
        };
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    #[cfg(windows)]
    {
        for root in [
            r"C:\Program Files\Blender Foundation",
            r"C:\Program Files (x86)\Blender Foundation",
        ] {
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            dirs.sort_by(|a, b| b.cmp(a));
            for dir in dirs {
                let candidate = dir.join("blender.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

#[specta::specta]
#[tauri::command]
pub async fn detect_blender_path_cmd() -> Result<Option<String>, AppError> {
    let found = tokio::task::spawn_blocking(find_installed_blender_exe)
        .await
        .map_err(|err| AppError::Io(err.to_string()))?;
    Ok(found.map(|p| p.to_string_lossy().to_string()))
}

fn is_unc_path_str(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    raw.starts_with(r"\\")
        || raw.starts_with("//")
        || lower.starts_with(r"\\?\unc")
        || lower.starts_with(r"\\.\unc")
}

fn is_unc_canonical_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    if path.components().any(|c| {
        matches!(
            c,
            Component::Prefix(p)
                if matches!(p.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
        )
    }) {
        return true;
    }
    let s = path.to_string_lossy();
    let lower = s.to_ascii_lowercase();
    s.starts_with("//") || lower.starts_with(r"\\?\unc") || lower.starts_with(r"\\.\unc")
}

pub(crate) fn validate_blender_exe_path(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "Blender executable path cannot be empty.".to_string(),
        ));
    }
    if is_unc_path_str(trimmed) {
        return Err(AppError::Validation(
            "UNC paths are not allowed for Blender executable.".to_string(),
        ));
    }
    let p = PathBuf::from(trimmed);
    if !p.is_absolute() || is_unc_canonical_path(&p) {
        return Err(AppError::Validation(
            "Blender executable path must be a local absolute path.".to_string(),
        ));
    }
    let meta = std::fs::symlink_metadata(&p).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound(format!("Blender executable not found: {trimmed}"))
        } else {
            AppError::Validation(format!("Invalid Blender executable path: {err}"))
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(AppError::Validation(
            "Symlinks are not allowed for Blender executable.".to_string(),
        ));
    }
    if !meta.is_file() {
        return Err(AppError::Validation(
            "Blender executable path must point to a file.".to_string(),
        ));
    }
    let canon = std::fs::canonicalize(&p)
        .map_err(|err| AppError::Validation(format!("Failed to resolve Blender path: {err}")))?;
    if is_unc_canonical_path(&canon) || !canon.is_file() {
        return Err(AppError::Validation(
            "Resolved Blender path must be a local file.".to_string(),
        ));
    }
    let is_blender_name = canon
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case("blender.exe")
            } else {
                name == "blender"
            }
        });
    if !is_blender_name {
        return Err(AppError::Validation(
            "Executable must be named blender.exe.".to_string(),
        ));
    }
    Ok(canon)
}

#[specta::specta]
#[tauri::command]
pub async fn open_mod_in_blender_cmd(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    blender_path: Option<String>,
) -> Result<String, AppError> {
    let validated = validate_path(&config, &game_id, &folder_path)?;
    let mod_dir = validated.as_ref().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let exe = match blender_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => validate_blender_exe_path(raw)?,
            None => {
                let detected = find_installed_blender_exe().ok_or_else(|| {
                    AppError::NotFound("Blender executable was not detected".to_string())
                })?;
                validate_blender_exe_path(&detected.to_string_lossy())?
            }
        };
        let mut cmd = std::process::Command::new(&exe);
        cmd.current_dir(&mod_dir);
        if let Some(blend_file) = std::fs::read_dir(&mod_dir).ok().and_then(|entries| {
            entries.flatten().map(|e| e.path()).find(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("blend"))
            })
        }) {
            cmd.arg(blend_file);
        }
        cmd.spawn()
            .map_err(|err| AppError::Io(format!("Failed to launch Blender: {err}")))?;
        Ok(exe.to_string_lossy().to_string())
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))?
}

pub(crate) const MAX_STUDIO_EXPORT_BYTES: usize = 128 * 1024 * 1024;
const GLB_MAGIC: &[u8; 4] = b"glTF";
const WEBM_EBML_MAGIC: &[u8; 4] = &[0x1A, 0x45, 0xDF, 0xA3];

pub(crate) fn save_studio_export_bytes_to_path_with_limit(
    dest: &Path,
    bytes: &[u8],
    max_bytes: usize,
) -> Result<(), AppError> {
    let raw_str = dest.to_string_lossy();
    if raw_str.trim().is_empty() || is_unc_path_str(&raw_str) {
        return Err(AppError::Validation(
            "Export destination must be a non-empty local path.".to_string(),
        ));
    }
    if !dest.is_absolute() || is_unc_canonical_path(dest) {
        return Err(AppError::Validation(
            "Export destination must be a local absolute path.".to_string(),
        ));
    }
    let ext = dest
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "glb" && ext != "webm" {
        return Err(AppError::Validation(format!(
            "Unsupported studio export extension '.{ext}' (allowed: .glb, .webm)."
        )));
    }
    if bytes.is_empty() {
        return Err(AppError::Validation(
            "Studio export payload cannot be empty.".to_string(),
        ));
    }
    if bytes.len() > max_bytes {
        return Err(AppError::Validation(format!(
            "Studio export payload exceeds size limit ({} > {} bytes).",
            bytes.len(),
            max_bytes
        )));
    }
    if ext == "glb" {
        if bytes.len() < 12 || &bytes[0..4] != GLB_MAGIC {
            return Err(AppError::Validation(
                "Invalid GLB payload: missing 'glTF' magic header or truncated header.".to_string(),
            ));
        }
    } else if bytes.len() < 4 || &bytes[0..4] != WEBM_EBML_MAGIC {
        return Err(AppError::Validation(
            "Invalid WebM payload: missing EBML header.".to_string(),
        ));
    }
    let parent = dest.parent().ok_or_else(|| {
        AppError::Validation("Export destination has no parent directory.".to_string())
    })?;
    if !parent.is_dir() {
        return Err(AppError::Validation(format!(
            "Export parent directory does not exist: {}",
            parent.display()
        )));
    }
    if let Ok(meta) = std::fs::symlink_metadata(dest) {
        if meta.file_type().is_symlink() {
            return Err(AppError::Validation(
                "Export destination cannot be a symlink.".to_string(),
            ));
        }
        if meta.is_dir() {
            return Err(AppError::Validation(
                "Export destination points to a directory.".to_string(),
            ));
        }
    }
    crate::platform::fs::atomic_file::atomic_write(dest, bytes)
}

pub(crate) fn save_studio_export_bytes_to_path(dest: &Path, bytes: &[u8]) -> Result<(), AppError> {
    save_studio_export_bytes_to_path_with_limit(dest, bytes, MAX_STUDIO_EXPORT_BYTES)
}

#[specta::specta]
#[tauri::command]
pub async fn save_studio_export_bytes_cmd(
    dest_path: String,
    bytes: Vec<u8>,
) -> Result<(), AppError> {
    let dest = PathBuf::from(dest_path.trim());
    tokio::task::spawn_blocking(move || save_studio_export_bytes_to_path(&dest, &bytes))
        .await
        .map_err(|err| AppError::Io(err.to_string()))?
}

#[cfg(test)]
#[path = "tests/studio_cmds_tests.rs"]
mod studio_cmds_tests;
