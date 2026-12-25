use crate::shared::errors::BrowserError;
use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use tokio::task::JoinSet;

pub(super) const MULTICONN_MIN_BYTES: u64 = 5 * 1024 * 1024;
pub(super) const MULTICONN_MAX_SEGMENTS: usize = 4;
const SEGMENT_WRITE_BUFFER: usize = 256 * 1024;
const MERGE_BUFFER_BYTES: usize = 1 << 20;
const PROGRESS_EMIT_INTERVAL_MS: u128 = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SegmentRange {
    pub(super) index: usize,
    pub(super) start: u64,
    pub(super) end: u64,
}

impl SegmentRange {
    pub(super) fn expected_len(self) -> u64 {
        self.end - self.start + 1
    }
}

pub(super) enum SegmentedOutcome {
    Completed(u64),
    Canceled,
    Paused(u64),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SegmentStateSidecar {
    total_size: u64,
    validator: Option<String>,
    segment_count: usize,
}

fn segment_state_path(part_path: &Path) -> PathBuf {
    let mut os = part_path.as_os_str().to_os_string();
    os.push(".seg.state.json");
    PathBuf::from(os)
}

pub(super) fn has_resumable_state(
    part_path: &Path,
    total_size: u64,
    validator: Option<&str>,
) -> bool {
    let Some(expected_validator) = validator else {
        return false;
    };
    let Ok(raw) = fs::read_to_string(segment_state_path(part_path)) else {
        return false;
    };
    let Ok(state) = serde_json::from_str::<SegmentStateSidecar>(&raw) else {
        return false;
    };
    state.total_size == total_size
        && state.segment_count == MULTICONN_MAX_SEGMENTS
        && state.validator.as_deref() == Some(expected_validator)
}

pub(super) fn parse_exact_content_range(header_val: &str) -> Option<(u64, u64, u64)> {
    let rest = header_val.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    if total_part.trim() == "*" || range_part.trim() == "*" {
        return None;
    }
    let (start_s, end_s) = range_part.trim().split_once('-')?;
    let start = start_s.trim().parse::<u64>().ok()?;
    let end = end_s.trim().parse::<u64>().ok()?;
    let total = total_part.trim().parse::<u64>().ok()?;
    if start > end || total == 0 || end >= total {
        return None;
    }
    Some((start, end, total))
}

pub(super) fn plan_segments(total_bytes: u64, max_segments: usize) -> Vec<SegmentRange> {
    if total_bytes == 0 || max_segments <= 1 || total_bytes < max_segments as u64 {
        return Vec::new();
    }
    let count = max_segments.max(1) as u64;
    let base = total_bytes / count;
    let mut segments = Vec::with_capacity(max_segments);
    let mut start = 0u64;
    for index in 0..max_segments {
        let end = if index + 1 == max_segments {
            total_bytes - 1
        } else {
            start + base - 1
        };
        segments.push(SegmentRange { index, start, end });
        start = end + 1;
    }
    segments
}

fn segment_temp_path(part_path: &Path, index: usize) -> PathBuf {
    let mut os = part_path.as_os_str().to_os_string();
    os.push(format!(".seg.{index}"));
    PathBuf::from(os)
}

pub(super) fn cleanup_segment_files(part_path: &Path, count: usize) {
    for index in 0..count {
        let _ = fs::remove_file(segment_temp_path(part_path, index));
    }
    let _ = fs::remove_file(segment_state_path(part_path));
}

pub(super) fn merge_segments_verified(
    part_path: &Path,
    segments: &[SegmentRange],
    expected_total: u64,
) -> Result<u64, BrowserError> {
    let out_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(part_path)
        .map_err(|err| BrowserError::Download(format!("failed to open merged part file: {err}")))?;
    let mut writer = BufWriter::with_capacity(MERGE_BUFFER_BYTES, out_file);
    let mut buf = vec![0u8; MERGE_BUFFER_BYTES];
    let mut written_total = 0u64;

    for seg in segments {
        let seg_path = segment_temp_path(part_path, seg.index);
        let seg_len = fs::metadata(&seg_path)
            .map_err(|err| BrowserError::Download(format!("missing segment {}: {err}", seg.index)))?
            .len();
        if seg_len != seg.expected_len() {
            return Err(BrowserError::Download(format!(
                "segment {} size mismatch: expected {}, got {seg_len}",
                seg.index,
                seg.expected_len()
            )));
        }

        let mut reader = File::open(&seg_path).map_err(|err| {
            BrowserError::Download(format!("failed to read segment {}: {err}", seg.index))
        })?;
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|err| BrowserError::Download(format!("segment read failed: {err}")))?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n]).map_err(|err| {
                BrowserError::Download(format!("segment merge write failed: {err}"))
            })?;
            written_total += n as u64;
        }
    }

    writer
        .flush()
        .map_err(|err| BrowserError::Download(format!("failed to flush merged download: {err}")))?;
    drop(writer);

    if written_total != expected_total {
        return Err(BrowserError::Download(format!(
            "merged download size mismatch: expected {expected_total}, got {written_total}"
        )));
    }

    Ok(written_total)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn download_segmented_to_part(
    client: &Client,
    url: &str,
    part_path: &Path,
    total_size: u64,
    validator: Option<String>,
    is_gamebanana_provenance: bool,
    cancel_flag: &Arc<AtomicBool>,
    pause_flag: &Arc<AtomicBool>,
    app: &AppHandle,
    db: &sqlx::SqlitePool,
    download_id: &str,
) -> Result<SegmentedOutcome, BrowserError> {
    let segments = plan_segments(total_size, MULTICONN_MAX_SEGMENTS);
    if segments.is_empty() {
        return Err(BrowserError::Download(
            "download is not eligible for segmented transfer".to_string(),
        ));
    }

    let can_resume_segments = has_resumable_state(part_path, total_size, validator.as_deref());
    if !can_resume_segments {
        cleanup_segment_files(part_path, segments.len());
        if validator.is_some() {
            let sidecar = SegmentStateSidecar {
                total_size,
                validator: validator.clone(),
                segment_count: segments.len(),
            };
            match serde_json::to_string(&sidecar) {
                Ok(json) => {
                    let state_path = segment_state_path(part_path);
                    if let Err(err) = fs::write(&state_path, json) {
                        log::warn!(
                            "Failed to write segment state sidecar '{}': {err}",
                            state_path.display()
                        );
                    }
                }
                Err(err) => {
                    log::warn!(
                        "Failed to serialize segment state sidecar for '{}': {err}",
                        part_path.display()
                    );
                }
            }
        }
    }

    let mut initial_downloaded: u64 = 0;
    let mut segment_offsets = Vec::with_capacity(segments.len());
    for seg in &segments {
        let seg_path = segment_temp_path(part_path, seg.index);
        let existing = if can_resume_segments {
            let len = fs::metadata(&seg_path).map(|m| m.len()).unwrap_or(0);
            if len > seg.expected_len() {
                let _ = fs::remove_file(&seg_path);
                0
            } else {
                len
            }
        } else {
            0
        };
        initial_downloaded = initial_downloaded.saturating_add(existing);
        segment_offsets.push((*seg, existing));
    }

    let downloaded = Arc::new(AtomicU64::new(initial_downloaded));
    let disk_written = Arc::new(AtomicU64::new(initial_downloaded));
    let last_emit = Arc::new(std::sync::Mutex::new(Instant::now()));
    let last_db_emit = Arc::new(std::sync::Mutex::new(Instant::now()));
    let mut join_set = JoinSet::new();

    for (seg, existing) in segment_offsets {
        if existing == seg.expected_len() {
            continue;
        }
        let range_start = seg.start + existing;
        let client = client.clone();
        let url = url.to_string();
        let seg_path = segment_temp_path(part_path, seg.index);
        let validator = validator.clone();
        let cancel_flag = Arc::clone(cancel_flag);
        let pause_flag = Arc::clone(pause_flag);
        let downloaded = Arc::clone(&downloaded);
        let disk_written = Arc::clone(&disk_written);
        let last_emit = Arc::clone(&last_emit);
        let last_db_emit = Arc::clone(&last_db_emit);
        let app = app.clone();
        let db = db.clone();
        let download_id = download_id.to_string();

        join_set.spawn(async move {
            let mut headers = vec![(
                reqwest::header::RANGE,
                format!("bytes={range_start}-{}", seg.end),
            )];
            if let Some(val) = validator {
                headers.push((reqwest::header::IF_RANGE, val));
            }
            let res = super::send_with_validated_redirects(
                &client,
                &url,
                &headers,
                is_gamebanana_provenance,
            )
            .await?;
            if res.status() != StatusCode::PARTIAL_CONTENT {
                return Err(BrowserError::Download(format!(
                    "server ignored range header for segment {} (HTTP {})",
                    seg.index,
                    res.status()
                )));
            }
            let content_range = res
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_exact_content_range);
            if content_range != Some((range_start, seg.end, total_size)) {
                return Err(BrowserError::Download(format!(
                    "segment {} returned mismatched Content-Range: {:?}",
                    seg.index, content_range
                )));
            }
            if super::has_unexpected_content_encoding(res.headers()) {
                return Err(BrowserError::Download(
                    "download.unexpected_encoding".to_string(),
                ));
            }

            let raw_file = if existing > 0 {
                OpenOptions::new().create(true).append(true).open(&seg_path)
            } else {
                OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(&seg_path)
            }
            .map_err(|err| {
                BrowserError::Download(format!("failed to create segment file: {err}"))
            })?;
            let mut writer = BufWriter::with_capacity(SEGMENT_WRITE_BUFFER, raw_file);
            let mut stream = res.bytes_stream();
            let mut seg_written = existing;

            while let Some(chunk_res) = stream.next().await {
                if cancel_flag.load(Ordering::Relaxed) || pause_flag.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                let chunk = chunk_res.map_err(|err| {
                    BrowserError::Download(format!("segment stream failed: {err}"))
                })?;
                if !super::BANDWIDTH_LIMITER
                    .acquire(chunk.len() as u64, &cancel_flag, &pause_flag)
                    .await
                {
                    return Ok(false);
                }
                writer.write_all(&chunk).map_err(|err| {
                    BrowserError::Download(format!("segment write failed: {err}"))
                })?;
                seg_written += chunk.len() as u64;
                let disk_now = disk_written.fetch_add(chunk.len() as u64, Ordering::Relaxed)
                    + chunk.len() as u64;
                if seg_written > seg.expected_len() {
                    return Err(BrowserError::Download(format!(
                        "segment {} overflowed expected length",
                        seg.index
                    )));
                }
                let total_now = downloaded.fetch_add(chunk.len() as u64, Ordering::Relaxed)
                    + chunk.len() as u64;
                if let Ok(mut guard) = last_emit.try_lock() {
                    if guard.elapsed().as_millis() >= PROGRESS_EMIT_INTERVAL_MS {
                        let _ = app.emit(
                            "browser:download-progress",
                            serde_json::json!({
                                "id": download_id,
                                "bytes_received": total_now as i64,
                                "bytes_total": total_size as i64,
                                "disk_bytes_written": disk_now as i64,
                            }),
                        );
                        *guard = Instant::now();
                    }
                }
                let should_db_update = last_db_emit
                    .try_lock()
                    .map(|mut guard| {
                        if guard.elapsed().as_millis() >= 1000 {
                            *guard = Instant::now();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if should_db_update {
                    let _ = super::download_service::update_native_status(
                        &db,
                        &download_id,
                        "in_progress",
                        Some(total_now as i64),
                        Some(total_size as i64),
                        None,
                        None,
                        true,
                    )
                    .await;
                }
            }

            writer
                .flush()
                .map_err(|err| BrowserError::Download(format!("segment flush failed: {err}")))?;
            if seg_written != seg.expected_len() {
                return Err(BrowserError::Download(format!(
                    "segment {} ended early: expected {}, got {seg_written}",
                    seg.index,
                    seg.expected_len()
                )));
            }
            Ok(true)
        });
    }

    let mut aborted = false;
    while let Some(res) = join_set.join_next().await {
        match res {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => {
                aborted = true;
                join_set.abort_all();
                break;
            }
            Ok(Err(err)) => {
                join_set.abort_all();
                while join_set.join_next().await.is_some() {}
                cleanup_segment_files(part_path, segments.len());
                return Err(err);
            }
            Err(join_err) => {
                join_set.abort_all();
                while join_set.join_next().await.is_some() {}
                cleanup_segment_files(part_path, segments.len());
                return Err(BrowserError::Download(format!(
                    "segment worker panicked: {join_err}"
                )));
            }
        }
    }

    if aborted || cancel_flag.load(Ordering::Relaxed) || pause_flag.load(Ordering::Relaxed) {
        while join_set.join_next().await.is_some() {}
        if cancel_flag.load(Ordering::Relaxed) {
            cleanup_segment_files(part_path, segments.len());
            return Ok(SegmentedOutcome::Canceled);
        }
        // Preserve segment files and sidecar only when a strong validator lets resume verify integrity.
        if validator.is_some() {
            return Ok(SegmentedOutcome::Paused(downloaded.load(Ordering::Relaxed)));
        }
        cleanup_segment_files(part_path, segments.len());
        return Ok(SegmentedOutcome::Paused(0));
    }

    let merged_path = part_path.to_path_buf();
    let merge_segments = segments.clone();
    let merge_result = tokio::task::spawn_blocking(move || {
        merge_segments_verified(&merged_path, &merge_segments, total_size)
    })
    .await
    .map_err(|err| BrowserError::Download(format!("segment merge task failed: {err}")))?;

    cleanup_segment_files(part_path, segments.len());

    match merge_result {
        Ok(written) => Ok(SegmentedOutcome::Completed(written)),
        Err(err) => {
            let _ = fs::remove_file(part_path);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_exact_content_range_validates_strictly() {
        assert_eq!(
            parse_exact_content_range("bytes 0-99/400"),
            Some((0, 99, 400))
        );
        assert_eq!(
            parse_exact_content_range("bytes 100-399/400"),
            Some((100, 399, 400))
        );
        assert_eq!(parse_exact_content_range("bytes */400"), None);
        assert_eq!(parse_exact_content_range("bytes 0-99/*"), None);
        assert_eq!(parse_exact_content_range("bytes 99-50/400"), None);
        assert_eq!(parse_exact_content_range("bytes 0-400/400"), None);
        assert_eq!(parse_exact_content_range("items 0-99/400"), None);
    }

    #[test]
    fn plan_segments_splits_odd_sizes_cleanly() {
        let segs = plan_segments(10_003, 4);
        assert_eq!(segs.len(), 4);
        assert_eq!(segs[0].start, 0);
        assert_eq!(segs[3].end, 10_002);
        let total: u64 = segs.iter().map(|s| s.expected_len()).sum();
        assert_eq!(total, 10_003);
    }

    #[test]
    fn plan_segments_rejects_tiny_or_single() {
        assert!(plan_segments(0, 4).is_empty());
        assert!(plan_segments(3, 4).is_empty());
        assert!(plan_segments(10_000, 1).is_empty());
    }

    #[test]
    fn merge_segments_verified_merges_and_rejects_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let part_path = dir.path().join("archive.part");
        let segs = plan_segments(10, 2);
        fs::write(segment_temp_path(&part_path, 0), b"hello").unwrap();
        fs::write(segment_temp_path(&part_path, 1), b"world").unwrap();

        let written = merge_segments_verified(&part_path, &segs, 10).unwrap();
        assert_eq!(written, 10);
        assert_eq!(fs::read(&part_path).unwrap(), b"helloworld");

        // Truncate segment 1 to confirm mismatch rejection
        fs::write(segment_temp_path(&part_path, 1), b"wor").unwrap();
        assert!(merge_segments_verified(&part_path, &segs, 10).is_err());
    }
}
