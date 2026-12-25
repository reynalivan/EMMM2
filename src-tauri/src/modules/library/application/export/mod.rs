//! Clean modpack exporter (folder copy or DEFLATE ZIP) with portable JSON manifest.

pub mod share_code;

use crate::shared::errors::AppError;
use crate::shared::path_key::folder_path_key;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModpackExportFormat {
    Folder,
    Zip,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModpackExportRequest {
    pub game_id: String,
    pub mod_paths: Vec<String>,
    pub destination_dir: String,
    pub pack_name: String,
    pub format: ModpackExportFormat,
    #[serde(default = "default_true")]
    pub organize_by_object: bool,
    #[serde(default = "default_true")]
    pub strip_internal_files: bool,
    #[serde(default)]
    pub force_enabled_names: bool,
    #[serde(default)]
    pub include_unsafe: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ModpackExportPreview {
    pub mod_count: u32,
    pub total_bytes: f64,
    pub skipped_missing: u32,
    pub skipped_unsafe: u32,
    pub destination_path: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ModpackExportResult {
    pub output_path: String,
    pub exported_count: u32,
    pub skipped_count: u32,
    pub total_bytes: f64,
    pub manifest_path: Option<String>,
    pub share_code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModpackExportProgressEvent {
    pub done: u32,
    pub total: u32,
    pub current: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportManifestModEntry {
    pub name: String,
    pub relative_path: String,
    pub object_name: Option<String>,
    pub is_safe: bool,
    pub gb_item_id: Option<u64>,
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportManifest {
    pub version: String,
    pub game_id: String,
    pub exported_at: String,
    pub mods: Vec<ExportManifestModEntry>,
}

struct ModDbMeta {
    object_name: Option<String>,
    is_safe: bool,
    gb_item_id: Option<u64>,
    source_url: Option<String>,
}

struct ResolvedModTarget {
    source_dir: PathBuf,
    target_rel_dir: PathBuf,
    display_name: String,
    is_safe: bool,
    object_name: Option<String>,
    gb_item_id: Option<u64>,
    source_url: Option<String>,
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        )
}

fn sanitize_segment(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control()
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        fallback.to_string()
    } else if is_windows_reserved_name(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn strip_disabled_prefix(name: &str) -> &str {
    let mut current = name;
    loop {
        if let Some(rest) = current.strip_prefix("DISABLED ") {
            current = rest;
        } else if let Some(rest) = current.strip_prefix("DISABLED_") {
            current = rest;
        } else {
            break;
        }
    }
    current.trim()
}

fn is_internal_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with(".jasm_")
        || lower.starts_with(".emmm-")
        || lower == ".mod_viewer.json"
        || lower.ends_with(".emmm-bak")
}

fn canonicalize_with_existing_ancestor(path: &Path) -> PathBuf {
    let mut tail: Vec<std::path::Component<'_>> = Vec::new();
    let mut current = path;
    while !current.exists() {
        let mut comps = current.components();
        let Some(last) = comps.next_back() else {
            return path.to_path_buf();
        };
        if matches!(
            last,
            std::path::Component::RootDir | std::path::Component::Prefix(_)
        ) {
            return path.to_path_buf();
        }
        tail.push(last);
        current = comps.as_path();
        if current.as_os_str().is_empty() {
            return path.to_path_buf();
        }
    }
    let mut resolved = current
        .canonicalize()
        .unwrap_or_else(|_| current.to_path_buf());
    for comp in tail.into_iter().rev() {
        match comp {
            std::path::Component::Normal(seg) => resolved.push(seg),
            std::path::Component::ParentDir => {
                resolved.pop();
            }
            std::path::Component::CurDir => {}
            _ => {}
        }
    }
    resolved
}

fn normalize_compare_path(path: &Path) -> PathBuf {
    let stripped = crate::platform::process::strip_windows_verbatim_prefix(path);
    #[cfg(windows)]
    {
        PathBuf::from(stripped.to_string_lossy().to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        stripped
    }
}

fn ensure_destination_outside_mods_root(
    mods_root: &Path,
    destination_dir: &Path,
) -> Result<(), AppError> {
    if !destination_dir.is_absolute() {
        return Err(AppError::Validation(
            "Export destination must be an absolute directory path".to_string(),
        ));
    }
    if destination_dir.exists() && !destination_dir.is_dir() {
        return Err(AppError::Validation(
            "Export destination path is not a directory".to_string(),
        ));
    }
    let norm_root = normalize_compare_path(&canonicalize_with_existing_ancestor(mods_root));
    let norm_dest = normalize_compare_path(&canonicalize_with_existing_ancestor(destination_dir));
    if norm_dest.starts_with(&norm_root) {
        return Err(AppError::Validation(
            "Export destination cannot be inside the game Mods folder".to_string(),
        ));
    }
    Ok(())
}

fn resolve_validated_mod_dir(mods_root: &Path, raw: &str) -> Result<Option<PathBuf>, AppError> {
    let raw_path = Path::new(raw);
    if raw_path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::Security(
            "Export mod path cannot contain parent traversal ('..')".to_string(),
        ));
    }
    let candidate = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        mods_root.join(raw_path)
    };
    let Ok(meta) = fs::symlink_metadata(&candidate) else {
        return Ok(None);
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Ok(None);
    }
    let canon_root = mods_root.canonicalize()?;
    let canon_candidate = candidate.canonicalize()?;
    if !canon_candidate.starts_with(&canon_root) || canon_candidate == canon_root {
        return Err(AppError::Security(
            "Export mod path must stay inside the game Mods folder".to_string(),
        ));
    }
    Ok(Some(canon_candidate))
}

fn collect_export_files(
    dir: &Path,
    strip_internal: bool,
    base: &Path,
    out: &mut Vec<(PathBuf, PathBuf, u64)>,
) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if strip_internal && is_internal_file_name(&name) {
            continue;
        }
        if meta.is_dir() {
            total = total.saturating_add(collect_export_files(&path, strip_internal, base, out));
        } else if meta.is_file() {
            let rel = path.strip_prefix(base).unwrap_or(&path).to_path_buf();
            let len = meta.len();
            total = total.saturating_add(len);
            out.push((path, rel, len));
        }
    }
    total
}

fn compute_unique_rel_dir(
    used: &mut HashSet<String>,
    parent: Option<&str>,
    raw_name: &str,
) -> PathBuf {
    let base_name = sanitize_segment(raw_name, "mod");
    let mut attempt = 1usize;
    loop {
        let candidate_name = if attempt == 1 {
            base_name.clone()
        } else {
            format!("{base_name}_{attempt}")
        };
        let rel = match parent {
            Some(obj) if !obj.is_empty() => PathBuf::from(obj).join(&candidate_name),
            _ => PathBuf::from(&candidate_name),
        };
        let key = rel
            .to_string_lossy()
            .to_ascii_lowercase()
            .replace('\\', "/");
        if used.insert(key) {
            return rel;
        }
        attempt += 1;
    }
}

fn compute_output_path(request: &ModpackExportRequest) -> PathBuf {
    let base = sanitize_segment(&request.pack_name, "emmm-modpack");
    let dest = PathBuf::from(&request.destination_dir);
    match request.format {
        ModpackExportFormat::Folder => dest.join(base),
        ModpackExportFormat::Zip => {
            if base.to_ascii_lowercase().ends_with(".zip") {
                dest.join(base)
            } else {
                dest.join(format!("{base}.zip"))
            }
        }
    }
}

fn temp_output_path(output_path: &Path) -> PathBuf {
    let mut name = output_path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "emmm-export".into());
    name.push(".emmm-tmp");
    output_path.with_file_name(name)
}

