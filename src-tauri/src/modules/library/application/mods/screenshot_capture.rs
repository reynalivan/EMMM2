//! Bounded, opt-in screenshot capture watch mode for importing mod preview images.
//!
//! Never modifies, moves, or deletes files inside the user's screenshot folder.
//! Stages a verified copy in app cache before emitting `preview:screenshot-captured`,
//! and imports directly from that staged file on the Rust side (no asset:// exposure
//! and no base64/JSON byte-array IPC overhead).

use crate::modules::library::application::mods::preview_image::encode_preview_webp;
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::file_utils::is_reparse_or_symlink as is_symlink_or_reparse;
use crate::platform::fs::guard::validate_mod_target_path;
use crate::shared::errors::AppError;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const IDLE_TTL: Duration = Duration::from_secs(10 * 60);
pub(crate) const STAGED_MAX_AGE: Duration = Duration::from_secs(60 * 60);
const INITIAL_STABILITY_WAIT: Duration = Duration::from_millis(300);
const RETRY_INTERVAL: Duration = Duration::from_millis(200);
const MAX_STABILITY_ATTEMPTS: usize = 5;
const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const ALLOWED_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];
const CAPTURE_CACHE_SUBDIR: &str = "screenshot-captures";

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ScreenshotCaptureStatusDto {
    pub active: bool,
    pub game_id: Option<String>,
    pub mod_path: Option<String>,
    pub watch_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotCapturedEventPayload {
    pub game_id: String,
    pub mod_path: String,
    pub staged_path: String,
    pub file_name: String,
}

struct ActiveCaptureSession {
    game_id: String,
    mod_path: String,
    watch_dir: PathBuf,
    stop_flag: Arc<AtomicBool>,
    _watcher: RecommendedWatcher,
}

impl Drop for ActiveCaptureSession {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct ScreenshotCaptureState {
    session: Mutex<Option<ActiveCaptureSession>>,
}

pub fn has_allowed_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ALLOWED_EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

pub fn has_valid_image_magic(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return true;
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return true;
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return true;
    }
    false
}

pub fn default_screenshot_dir() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(profile).join("Pictures").join("Screenshots"))
}

pub(crate) fn capture_cache_dir(app_cache_dir: &Path) -> PathBuf {
    app_cache_dir.join(CAPTURE_CACHE_SUBDIR)
}

pub(crate) fn cleanup_stale_staged_captures(cache_dir: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || is_symlink_or_reparse(&meta) {
            continue;
        }
        let is_stale = meta
            .modified()
            .ok()
            .and_then(|mtime| now.duration_since(mtime).ok())
            .is_some_and(|age| age >= max_age);
        if is_stale {
            let _ = fs::remove_file(path);
        }
    }
}

fn validate_staged_path_inside_cache(
    cache_dir: &Path,
    staged_path: &Path,
) -> Result<PathBuf, AppError> {
    let canonical_cache = cache_dir
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve capture cache dir: {err}")))?;
    let meta = fs::symlink_metadata(staged_path)
        .map_err(|err| AppError::NotFound(format!("Staged screenshot not found: {err}")))?;
    if !meta.is_file() || is_symlink_or_reparse(&meta) {
        return Err(AppError::Validation(
            "Staged screenshot must be a regular file".into(),
        ));
    }
    let canonical_staged = staged_path
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve staged screenshot: {err}")))?;
    if !canonical_staged.starts_with(&canonical_cache) {
        return Err(AppError::Validation(
            "Staged screenshot path escapes capture cache directory".into(),
        ));
    }
    Ok(canonical_staged)
}

fn validate_watch_dir(raw: Option<&str>) -> Result<PathBuf, AppError> {
    let candidate = match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => PathBuf::from(custom),
        None => default_screenshot_dir().ok_or_else(|| {
            AppError::Validation("Could not determine default Screenshots folder".into())
        })?,
    };
    if !candidate.exists() {
        fs::create_dir_all(&candidate).map_err(|err| {
            AppError::Io(format!(
                "Failed to access or create screenshot directory '{}': {err}",
                candidate.display()
            ))
        })?;
    }
    let meta = fs::symlink_metadata(&candidate)?;
    if is_symlink_or_reparse(&meta) || !meta.is_dir() {
        return Err(AppError::Validation(
            "Screenshot directory must be a regular folder (not a symlink or junction)".into(),
        ));
    }
    candidate
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve screenshot directory: {err}")))
}

