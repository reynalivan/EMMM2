use super::types::ExtractionEvent;
use std::time::Instant;
use tauri::ipc::Channel;

const PROGRESS_THROTTLE_MS: u128 = 250;

#[inline]
pub fn emit_throttled_progress(
    channel: &Channel<ExtractionEvent>,
    last_emit: &mut Instant,
    file_name: String,
    file_index: usize,
    total_files: usize,
) {
    let is_edge = file_index <= 1 || (total_files > 0 && file_index >= total_files);
    if is_edge || last_emit.elapsed().as_millis() >= PROGRESS_THROTTLE_MS {
        let _ = channel.send(ExtractionEvent::FileProgress {
            file_name,
            file_index,
            total_files,
        });
        *last_emit = Instant::now();
    }
}
