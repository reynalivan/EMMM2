//! Bounded LCS line-level diff between a live INI file and an existing `.bak` / `.bak.N` backup.
//! Reuses `ini::write::{backup_path_for, numbered_backup_path}` and `ini::encoding`.

use std::fs;
use std::path::Path;

use crate::modules::history::domain::{IniBackupDiff, IniDiffLine};
use crate::modules::library::api::ini::encoding::{decode_ini_source, source_fingerprint};
use crate::modules::library::api::ini::write::{backup_path_for, numbered_backup_path};
use crate::shared::errors::AppError;

const MAX_GENERATIONS: usize = 3;
const MAX_DIFF_ROWS: usize = 400;
const MAX_LCS_CELLS: usize = 250_000;

pub fn diff_ini_backup_file(
    ini_path: &Path,
    file_name: &str,
    generation: usize,
) -> Result<IniBackupDiff, AppError> {
    if generation > MAX_GENERATIONS {
        return Err(AppError::Validation(format!(
            "Unsupported INI backup generation: {generation}"
        )));
    }
    let backup_path = if generation == 0 {
        backup_path_for(ini_path)?
    } else {
        numbered_backup_path(ini_path, generation)?
    };
    let meta = fs::symlink_metadata(&backup_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound(format!("INI backup not found: {}", backup_path.display()))
        } else {
            AppError::Io(error.to_string())
        }
    })?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(AppError::Validation(
            "INI backup must be a regular non-symlink file".to_string(),
        ));
    }

    let live_bytes = fs::read(ini_path)?;
    let backup_bytes = fs::read(&backup_path)?;
    let live_hash = source_fingerprint(&live_bytes);
    let backup_hash = source_fingerprint(&backup_bytes);

    let live_text = decode_ini_source(&live_bytes).text;
    let backup_text = decode_ini_source(&backup_bytes).text;
    let live_lines: Vec<&str> = live_text.lines().collect();
    let backup_lines: Vec<&str> = backup_text.lines().collect();

    let (lines, truncated) = build_bounded_line_diff(&live_lines, &backup_lines, MAX_DIFF_ROWS);
    let backup_name = backup_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("{file_name}.bak"));

    Ok(IniBackupDiff {
        file_name: file_name.to_string(),
        backup_name,
        generation: generation as u32,
        live_hash,
        backup_hash,
        truncated,
        lines,
    })
}

fn push_bounded(out: &mut Vec<IniDiffLine>, max_rows: usize, line: IniDiffLine) -> bool {
    if out.len() >= max_rows {
        return false;
    }
    out.push(line);
    true
}

/// Computes a real LCS diff after trimming common prefix and suffix.
/// Falls back to a linear positional diff only if the middle window exceeds `MAX_LCS_CELLS`.
fn build_bounded_line_diff(
    live_lines: &[&str],
    backup_lines: &[&str],
    max_rows: usize,
) -> (Vec<IniDiffLine>, bool) {
    let mut prefix = 0usize;
    while prefix < live_lines.len()
        && prefix < backup_lines.len()
        && live_lines[prefix] == backup_lines[prefix]
    {
        prefix += 1;
    }

    let mut live_end = live_lines.len();
    let mut backup_end = backup_lines.len();
    while live_end > prefix
        && backup_end > prefix
        && live_lines[live_end - 1] == backup_lines[backup_end - 1]
    {
        live_end -= 1;
        backup_end -= 1;
    }

    let mut out = Vec::new();
    let mut truncated = false;

    for (idx, line) in live_lines[..prefix].iter().enumerate() {
        let ln = (idx + 1) as u32;
        if !push_bounded(
            &mut out,
            max_rows,
            IniDiffLine {
                kind: "same".to_string(),
                line_no_live: Some(ln),
                line_no_backup: Some(ln),
                content: (*line).to_string(),
            },
        ) {
            return (out, true);
        }
    }

    let mid_live = &live_lines[prefix..live_end];
    let mid_backup = &backup_lines[prefix..backup_end];
    let m = mid_live.len();
    let n = mid_backup.len();

    if m > 0 && n > 0 && m.saturating_mul(n) <= MAX_LCS_CELLS {
        let cols = n + 1;
        let mut dp = vec![0u32; (m + 1) * cols];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i * cols + j] = if mid_live[i] == mid_backup[j] {
                    dp[(i + 1) * cols + j + 1] + 1
                } else {
                    dp[(i + 1) * cols + j].max(dp[i * cols + j + 1])
                };
            }
        }
        let mut i = 0usize;
        let mut j = 0usize;
        while i < m || j < n {
            if i < m && j < n && mid_live[i] == mid_backup[j] {
                if !push_bounded(
                    &mut out,
                    max_rows,
                    IniDiffLine {
                        kind: "same".to_string(),
                        line_no_live: Some((prefix + i + 1) as u32),
                        line_no_backup: Some((prefix + j + 1) as u32),
                        content: mid_live[i].to_string(),
                    },
                ) {
                    return (out, true);
                }
                i += 1;
                j += 1;
            } else if i < m && (j == n || dp[(i + 1) * cols + j] >= dp[i * cols + j + 1]) {
                if !push_bounded(
                    &mut out,
                    max_rows,
                    IniDiffLine {
                        kind: "removed".to_string(),
                        line_no_live: Some((prefix + i + 1) as u32),
                        line_no_backup: None,
                        content: mid_live[i].to_string(),
                    },
                ) {
                    return (out, true);
                }
                i += 1;
            } else {
                if !push_bounded(
                    &mut out,
                    max_rows,
                    IniDiffLine {
                        kind: "added".to_string(),
                        line_no_live: None,
                        line_no_backup: Some((prefix + j + 1) as u32),
                        content: mid_backup[j].to_string(),
                    },
                ) {
                    return (out, true);
                }
                j += 1;
            }
        }
    } else {
        let mid_max = m.max(n);
        for offset in 0..mid_max {
            if let Some(lv) = mid_live.get(offset) {
                if !push_bounded(
                    &mut out,
                    max_rows,
                    IniDiffLine {
                        kind: "removed".to_string(),
                        line_no_live: Some((prefix + offset + 1) as u32),
                        line_no_backup: None,
                        content: (*lv).to_string(),
                    },
                ) {
                    return (out, true);
                }
            }
            if let Some(bv) = mid_backup.get(offset) {
                if !push_bounded(
                    &mut out,
                    max_rows,
                    IniDiffLine {
                        kind: "added".to_string(),
                        line_no_live: None,
                        line_no_backup: Some((prefix + offset + 1) as u32),
                        content: (*bv).to_string(),
                    },
                ) {
                    return (out, true);
                }
            }
        }
    }

    for offset in 0..(live_lines.len() - live_end) {
        if !push_bounded(
            &mut out,
            max_rows,
            IniDiffLine {
                kind: "same".to_string(),
                line_no_live: Some((live_end + offset + 1) as u32),
                line_no_backup: Some((backup_end + offset + 1) as u32),
                content: live_lines[live_end + offset].to_string(),
            },
        ) {
            truncated = true;
            break;
        }
    }

    (out, truncated)
}
