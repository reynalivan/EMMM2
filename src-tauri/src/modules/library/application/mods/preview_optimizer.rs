use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use image::imageops::FilterType;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::is_reparse_or_symlink as is_symlink_or_reparse;
use crate::shared::errors::AppError;

pub(crate) const PROGRESS_EVENT: &str = "preview-optimizer:progress";
const MAX_CANDIDATE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(200);
const OPTIMIZED_BYTES_PER_PIXEL_HINT: f64 = 0.55;

#[derive(Default)]
pub struct PreviewOptimizerState {
    pub active: AtomicBool,
    pub cancel_flag: AtomicBool,
}

#[derive(Debug, Clone, Deserialize, Serialize, specta::Type)]
pub struct PreviewOptimizeConfig {
    pub game_id: String,
    pub max_dimension: u32,
    pub reoptimize: bool,
    pub create_backup: bool,
    pub delete_originals: bool,
    pub thread_count: u8,
}

impl PreviewOptimizeConfig {
    pub fn clamped_max_dimension(&self) -> u32 {
        self.max_dimension.clamp(256, 4096)
    }

    pub fn clamped_threads(&self) -> usize {
        self.thread_count.clamp(1, 8) as usize
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PreviewOptimizePlanDto {
    pub total_candidates: u32,
    pub skipped_optimized: u32,
    #[specta(type = f64)]
    pub total_bytes_before: u64,
    pub sample_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PreviewOptimizeSummaryDto {
    pub processed: u32,
    pub optimized: u32,
    pub skipped: u32,
    pub failed: u32,
    #[specta(type = f64)]
    pub bytes_before: u64,
    #[specta(type = f64)]
    pub bytes_after: u64,
    pub cancelled: bool,
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreviewOptimizeProgressPayload<'a> {
    pub game_id: &'a str,
    pub processed: u32,
    pub total: u32,
    pub optimized: u32,
    pub skipped: u32,
    pub failed: u32,
    pub done: bool,
    pub cancelled: bool,
}

struct CandidatePreview {
    path: PathBuf,
    bytes: u64,
    already_optimized: bool,
}

fn is_preview_filename(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    let stem_lower = stem.to_ascii_lowercase();
    let matches_name = stem_lower == "preview"
        || stem_lower.starts_with("preview_")
        || stem_lower.starts_with("minitile")
        || stem_lower.starts_with("catprev")
        || stem_lower.starts_with("catmini");
    let matches_ext = matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp"
    );
    matches_name && matches_ext
}

fn is_already_optimized_file(path: &Path, bytes: u64, max_dim: u32) -> bool {
    let is_webp = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("webp"));
    if !is_webp {
        return false;
    }
    let Ok((w, h)) = image::image_dimensions(path) else {
        return false;
    };
    if w == 0 || h == 0 || w > max_dim || h > max_dim {
        return false;
    }
    let pixel_budget = ((w as f64) * (h as f64) * OPTIMIZED_BYTES_PER_PIXEL_HINT) as u64;
    bytes <= pixel_budget.max(64 * 1024)
}

fn collect_candidates(
    mods_root: &Path,
    max_dim: u32,
    reoptimize: bool,
    unsafe_roots: &HashSet<PathBuf>,
) -> Result<Vec<CandidatePreview>, AppError> {
    let canonical_root = mods_root
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve mods root: {err}")))?;
    let mut out = Vec::new();
    let mut stack = vec![canonical_root.clone()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_symlink_or_reparse(&meta) {
                continue;
            }
            if meta.is_dir() {
                if path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'))
                {
                    continue;
                }
                if let Ok(canon) = path.canonicalize() {
                    if canon.starts_with(&canonical_root) && !unsafe_roots.contains(&canon) {
                        stack.push(canon);
                    }
                }
                continue;
            }
            if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_CANDIDATE_FILE_BYTES {
                continue;
            }
            if !is_preview_filename(&path) {
                continue;
            }
            let Ok(canon_file) = path.canonicalize() else {
                continue;
            };
            if !canon_file.starts_with(&canonical_root) {
                continue;
            }
            let bytes = meta.len();
            let already_optimized =
                !reoptimize && is_already_optimized_file(&canon_file, bytes, max_dim);
            out.push(CandidatePreview {
                path: canon_file,
                bytes,
                already_optimized,
            });
        }
    }
    Ok(out)
}