fn cleanup_temp_path(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else if path.exists() {
        let _ = fs::remove_file(path);
    }
}

fn backup_output_path(output_path: &Path) -> PathBuf {
    let mut name = output_path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "emmm-export".into());
    name.push(format!(".emmm-bak-{}", uuid::Uuid::new_v4().as_simple()));
    output_path.with_file_name(name)
}

fn replace_output_atomic(tmp_path: &Path, out_path: &Path) -> Result<(), AppError> {
    let backup = if fs::symlink_metadata(out_path).is_ok() {
        let bak = backup_output_path(out_path);
        fs::rename(out_path, &bak).map_err(|err| {
            cleanup_temp_path(tmp_path);
            AppError::Io(format!(
                "Failed to back up existing export output '{}': {err}",
                out_path.display()
            ))
        })?;
        Some(bak)
    } else {
        None
    };

    if let Err(err) = fs::rename(tmp_path, out_path) {
        if let Some(bak) = backup {
            if let Err(rb_err) = fs::rename(&bak, out_path) {
                log::error!(
                    "Failed to restore export backup '{}' -> '{}': {rb_err}",
                    bak.display(),
                    out_path.display()
                );
                cleanup_temp_path(tmp_path);
                return Err(AppError::Io(format!(
                    "Failed to finalize export '{err}'; backup restore also failed ({rb_err}); backup preserved at {}",
                    bak.display()
                )));
            }
        }
        cleanup_temp_path(tmp_path);
        return Err(err.into());
    }

    if let Some(bak) = backup {
        cleanup_temp_path(&bak);
    }
    Ok(())
}

