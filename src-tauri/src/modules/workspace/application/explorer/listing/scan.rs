use std::path::Path;

use crate::modules::workspace::domain::normalizer::{is_disabled_folder, normalize_display_name};

/// Scans each segment of `sub_path` for a `DISABLED ` prefix.
///
/// Returns the **display name** (prefix stripped) of the nearest disabled
/// ancestor segment, or `None` if the path is fully enabled.
///
/// - O(depth) — no filesystem I/O, no DB queries.
/// - Multi-level aware: returns the first (outermost) disabled segment.
///
pub fn find_disabled_ancestor(mods_path: &str, sub_path: &str) -> Option<(String, String)> {
    let base = Path::new(mods_path);
    let mut current = base.to_path_buf();

    for segment in sub_path.split(['/', '\\']) {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        current = current.join(trimmed);
        if is_disabled_folder(trimmed) {
            return Some((
                normalize_display_name(trimmed).into_owned(),
                current.to_string_lossy().to_string(),
            ));
        }
    }
    None
}