fn wait_until_file_stable(path: &Path, stop_flag: &AtomicBool) -> Option<u64> {
    std::thread::sleep(INITIAL_STABILITY_WAIT);
    let mut prev_len: Option<u64> = None;
    for _ in 0..MAX_STABILITY_ATTEMPTS {
        if stop_flag.load(Ordering::Relaxed) {
            return None;
        }
        let meta = match fs::symlink_metadata(path) {
            Ok(m) if !is_symlink_or_reparse(&m) && m.is_file() => m,
            _ => {
                std::thread::sleep(RETRY_INTERVAL);
                continue;
            }
        };
        let len = meta.len();
        if len == 0 || len > MAX_IMAGE_BYTES {
            std::thread::sleep(RETRY_INTERVAL);
            continue;
        }
        if let Ok(mut file) = File::open(path) {
            let mut header = [0u8; 16];
            let read_n = file.read(&mut header).unwrap_or(0);
            if read_n >= 12 && has_valid_image_magic(&header[..read_n]) {
                if prev_len == Some(len) {
                    return Some(len);
                }
                prev_len = Some(len);
            }
        }
        std::thread::sleep(RETRY_INTERVAL);
    }
    None
}

fn stage_captured_image(cache_dir: &Path, source: &Path) -> Result<PathBuf, AppError> {
    fs::create_dir_all(cache_dir)?;

    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| ALLOWED_EXTENSIONS.contains(&e.as_str()))
        .unwrap_or_else(|| "png".to_string());
    let dest = cache_dir.join(format!("capture-{}.{ext}", uuid::Uuid::new_v4()));
    fs::copy(source, &dest)
        .map_err(|err| AppError::Io(format!("Failed to stage captured screenshot: {err}")))?;
    Ok(dest)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn start_capture_session<FStop, FCaptured>(
    app_cache_dir: &Path,
    config: &ConfigService,
    state: &ScreenshotCaptureState,
    game_id: String,
    mod_path: String,
    watch_dir: Option<String>,
    on_stopped: FStop,
    on_captured: FCaptured,
) -> Result<ScreenshotCaptureStatusDto, AppError>
where
    FStop: Fn(&'static str) + Send + 'static,
    FCaptured: Fn(ScreenshotCapturedEventPayload) + Send + 'static,
{
    let _ = validate_mod_target_path(config, &game_id, &mod_path)?;
    let cache_dir = capture_cache_dir(app_cache_dir);
    cleanup_stale_staged_captures(&cache_dir, STAGED_MAX_AGE);

    let configured_dir = config.get_settings().screenshot_capture_dir;
    let effective_dir = watch_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            configured_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let resolved_dir = validate_watch_dir(effective_dir)?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let started_at = Instant::now();

    let (tx, rx) = std::sync::mpsc::channel::<PathBuf>();
    let tx_cb = tx.clone();
    let stop_cb = Arc::clone(&stop_flag);
    let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        if stop_cb.load(Ordering::Relaxed) {
            return;
        }
        let Ok(event) = res else {
            return;
        };
        if !matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
            return;
        }
        for path in event.paths {
            if has_allowed_image_extension(&path) {
                let _ = tx_cb.send(path);
            }
        }
    })
    .map_err(|err| AppError::Io(format!("Failed to start screenshot watcher: {err}")))?;

    watcher
        .watch(&resolved_dir, RecursiveMode::NonRecursive)
        .map_err(|err| AppError::Io(format!("Failed to watch screenshot directory: {err}")))?;

    let stop_worker = Arc::clone(&stop_flag);
    let game_id_worker = game_id.clone();
    let mod_path_worker = mod_path.clone();

    std::thread::Builder::new()
        .name("emmm-screenshot-capture".to_string())
        .spawn(move || {
            let mut last_seen = std::collections::HashSet::<PathBuf>::new();
            while !stop_worker.load(Ordering::Relaxed) {
                if started_at.elapsed() >= IDLE_TTL {
                    on_stopped("timeout");
                    break;
                }
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(path) => {
                        if !last_seen.insert(path.clone()) {
                            continue;
                        }
                        if wait_until_file_stable(&path, &stop_worker).is_none() {
                            last_seen.remove(&path);
                            continue;
                        }
                        match stage_captured_image(&cache_dir, &path) {
                            Ok(staged) => {
                                let file_name = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_else(|| "screenshot.png".to_string());
                                on_captured(ScreenshotCapturedEventPayload {
                                    game_id: game_id_worker.clone(),
                                    mod_path: mod_path_worker.clone(),
                                    staged_path: staged.to_string_lossy().to_string(),
                                    file_name,
                                });
                            }
                            Err(err) => {
                                log::warn!("Screenshot staging failed: {err}");
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .map_err(|err| AppError::Internal(format!("Failed to spawn capture worker: {err}")))?;

    let status = ScreenshotCaptureStatusDto {
        active: true,
        game_id: Some(game_id.clone()),
        mod_path: Some(mod_path.clone()),
        watch_dir: Some(resolved_dir.to_string_lossy().to_string()),
    };

    if let Ok(mut guard) = state.session.lock() {
        *guard = Some(ActiveCaptureSession {
            game_id,
            mod_path,
            watch_dir: resolved_dir,
            stop_flag,
            _watcher: watcher,
        });
    }

    Ok(status)
}

/// Validate and WebP-encode a staged screenshot before moving it into a mod folder.
pub(crate) fn prepare_staged_screenshot_for_import(
    cache_dir: &Path,
    staged_path: &Path,
) -> Result<(PathBuf, Vec<u8>), AppError> {
    let validated_staged = validate_staged_path_inside_cache(cache_dir, staged_path)?;
    let prepare_result = (|| {
        let meta = fs::metadata(&validated_staged)?;
        if meta.len() == 0 || meta.len() > MAX_IMAGE_BYTES {
            return Err(AppError::Validation(
                "Captured screenshot exceeds allowed image size".into(),
            ));
        }
        let raw_bytes = fs::read(&validated_staged)?;
        if !has_valid_image_magic(&raw_bytes) {
            return Err(AppError::Validation(
                "Captured screenshot is not a supported PNG/JPEG/WebP image".into(),
            ));
        }
        encode_preview_webp(&raw_bytes)
    })();
    match prepare_result {
        Ok(encoded) => Ok((validated_staged, encoded)),
        Err(err) => {
            let _ = fs::remove_file(&validated_staged);
            Err(err)
        }
    }
}

pub(crate) fn stop_capture_session(state: &ScreenshotCaptureState) {
    if let Ok(mut guard) = state.session.lock() {
        *guard = None;
    }
}

pub(crate) fn current_capture_status(
    state: &ScreenshotCaptureState,
) -> Result<ScreenshotCaptureStatusDto, AppError> {
    let guard = state
        .session
        .lock()
        .map_err(|_| AppError::Internal("Screenshot capture state poisoned".into()))?;
    match guard.as_ref() {
        Some(active) => Ok(ScreenshotCaptureStatusDto {
            active: true,
            game_id: Some(active.game_id.clone()),
            mod_path: Some(active.mod_path.clone()),
            watch_dir: Some(active.watch_dir.to_string_lossy().to_string()),
        }),
        None => Ok(ScreenshotCaptureStatusDto {
            active: false,
            game_id: None,
            mod_path: None,
            watch_dir: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_image_extensions_case_insensitively() {
        assert!(has_allowed_image_extension(Path::new("shot.PNG")));
        assert!(has_allowed_image_extension(Path::new("shot.jpeg")));
        assert!(has_allowed_image_extension(Path::new("shot.webp")));
        assert!(!has_allowed_image_extension(Path::new("notes.txt")));
        assert!(!has_allowed_image_extension(Path::new("evil.exe")));
    }

    #[test]
    fn validates_png_jpeg_webp_magic_bytes() {
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0, 0, 0, 0, 0];
        let webp = *b"RIFF\x00\x00\x00\x00WEBP";
        let txt = *b"hello world!";
        assert!(has_valid_image_magic(&png));
        assert!(has_valid_image_magic(&jpg));
        assert!(has_valid_image_magic(&webp));
        assert!(!has_valid_image_magic(&txt));
        assert!(!has_valid_image_magic(b"short"));
    }

    #[test]
    fn validate_staged_path_rejects_outside_files() {
        let cache = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let inside_file = cache.path().join("cap.png");
        let outside_file = outside.path().join("secret.png");
        fs::write(&inside_file, b"ok").unwrap();
        fs::write(&outside_file, b"no").unwrap();
        assert!(validate_staged_path_inside_cache(cache.path(), &inside_file).is_ok());
        assert!(validate_staged_path_inside_cache(cache.path(), &outside_file).is_err());
    }

    #[test]
    fn cleanup_stale_removes_only_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let fresh = dir.path().join("fresh.png");
        let stale = dir.path().join("stale.png");
        fs::write(&fresh, b"a").unwrap();
        fs::write(&stale, b"b").unwrap();
        let old_time = SystemTime::now() - Duration::from_secs(7200);
        filetime::set_file_mtime(&stale, filetime::FileTime::from_system_time(old_time)).unwrap();
        cleanup_stale_staged_captures(dir.path(), STAGED_MAX_AGE);
        assert!(fresh.exists());
        assert!(!stale.exists());
    }

    #[test]
    fn wait_until_file_stable_accepts_stable_png_and_rejects_text() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);

        let png_path = dir.path().join("cap.png");
        fs::write(
            &png_path,
            [
                0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 1,
            ],
        )
        .unwrap();
        assert_eq!(wait_until_file_stable(&png_path, &stop), Some(13));

        let bad_path = dir.path().join("fake.png");
        fs::write(&bad_path, b"not actually a png file").unwrap();
        assert_eq!(wait_until_file_stable(&bad_path, &stop), None);
    }
}
