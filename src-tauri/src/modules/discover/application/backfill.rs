use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use tauri::{AppHandle, Emitter, Manager};

use crate::modules::discover::application::client;
use crate::modules::discover::application::thumbnail::{
    read_response_bytes_capped, send_gamebanana_get_pinned_with_validator,
};
use crate::modules::discover::domain::validate_gamebanana_image_url;
use crate::modules::library::api::mods::preview_ops::save_encoded_mod_preview_image_inner;
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::file_utils::is_reparse_or_symlink as is_symlink_or_reparse;
use crate::shared::errors::AppError;

const BACKFILL_PROGRESS_EVENT: &str = "discover:backfill-progress";
const MAX_PREVIEW_BYTES: usize = 8 * 1024 * 1024;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct DiscoverBackfillState {
    pub active: AtomicBool,
    pub cancel_flag: AtomicBool,
}

#[derive(Debug, Clone, Deserialize, Serialize, specta::Type)]
pub struct DiscoverBackfillRequest {
    pub game_id: String,
    pub fetch_metadata: bool,
    pub fetch_previews: bool,
    pub overwrite_existing: bool,
    pub max_previews_per_mod: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverBackfillSummaryDto {
    pub processed: u32,
    pub total: u32,
    pub previews_added: u32,
    pub metadata_updated: u32,
    pub skipped: u32,
    pub failed: u32,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackfillProgressPayload<'a> {
    game_id: &'a str,
    processed: u32,
    total: u32,
    previews_added: u32,
    metadata_updated: u32,
    skipped: u32,
    failed: u32,
    done: bool,
    cancelled: bool,
}

struct LinkedModCandidate {
    folder_path: PathBuf,
    object_name: String,
    gb_item_id: u64,
    is_safe: bool,
}

pub fn clamp_max_previews(raw: u8) -> usize {
    raw.clamp(1, 5) as usize
}

fn validate_mod_dir_inside_root(mods_root: &Path, mod_dir: &Path) -> Result<PathBuf, AppError> {
    let canonical_root = mods_root
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve mods root: {err}")))?;
    let meta = std::fs::symlink_metadata(mod_dir)
        .map_err(|err| AppError::NotFound(format!("Mod folder missing: {err}")))?;
    if !meta.is_dir() || is_symlink_or_reparse(&meta) {
        return Err(AppError::Validation(
            "Mod folder must be a regular directory (not a symlink/junction)".into(),
        ));
    }
    let canonical_mod = mod_dir
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve mod folder: {err}")))?;
    if !canonical_mod.starts_with(&canonical_root) {
        return Err(AppError::Security(
            "Mod folder escapes configured game mods root".into(),
        ));
    }
    Ok(canonical_mod)
}

fn has_existing_preview(mod_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(mod_dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            return false;
        };
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            return false;
        };
        let stem_lower = stem.to_ascii_lowercase();
        let is_preview_name = stem_lower == "preview" || stem_lower.starts_with("preview_");
        let is_image = matches!(
            ext.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif"
        );
        is_preview_name && is_image && path.is_file()
    })
}

fn detect_valid_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
}

fn encode_preview_to_webp(bytes: &[u8]) -> Result<Vec<u8>, AppError> {
    if !detect_valid_image(bytes) {
        return Err(AppError::Validation(
            "Downloaded payload is not a valid image".into(),
        ));
    }
    let img = image::load_from_memory(bytes)
        .map_err(|err| AppError::Validation(format!("Failed to decode preview image: {err}")))?;
    let mut out = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut out);
    img.write_to(&mut cursor, image::ImageFormat::WebP)
        .map_err(|err| AppError::Io(format!("Failed to encode WebP preview: {err}")))?;
    Ok(out)
}