fn optimize_single_file(
    source: &Path,
    max_dim: u32,
    delete_originals: bool,
) -> Result<(u64, u64, bool), AppError> {
    let original_bytes = fs::metadata(source)?.len();
    let img = image::open(source).map_err(|err| {
        AppError::Validation(format!("Decode failed for '{}': {err}", source.display()))
    })?;
    let (w, h) = (img.width(), img.height());
    let resized = if w > max_dim || h > max_dim {
        img.resize(max_dim, max_dim, FilterType::Lanczos3)
    } else {
        img
    };
    let mut encoded = Vec::new();
    let mut cursor = Cursor::new(&mut encoded);
    resized
        .write_to(&mut cursor, image::ImageFormat::WebP)
        .map_err(|err| AppError::Io(format!("WebP encode failed: {err}")))?;

    let is_already_webp = source
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("webp"));
    let target_path = source.with_extension("webp");

    // Size-regression guard: never replace a smaller file when already at target dimensions/format.
    let new_bytes = encoded.len() as u64;
    if new_bytes >= original_bytes && w <= max_dim && h <= max_dim {
        return Ok((original_bytes, original_bytes, false));
    }

    if !is_already_webp && target_path.exists() {
        // Avoid clobbering a distinct existing .webp file with the same stem.
        return Ok((original_bytes, original_bytes, false));
    }

    atomic_write(&target_path, &encoded)?;
    if !is_already_webp && delete_originals {
        let _ = fs::remove_file(source);
    }
    Ok((original_bytes, new_bytes, true))
}

pub(crate) fn compute_preview_optimize_plan(
    mods_root: &Path,
    max_dim: u32,
    reoptimize: bool,
    unsafe_roots: &HashSet<PathBuf>,
) -> Result<PreviewOptimizePlanDto, AppError> {
    let candidates = collect_candidates(mods_root, max_dim, reoptimize, unsafe_roots)?;
    let total_candidates = candidates.len() as u32;
    let skipped_optimized = candidates.iter().filter(|c| c.already_optimized).count() as u32;
    let total_bytes_before: u64 = candidates
        .iter()
        .filter(|c| !c.already_optimized)
        .map(|c| c.bytes)
        .sum();
    let sample_paths = candidates
        .iter()
        .filter(|c| !c.already_optimized)
        .take(8)
        .map(|c| c.path.to_string_lossy().into_owned())
        .collect();
    Ok(PreviewOptimizePlanDto {
        total_candidates,
        skipped_optimized,
        total_bytes_before,
        sample_paths,
    })
}