async fn load_mod_metadata_map(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<HashMap<String, ModDbMeta>, AppError> {
    let rows = sqlx::query(
        r#"SELECT m.folder_path, m.is_safe, o.name AS object_name,
                  l.gb_item_id, l.profile_url
             FROM mods m
             LEFT JOIN objects o ON o.id = m.object_id
             LEFT JOIN mod_gb_links l
               ON l.game_id = m.game_id
              AND l.mod_path_key = LOWER(REPLACE(m.folder_path, '\', '/'))
            WHERE m.game_id = ?"#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    let mut map = HashMap::with_capacity(rows.len());
    for row in rows {
        let folder_path: String = row.try_get("folder_path")?;
        let key = folder_path_key(&folder_path, None);
        let gb_item_id = row
            .try_get::<Option<i64>, _>("gb_item_id")?
            .filter(|id| *id > 0)
            .map(|id| id as u64);
        map.insert(
            key,
            ModDbMeta {
                object_name: row.try_get("object_name")?,
                is_safe: row.try_get::<Option<i64>, _>("is_safe")?.unwrap_or(1) != 0,
                gb_item_id,
                source_url: row.try_get("profile_url")?,
            },
        );
    }
    Ok(map)
}

async fn resolve_targets(
    pool: &SqlitePool,
    mods_root: &Path,
    request: &ModpackExportRequest,
) -> Result<(Vec<ResolvedModTarget>, u32, u32), AppError> {
    let meta_map = load_mod_metadata_map(pool, &request.game_id).await?;
    let canon_root = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let mut used = HashSet::new();
    let mut targets = Vec::new();
    let mut skipped_missing = 0u32;
    let mut skipped_unsafe = 0u32;

    for raw_path in &request.mod_paths {
        let Some(source_dir) = resolve_validated_mod_dir(mods_root, raw_path)? else {
            skipped_missing = skipped_missing.saturating_add(1);
            continue;
        };
        let rel_to_root = source_dir
            .strip_prefix(&canon_root)
            .unwrap_or(&source_dir)
            .to_string_lossy()
            .to_string();
        let db_meta = meta_map.get(&folder_path_key(&rel_to_root, None));
        let is_safe = db_meta.map(|m| m.is_safe).unwrap_or(true);
        if !request.include_unsafe && !is_safe {
            skipped_unsafe = skipped_unsafe.saturating_add(1);
            continue;
        }
        let raw_folder_name = source_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "mod".to_string());
        let folder_name = if request.force_enabled_names {
            strip_disabled_prefix(&raw_folder_name).to_string()
        } else {
            raw_folder_name.clone()
        };
        let object_name = db_meta.and_then(|m| m.object_name.clone());
        let parent_dir = if request.organize_by_object {
            object_name
                .as_deref()
                .map(|obj| sanitize_segment(obj, "Other"))
        } else {
            None
        };
        let target_rel_dir = compute_unique_rel_dir(&mut used, parent_dir.as_deref(), &folder_name);
        targets.push(ResolvedModTarget {
            source_dir,
            target_rel_dir,
            display_name: strip_disabled_prefix(&raw_folder_name).to_string(),
            is_safe,
            object_name,
            gb_item_id: db_meta.and_then(|m| m.gb_item_id),
            source_url: db_meta.and_then(|m| m.source_url.clone()),
        });
    }

    Ok((targets, skipped_missing, skipped_unsafe))
}

fn run_export_loop<F>(
    app: Option<&tauri::AppHandle>,
    game_id: String,
    targets: &[ResolvedModTarget],
    strip_internal: bool,
    cancel_flag: &AtomicBool,
    mut write_file: F,
) -> Result<(u32, u64, Vec<u8>, Vec<u64>), AppError>
where
    F: FnMut(&Path, &Path) -> Result<(), AppError>,
{
    let total = targets.len() as u32;
    let mut manifest_entries = Vec::with_capacity(targets.len());
    let mut gb_ids = Vec::new();
    let mut copied_bytes = 0u64;

    for (index, target) in targets.iter().enumerate() {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }
        let mut files = Vec::new();
        let bytes = collect_export_files(
            &target.source_dir,
            strip_internal,
            &target.source_dir,
            &mut files,
        );
        for (src_file, rel_file, _) in files {
            if cancel_flag.load(Ordering::Relaxed) {
                return Err(AppError::Cancelled);
            }
            let rel_entry = target.target_rel_dir.join(rel_file);
            write_file(&src_file, &rel_entry)?;
        }
        copied_bytes = copied_bytes.saturating_add(bytes);
        if let Some(id) = target.gb_item_id {
            gb_ids.push(id);
        }
        manifest_entries.push(ExportManifestModEntry {
            name: target.display_name.clone(),
            relative_path: target.target_rel_dir.to_string_lossy().replace('\\', "/"),
            object_name: target.object_name.clone(),
            is_safe: target.is_safe,
            gb_item_id: target.gb_item_id,
            source_url: target.source_url.clone(),
        });
        if let Some(handle) = app {
            let _ = handle.emit(
                "export:progress",
                ModpackExportProgressEvent {
                    done: index as u32 + 1,
                    total,
                    current: target.display_name.clone(),
                },
            );
        }
    }

    let manifest = ExportManifest {
        version: "1.0".to_string(),
        game_id,
        exported_at: chrono::Utc::now().to_rfc3339(),
        mods: manifest_entries,
    };
    let manifest_json =
        serde_json::to_vec_pretty(&manifest).map_err(|err| AppError::Internal(err.to_string()))?;
    Ok((total, copied_bytes, manifest_json, gb_ids))
}

pub async fn preview_modpack_export(
    pool: &SqlitePool,
    mods_root: &Path,
    request: &ModpackExportRequest,
) -> Result<ModpackExportPreview, AppError> {
    if request.mod_paths.is_empty() {
        return Err(AppError::Validation(
            "Select at least one mod to export".to_string(),
        ));
    }
    ensure_destination_outside_mods_root(mods_root, Path::new(&request.destination_dir))?;
    let (targets, skipped_missing, skipped_unsafe) =
        resolve_targets(pool, mods_root, request).await?;
    let mod_count = targets.len() as u32;
    let strip_internal = request.strip_internal_files;
    let total_bytes: u64 = tokio::task::spawn_blocking(move || {
        targets
            .iter()
            .map(|target| {
                let mut files = Vec::new();
                collect_export_files(
                    &target.source_dir,
                    strip_internal,
                    &target.source_dir,
                    &mut files,
                )
            })
            .sum()
    })
    .await
    .map_err(|err| AppError::Internal(format!("Export preview task failed: {err}")))?;

    Ok(ModpackExportPreview {
        mod_count,
        total_bytes: total_bytes as f64,
        skipped_missing,
        skipped_unsafe,
        destination_path: compute_output_path(request).to_string_lossy().to_string(),
    })
}

pub async fn execute_modpack_export(
    app: Option<&tauri::AppHandle>,
    pool: &SqlitePool,
    mods_root: &Path,
    request: &ModpackExportRequest,
    cancel_flag: std::sync::Arc<AtomicBool>,
) -> Result<ModpackExportResult, AppError> {
    if request.mod_paths.is_empty() {
        return Err(AppError::Validation(
            "Select at least one mod to export".to_string(),
        ));
    }
    ensure_destination_outside_mods_root(mods_root, Path::new(&request.destination_dir))?;
    let (targets, skipped_missing, skipped_unsafe) =
        resolve_targets(pool, mods_root, request).await?;
    if targets.is_empty() {
        return Err(AppError::Validation(
            "No eligible mods remain to export after filtering".to_string(),
        ));
    }

    let output_path = compute_output_path(request);
    let temp_path = temp_output_path(&output_path);
    let strip_internal = request.strip_internal_files;
    let format = request.format;
    let game_id = request.game_id.clone();
    let app_opt = app.cloned();
    let out_for_task = output_path.clone();
    let tmp_for_task = temp_path.clone();

    let (exported_count, total_bytes, manifest_path, gb_ids) = tokio::task::spawn_blocking(
        move || -> Result<(u32, u64, Option<String>, Vec<u64>), AppError> {
            cleanup_temp_path(&tmp_for_task);
            if format == ModpackExportFormat::Folder {
                fs::create_dir_all(&tmp_for_task)?;
                let outcome = run_export_loop(
                    app_opt.as_ref(),
                    game_id,
                    &targets,
                    strip_internal,
                    &cancel_flag,
                    |src, rel| {
                        let dst = tmp_for_task.join(rel);
                        if let Some(parent) = dst.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::copy(src, dst)?;
                        Ok(())
                    },
                );
                let (total, copied_bytes, manifest_json, gb_ids) = match outcome {
                    Ok(res) => res,
                    Err(err) => {
                        cleanup_temp_path(&tmp_for_task);
                        return Err(err);
                    }
                };
                if let Err(err) = fs::write(
                    tmp_for_task.join("emmm-export-manifest.json"),
                    manifest_json,
                ) {
                    cleanup_temp_path(&tmp_for_task);
                    return Err(err.into());
                }
                replace_output_atomic(&tmp_for_task, &out_for_task)?;
                let manifest_file = out_for_task.join("emmm-export-manifest.json");
                return Ok((
                    total,
                    copied_bytes,
                    Some(manifest_file.to_string_lossy().to_string()),
                    gb_ids,
                ));
            }

            if let Some(parent) = tmp_for_task.parent() {
                fs::create_dir_all(parent)?;
            }
            let file = fs::File::create(&tmp_for_task)?;
            let mut zip = zip::ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            let outcome = run_export_loop(
                app_opt.as_ref(),
                game_id,
                &targets,
                strip_internal,
                &cancel_flag,
                |src, rel| {
                    let entry_name = rel.to_string_lossy().replace('\\', "/");
                    zip.start_file(entry_name, options)
                        .map_err(|err| AppError::Io(err.to_string()))?;
                    let mut reader = fs::File::open(src)?;
                    std::io::copy(&mut reader, &mut zip)?;
                    Ok(())
                },
            );
            let (total, copied_bytes, manifest_json, gb_ids) = match outcome {
                Ok(res) => res,
                Err(err) => {
                    drop(zip);
                    cleanup_temp_path(&tmp_for_task);
                    return Err(err);
                }
            };
            if let Err(err) = zip
                .start_file("emmm-export-manifest.json", options)
                .map_err(|e| AppError::Io(e.to_string()))
                .and_then(|_| zip.write_all(&manifest_json).map_err(AppError::from))
                .and_then(|_| zip.finish().map_err(|e| AppError::Io(e.to_string())))
            {
                cleanup_temp_path(&tmp_for_task);
                return Err(err);
            }
            replace_output_atomic(&tmp_for_task, &out_for_task)?;
            Ok((total, copied_bytes, None, gb_ids))
        },
    )
    .await
    .map_err(|err| AppError::Internal(format!("Export worker failed: {err}")))??;

    let unique_gb_ids: HashSet<u64> = gb_ids.iter().copied().filter(|id| *id > 0).collect();
    let code = if unique_gb_ids.len() > 500 {
        log::warn!(
            "Skipping share code generation for export '{}': {} unique GameBanana IDs exceed limit of 500",
            output_path.display(),
            unique_gb_ids.len()
        );
        None
    } else {
        match share_code::encode_share_code(&request.game_id, &gb_ids) {
            Ok(code) => code,
            Err(err) => {
                log::warn!(
                    "Skipping share code generation for committed export '{}': {err}",
                    output_path.display()
                );
                None
            }
        }
    };
    Ok(ModpackExportResult {
        output_path: output_path.to_string_lossy().to_string(),
        exported_count,
        skipped_count: skipped_missing.saturating_add(skipped_unsafe),
        total_bytes: total_bytes as f64,
        manifest_path,
        share_code: code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::init_test_db;

    #[test]
    fn rejects_destination_inside_mods_root() {
        let dir = tempfile::tempdir().unwrap();
        let mods_root = dir.path().join("Mods");
        let inside = mods_root.join("Exports");
        fs::create_dir_all(&inside).unwrap();
        assert!(ensure_destination_outside_mods_root(&mods_root, &inside).is_err());

        let outside = dir.path().join("Exports");
        fs::create_dir_all(&outside).unwrap();
        assert!(ensure_destination_outside_mods_root(&mods_root, &outside).is_ok());
    }

    #[test]
    fn rejects_parent_traversal_and_paths_outside_mods_root() {
        let dir = tempfile::tempdir().unwrap();
        let mods_root = dir.path().join("Mods");
        let outside = dir.path().join("Secret");
        fs::create_dir_all(&mods_root).unwrap();
        fs::create_dir_all(&outside).unwrap();

        assert!(resolve_validated_mod_dir(&mods_root, "../Secret").is_err());
        assert!(resolve_validated_mod_dir(&mods_root, outside.to_string_lossy().as_ref()).is_err());
    }

    #[test]
    fn strips_internal_files_and_disabled_prefix_and_dedups_names() {
        assert_eq!(strip_disabled_prefix("DISABLED Cool Mod"), "Cool Mod");
        assert_eq!(strip_disabled_prefix("DISABLED_Cool Mod"), "Cool Mod");
        assert!(is_internal_file_name(".JASM_Config.json"));
        assert!(is_internal_file_name(".emmm-meta.json"));
        assert!(is_internal_file_name(".mod_viewer.json"));
        assert!(!is_internal_file_name("mod.ini"));

        let mut used = HashSet::new();
        let a = compute_unique_rel_dir(&mut used, Some("Amber"), "Cool Mod");
        let b = compute_unique_rel_dir(&mut used, Some("Amber"), "Cool Mod");
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn execute_modpack_export_folder_zip_and_cancel_cleans_temp() {
        let ctx = init_test_db().await;
        let dir = tempfile::tempdir().unwrap();
        let mods_root = dir.path().join("Mods");
        let mod_dir = mods_root.join("CharA").join("DISABLED Skin");
        let out_root = dir.path().join("Exports");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::create_dir_all(&out_root).unwrap();
        fs::write(mod_dir.join("mod.ini"), "[TextureOverride]\n").unwrap();
        fs::write(mod_dir.join(".JASM_Config.json"), "{}").unwrap();

        let base_req = ModpackExportRequest {
            game_id: "gimi".to_string(),
            mod_paths: vec!["CharA/DISABLED Skin".to_string()],
            destination_dir: out_root.to_string_lossy().to_string(),
            pack_name: "MyPack".to_string(),
            format: ModpackExportFormat::Folder,
            organize_by_object: false,
            strip_internal_files: true,
            force_enabled_names: true,
            include_unsafe: true,
        };

        let preview = preview_modpack_export(&ctx.pool, &mods_root, &base_req)
            .await
            .unwrap();
        assert_eq!(preview.mod_count, 1);

        let folder_res = execute_modpack_export(
            None,
            &ctx.pool,
            &mods_root,
            &base_req,
            std::sync::Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert_eq!(folder_res.exported_count, 1);
        assert!(out_root.join("MyPack/Skin/mod.ini").exists());
        assert!(!out_root.join("MyPack/Skin/.JASM_Config.json").exists());
        assert!(out_root.join("MyPack/emmm-export-manifest.json").exists());

        let mut zip_req = base_req.clone();
        zip_req.format = ModpackExportFormat::Zip;
        let zip_res = execute_modpack_export(
            None,
            &ctx.pool,
            &mods_root,
            &zip_req,
            std::sync::Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert!(Path::new(&zip_res.output_path).exists());

        let mut cancel_req = base_req;
        cancel_req.pack_name = "CancelledPack".to_string();
        let err = execute_modpack_export(
            None,
            &ctx.pool,
            &mods_root,
            &cancel_req,
            std::sync::Arc::new(AtomicBool::new(true)),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::Cancelled));
        assert!(!out_root.join("CancelledPack").exists());
        assert!(!out_root.join("CancelledPack.emmm-tmp").exists());
    }
}