async fn load_linked_candidates(
    db: &SqlitePool,
    game_id: &str,
    mods_root: &Path,
    safe_mode_active: bool,
) -> Result<Vec<LinkedModCandidate>, AppError> {
    let link_rows = sqlx::query(
        "SELECT mod_path_key, gb_item_id FROM mod_gb_links WHERE game_id = ? AND source != 'unlinked' AND gb_item_id > 0",
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;
    let mut link_map: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    for row in link_rows {
        let key: String = row.try_get("mod_path_key")?;
        let item_id: i64 = row.try_get("gb_item_id")?;
        if item_id > 0 {
            link_map.insert(key, item_id as u64);
        }
    }
    if link_map.is_empty() {
        return Ok(Vec::new());
    }

    let rows = sqlx::query(
        r#"
        SELECT m.id, m.folder_path, COALESCE(m.is_safe, 1) AS is_safe, COALESCE(o.name, '') AS object_name
        FROM mods m
        LEFT JOIN objects o ON o.id = m.object_id
        WHERE m.game_id = ?
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let mut seen = std::collections::HashSet::new();
    let mut candidates = Vec::new();
    for row in rows {
        let mod_id: String = row.try_get("id")?;
        if !seen.insert(mod_id.clone()) {
            continue;
        }
        let folder_path_str: String = row.try_get("folder_path")?;
        let key =
            crate::modules::discover::adapters::sqlite::mod_update_checks::normalize_mod_match_key(
                &folder_path_str,
                Some(mods_root),
            );
        let Some(&gb_item_id) = link_map.get(&key) else {
            continue;
        };
        let is_safe: i64 = row.try_get("is_safe").unwrap_or(1);
        if safe_mode_active && is_safe == 0 {
            continue;
        }
        let object_name: String = row.try_get("object_name").unwrap_or_default();
        candidates.push(LinkedModCandidate {
            folder_path: PathBuf::from(folder_path_str),
            object_name,
            gb_item_id,
            is_safe: is_safe != 0,
        });
    }
    Ok(candidates)
}

pub fn cancel_backfill(state: &DiscoverBackfillState) {
    state.cancel_flag.store(true, Ordering::Release);
}

pub async fn run_backfill(
    app: &AppHandle,
    db: &SqlitePool,
    request: DiscoverBackfillRequest,
) -> Result<DiscoverBackfillSummaryDto, AppError> {
    let state = app.state::<DiscoverBackfillState>();
    if state
        .active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(AppError::Validation(
            "A preview backfill operation is already running".into(),
        ));
    }
    state.cancel_flag.store(false, Ordering::Release);
    let _reset = ActiveGuard(&state.active);

    let mods_root = app
        .try_state::<ConfigService>()
        .and_then(|cfg| cfg.mods_root_for(&request.game_id))
        .ok_or_else(|| {
            AppError::NotFound(format!("Configured mods root for '{}'", request.game_id))
        })?;
    let safe_mode_active = app.try_state::<ConfigService>().is_some_and(|cfg| {
        cfg.get_settings()
            .safety
            .runtime_safe_mode_for(&request.game_id)
    });

    let candidates =
        load_linked_candidates(db, &request.game_id, &mods_root, safe_mode_active).await?;
    let total = candidates.len() as u32;
    let max_previews = clamp_max_previews(request.max_previews_per_mod);

    let watcher_state = app.state::<WatcherState>();
    let coordinator = app.state::<MutationCoordinator>();
    let mut processed = 0u32;
    let mut previews_added = 0u32;
    let mut metadata_updated = 0u32;
    let mut skipped = 0u32;
    let mut failed = 0u32;
    let mut cancelled = false;
    let mut last_emit = Instant::now() - PROGRESS_EMIT_INTERVAL;

    for candidate in candidates {
        if state.cancel_flag.load(Ordering::Acquire) {
            cancelled = true;
            break;
        }
        processed = processed.saturating_add(1);

        let Ok(validated_mod_dir) =
            validate_mod_dir_inside_root(&mods_root, &candidate.folder_path)
        else {
            skipped = skipped.saturating_add(1);
            continue;
        };

        let need_previews = request.fetch_previews
            && (request.overwrite_existing || !has_existing_preview(&validated_mod_dir));
        if !need_previews && !request.fetch_metadata {
            skipped = skipped.saturating_add(1);
            continue;
        }

        let detail = match client::get_mod_detail(candidate.gb_item_id).await {
            Ok(d) => d,
            Err(_) => {
                failed = failed.saturating_add(1);
                continue;
            }
        };
        if safe_mode_active && (detail.is_nsfw || !candidate.is_safe) {
            skipped = skipped.saturating_add(1);
            continue;
        }

        let mut meta_saved = false;
        if request.fetch_metadata {
            let author = detail.author_name.trim().to_string();
            let description = detail.description_lines.join("\n").trim().to_string();
            let version = detail.version.clone().unwrap_or_default();
            let overwrite = request.overwrite_existing;
            let mod_root_copy = validated_mod_dir.clone();
            let info_path = validated_mod_dir.join("info.json");
            let _lock = coordinator
                .acquire_exempt(MutationExemption::LibraryMetadata)
                .await?;
            let session = watcher_state.current_session_for_root(&mods_root);
            let suppressor = watcher_state.suppressor.clone();
            let meta_res = tokio::task::spawn_blocking(move || {
                let _guard = suppressor.suppress_paths([&mod_root_copy]);
                use crate::modules::library::api::mods::info_json::{
                    create_default_info_json, read_info_json, write_info_json,
                };
                let mut info = read_info_json(&mod_root_copy)
                    .ok()
                    .flatten()
                    .or_else(|| create_default_info_json(&mod_root_copy).ok())
                    .ok_or_else(|| AppError::Io("Could not initialize info.json".into()))?;
                let mut changed = false;
                if !author.is_empty()
                    && (overwrite || info.author.trim().is_empty() || info.author == "Unknown")
                {
                    info.author = author;
                    changed = true;
                }
                if !description.is_empty() && (overwrite || info.description.trim().is_empty()) {
                    info.description = description;
                    changed = true;
                }
                if !version.trim().is_empty()
                    && (overwrite || info.version.trim().is_empty() || info.version == "1.0")
                {
                    info.version = version;
                    changed = true;
                }
                if changed {
                    write_info_json(&mod_root_copy, &info)
                        .map_err(|e| AppError::Io(format!("Failed to write info.json: {e}")))?;
                    if let Some(session) = session.as_ref() {
                        suppressor.commit_scoped_echoes(session, [&info_path]);
                    }
                }
                Ok::<bool, AppError>(changed)
            })
            .await
            .unwrap_or_else(|e| Err(AppError::Internal(e.to_string())));
            if matches!(meta_res, Ok(true)) {
                metadata_updated = metadata_updated.saturating_add(1);
                meta_saved = true;
            }
        }

        if need_previews {
            let mut urls: Vec<String> = Vec::new();
            if let Some(thumb) = detail.thumbnail_url.clone() {
                urls.push(thumb);
            }
            for img in detail.images {
                if urls.len() >= max_previews {
                    break;
                }
                if !urls.contains(&img) {
                    urls.push(img);
                }
            }
            urls.truncate(max_previews);

            let mut saved_any = false;
            for raw_url in urls {
                if state.cancel_flag.load(Ordering::Acquire) {
                    cancelled = true;
                    break;
                }
                let Ok(resp) = send_gamebanana_get_pinned_with_validator(
                    &raw_url,
                    3,
                    Duration::from_secs(12),
                    concat!("EMMM/", env!("CARGO_PKG_VERSION")),
                    validate_gamebanana_image_url,
                )
                .await
                else {
                    continue;
                };
                if !resp.status().is_success() {
                    continue;
                }
                let Ok(bytes) = read_response_bytes_capped(resp, MAX_PREVIEW_BYTES).await else {
                    continue;
                };
                if bytes.is_empty() {
                    continue;
                }
                let Ok(encoded_webp) =
                    tokio::task::spawn_blocking(move || encode_preview_to_webp(&bytes))
                        .await
                        .unwrap_or_else(|e| Err(AppError::Internal(e.to_string())))
                else {
                    continue;
                };
                let mod_root_copy = validated_mod_dir.clone();
                let obj_name = candidate.object_name.clone();
                let _lock = coordinator
                    .acquire_exempt(MutationExemption::LibraryMetadata)
                    .await?;
                let session = watcher_state.current_session_for_root(&mods_root);
                let suppressor = watcher_state.suppressor.clone();
                let save_res = tokio::task::spawn_blocking(move || {
                    if !mod_root_copy.is_dir() {
                        return Err(AppError::NotFound(format!(
                            "Mod folder changed or was removed during download: {}",
                            mod_root_copy.display()
                        )));
                    }
                    let _guard = suppressor.suppress_paths([&mod_root_copy]);
                    let saved_path = save_encoded_mod_preview_image_inner(
                        &mod_root_copy,
                        &obj_name,
                        &encoded_webp,
                    )?;
                    if let Some(session) = session.as_ref() {
                        suppressor.commit_scoped_echoes(session, [&saved_path]);
                    }
                    Ok::<String, AppError>(saved_path)
                })
                .await
                .unwrap_or_else(|e| Err(AppError::Internal(e.to_string())));
                if save_res.is_ok() {
                    previews_added = previews_added.saturating_add(1);
                    saved_any = true;
                }
            }
            if !saved_any && !meta_saved && !cancelled {
                failed = failed.saturating_add(1);
            }
        }

        if cancelled {
            break;
        }
        if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
            let _ = app.emit(
                BACKFILL_PROGRESS_EVENT,
                BackfillProgressPayload {
                    game_id: &request.game_id,
                    processed,
                    total,
                    previews_added,
                    metadata_updated,
                    skipped,
                    failed,
                    done: false,
                    cancelled: false,
                },
            );
            last_emit = Instant::now();
        }
    }

    let _ = app.emit(
        BACKFILL_PROGRESS_EVENT,
        BackfillProgressPayload {
            game_id: &request.game_id,
            processed,
            total,
            previews_added,
            metadata_updated,
            skipped,
            failed,
            done: true,
            cancelled,
        },
    );

    Ok(DiscoverBackfillSummaryDto {
        processed,
        total,
        previews_added,
        metadata_updated,
        skipped,
        failed,
        cancelled,
    })
}

struct ActiveGuard<'a>(&'a AtomicBool);
impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_max_previews_between_1_and_5() {
        assert_eq!(clamp_max_previews(0), 1);
        assert_eq!(clamp_max_previews(3), 3);
        assert_eq!(clamp_max_previews(99), 5);
    }

    #[test]
    fn rejects_invalid_image_magic_bytes() {
        assert!(!detect_valid_image(b"<html>not an image</html>"));
        assert!(detect_valid_image(&[
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A
        ]));
        assert!(detect_valid_image(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(detect_valid_image(b"RIFF\x00\x00\x00\x00WEBP"));
    }

    #[test]
    fn detects_existing_preview_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_existing_preview(dir.path()));
        std::fs::write(dir.path().join("Preview_1.WEBP"), b"data").unwrap();
        assert!(has_existing_preview(dir.path()));
    }

    #[test]
    fn rejects_mod_dir_outside_root() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        assert!(validate_mod_dir_inside_root(root.path(), outside.path()).is_err());
    }
}