pub(crate) async fn run_preview_optimize<F>(
    state: &PreviewOptimizerState,
    watcher_state: &WatcherState,
    mods_root: &Path,
    unsafe_roots: &HashSet<PathBuf>,
    data_dir: Option<&Path>,
    config: PreviewOptimizeConfig,
    emit_progress: F,
) -> Result<PreviewOptimizeSummaryDto, AppError>
where
    F: Fn(PreviewOptimizeProgressPayload<'_>) + Send + Sync + 'static,
{
    if state
        .active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(AppError::Validation(
            "A preview optimization job is already running".into(),
        ));
    }
    state.cancel_flag.store(false, Ordering::Release);
    let _guard = ActiveGuard(&state.active);

    if let Some(data_dir) = data_dir {
        crate::modules::system::api::backup::preview_backup::create_backup_with_unsafe_roots(
            data_dir,
            &config.game_id,
            mods_root,
            unsafe_roots,
        )?;
    }
    let max_dim = config.clamped_max_dimension();
    let reoptimize = config.reoptimize;
    let delete_originals = config.delete_originals;
    let thread_count = config.clamped_threads();
    let game_id = config.game_id.clone();

    let candidates = tokio::task::spawn_blocking({
        let mods_root = mods_root.to_path_buf();
        let unsafe_roots = unsafe_roots.clone();
        move || collect_candidates(&mods_root, max_dim, reoptimize, &unsafe_roots)
    })
    .await
    .map_err(|err| AppError::Internal(format!("Scan failed: {err}")))??;

    let total = candidates.len() as u32;
    let cancel_flag_arc = Arc::new(AtomicBool::new(false));
    let processed = Arc::new(AtomicU32::new(0));
    let optimized = Arc::new(AtomicU32::new(0));
    let skipped = Arc::new(AtomicU32::new(0));
    let failed = Arc::new(AtomicU32::new(0));
    let bytes_before = Arc::new(AtomicU64::new(0));
    let bytes_after = Arc::new(AtomicU64::new(0));
    let failures = Arc::new(Mutex::new(Vec::<String>::new()));

    let pool_rayon = rayon::ThreadPoolBuilder::new()
        .num_threads(thread_count)
        .build()
        .map_err(|err| AppError::Internal(format!("Failed to build optimizer pool: {err}")))?;

    let emit_progress = Arc::new(emit_progress);
    let suppressor = watcher_state.suppressor.clone();
    let mods_root_suppress = mods_root.to_path_buf();
    let summary = tokio::task::spawn_blocking({
        let processed = processed.clone();
        let optimized = optimized.clone();
        let skipped = skipped.clone();
        let failed = failed.clone();
        let bytes_before = bytes_before.clone();
        let bytes_after = bytes_after.clone();
        let failures = failures.clone();
        let cancel_flag = cancel_flag_arc.clone();
        let state_cancel_flag = &state.cancel_flag;
        let _ = state_cancel_flag;
        let game_id = game_id.clone();
        let emit_progress = Arc::clone(&emit_progress);
        move || {
            let candidate_parents: Vec<PathBuf> = candidates
                .iter()
                .filter_map(|c| c.path.parent().map(Path::to_path_buf))
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let _suppression_guard = if candidate_parents.is_empty() {
                None
            } else {
                Some(suppressor.suppress_paths(&candidate_parents))
            };
            let _ = &mods_root_suppress;
            let last_emit = Mutex::new(Instant::now() - PROGRESS_EMIT_INTERVAL);
            pool_rayon.install(|| {
                candidates.par_iter().for_each(|cand| {
                    if cancel_flag.load(Ordering::Acquire) {
                        return;
                    }
                    let proc_now = processed.fetch_add(1, Ordering::AcqRel) + 1;
                    if cand.already_optimized {
                        skipped.fetch_add(1, Ordering::AcqRel);
                        bytes_before.fetch_add(cand.bytes, Ordering::AcqRel);
                        bytes_after.fetch_add(cand.bytes, Ordering::AcqRel);
                    } else {
                        match optimize_single_file(&cand.path, max_dim, delete_originals) {
                            Ok((before, after, did_write)) => {
                                bytes_before.fetch_add(before, Ordering::AcqRel);
                                bytes_after.fetch_add(after, Ordering::AcqRel);
                                if did_write {
                                    optimized.fetch_add(1, Ordering::AcqRel);
                                } else {
                                    skipped.fetch_add(1, Ordering::AcqRel);
                                }
                            }
                            Err(err) => {
                                failed.fetch_add(1, Ordering::AcqRel);
                                if let Ok(mut list) = failures.lock() {
                                    if list.len() < 20 {
                                        list.push(err.to_string());
                                    }
                                }
                            }
                        }
                    }
                    if let Ok(mut last) = last_emit.lock() {
                        if last.elapsed() >= PROGRESS_EMIT_INTERVAL {
                            emit_progress(PreviewOptimizeProgressPayload {
                                game_id: &game_id,
                                processed: proc_now,
                                total,
                                optimized: optimized.load(Ordering::Acquire),
                                skipped: skipped.load(Ordering::Acquire),
                                failed: failed.load(Ordering::Acquire),
                                done: false,
                                cancelled: cancel_flag.load(Ordering::Acquire),
                            });
                            *last = Instant::now();
                        }
                    }
                });
            });
            Ok::<(), AppError>(())
        }
    });

    // Poll `state.cancel_flag` while the blocking worker runs without holding a non-'static ref inside `spawn_blocking`.
    let stop_poller = Arc::new(AtomicBool::new(false));
    let cancel_sync = cancel_flag_arc.clone();
    let poller_fut = async {
        while !stop_poller.load(Ordering::Acquire) {
            if state.cancel_flag.load(Ordering::Acquire) {
                cancel_sync.store(true, Ordering::Release);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let (summary_join, ()) = tokio::join!(
        async {
            let res = summary
                .await
                .map_err(|err| AppError::Internal(format!("Optimizer task failed: {err}")))?;
            stop_poller.store(true, Ordering::Release);
            res
        },
        poller_fut,
    );
    summary_join?;

    let cancelled = cancel_flag_arc.load(Ordering::Acquire);
    let out = PreviewOptimizeSummaryDto {
        processed: processed.load(Ordering::Acquire),
        optimized: optimized.load(Ordering::Acquire),
        skipped: skipped.load(Ordering::Acquire),
        failed: failed.load(Ordering::Acquire),
        bytes_before: bytes_before.load(Ordering::Acquire),
        bytes_after: bytes_after.load(Ordering::Acquire),
        cancelled,
        failures: failures.lock().map(|g| g.clone()).unwrap_or_default(),
    };
    emit_progress(PreviewOptimizeProgressPayload {
        game_id: &game_id,
        processed: out.processed,
        total,
        optimized: out.optimized,
        skipped: out.skipped,
        failed: out.failed,
        done: true,
        cancelled,
    });
    Ok(out)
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
    fn clamps_config_bounds() {
        let cfg = PreviewOptimizeConfig {
            game_id: "g".into(),
            max_dimension: 100,
            reoptimize: false,
            create_backup: true,
            delete_originals: false,
            thread_count: 99,
        };
        assert_eq!(cfg.clamped_max_dimension(), 256);
        assert_eq!(cfg.clamped_threads(), 8);
    }

    #[test]
    fn identifies_preview_filenames_only() {
        assert!(is_preview_filename(Path::new("preview.png")));
        assert!(is_preview_filename(Path::new("Preview_2.JPG")));
        assert!(is_preview_filename(Path::new("minitile.webp")));
        assert!(!is_preview_filename(Path::new("diffuse.dds")));
        assert!(!is_preview_filename(Path::new("texture.png")));
    }

    #[test]
    fn optimize_resizes_large_png_and_preserves_original_when_delete_false() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("preview.png");
        let img = image::RgbaImage::from_pixel(600, 400, image::Rgba([40, 120, 200, 255]));
        img.save(&src).unwrap();

        let (before, after, wrote) = optimize_single_file(&src, 300, false).unwrap();
        assert!(wrote);
        assert!(before > 0 && after > 0);
        assert!(src.exists());
        let out_path = dir.path().join("preview.webp");
        assert!(out_path.exists());
        let (w, h) = image::image_dimensions(&out_path).unwrap();
        assert_eq!(w, 300);
        assert_eq!(h, 200);
    }

    #[test]
    fn collect_candidates_skips_dot_dirs_and_respects_reoptimize() {
        let dir = tempfile::tempdir().unwrap();
        let mod_dir = dir.path().join("Char").join("Mod");
        let hidden = dir.path().join(".trash");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::create_dir_all(&hidden).unwrap();
        let webp_path = mod_dir.join("preview.webp");
        image::RgbaImage::from_pixel(128, 128, image::Rgba([10, 20, 30, 255]))
            .save(&webp_path)
            .unwrap();
        image::RgbaImage::from_pixel(128, 128, image::Rgba([10, 20, 30, 255]))
            .save(hidden.join("preview.png"))
            .unwrap();

        let skip_list = collect_candidates(dir.path(), 1280, false, &HashSet::new()).unwrap();
        assert_eq!(skip_list.len(), 1);
        assert!(skip_list[0].already_optimized);

        let reopt_list = collect_candidates(dir.path(), 1280, true, &HashSet::new()).unwrap();
        assert_eq!(reopt_list.len(), 1);
        assert!(!reopt_list[0].already_optimized);
    }
}
