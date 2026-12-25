//! Where a freshly extracted mod folder lands.
//!
//! Two import paths reach this rule — the manual drop/extract command and the
//! browser download pipeline — and each had its own copy. The browser side
//! used `standardize_prefix` and uniquified collisions; the manual side
//! hand-built `format!("{DISABLED_PREFIX}{name}")` behind an
//! `is_disabled_folder` guard and silently kept the enabled path when the
//! rename failed.

use std::path::{Path, PathBuf};

use crate::modules::library::application::mods::core_ops::standardize_prefix;
use crate::platform::fs::file_utils::rename_cross_drive_fallback;
use crate::shared::errors::AppError;

/// Move an extracted folder into `target_root`, disabled.
///
/// New arrivals land disabled so nothing activates in-game before the user has
/// looked at it. `standardize_prefix` is idempotent against the legacy
/// `disabled_` / `DISABLED-` spellings, so an archive that already contained a
/// disabled folder is not double-prefixed.
///
/// Returns the folder's final path.
pub fn land_disabled(extracted: &Path, target_root: &Path) -> Result<PathBuf, AppError> {
    let name = extracted
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "mod".to_string());

    // Identity first, then collisions: a folder already sitting at its landing
    // name collides with *itself*, and uniquifying would rename it to " (2)".
    let landed = target_root.join(standardize_prefix(&name, false));
    if landed == extracted {
        return Ok(landed);
    }
    let dest = unique_destination(landed);

    // `rename_cross_drive_fallback` already tries the plain rename first.
    rename_cross_drive_fallback(extracted, &dest)?;
    Ok(dest)
}

/// Split a trailing numeric collision suffix like `" (2)"` or `"（3）"` (1..=3 digits)
/// so repeated collisions increment instead of nesting `"Name (2) (2)"`.
fn split_numeric_suffix(name: &str) -> (&str, Option<u32>) {
    let trimmed = name.trim_end();
    let Some((without_close, close_len)) = trimmed
        .strip_suffix(')')
        .map(|s| (s, 1))
        .or_else(|| trimmed.strip_suffix('）').map(|s| (s, '）'.len_utf8())))
    else {
        return (name, None);
    };
    let _ = close_len;
    let open_pos = without_close.rfind(['(', '（']).filter(|&idx| idx > 0);
    let Some(idx) = open_pos else {
        return (name, None);
    };
    let open_char = without_close[idx..].chars().next().unwrap_or('(');
    let digits = &without_close[idx + open_char.len_utf8()..];
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return (name, None);
    }
    let Ok(num) = digits.parse::<u32>() else {
        return (name, None);
    };
    let stem = without_close[..idx].trim_end();
    if stem.is_empty() {
        return (name, None);
    }
    (stem, Some(num))
}

/// The first free name at `dest`, suffixing " (2)", " (3)" … as needed.
/// If `dest` already ends with `(n)` or `（n）`, continues from `n + 1` instead of nesting.
pub fn unique_destination(dest: PathBuf) -> PathBuf {
    if !dest.exists() {
        return dest;
    }
    let base = dest
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "mod".to_string());
    let parent = dest.parent().unwrap_or(Path::new(".")).to_path_buf();
    let (stem, existing_num) = split_numeric_suffix(&base);
    let start = existing_num.map_or(2, |n| n.saturating_add(1));

    for n in start.. {
        let candidate = parent.join(format!("{stem} ({n})"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("u32 range is exhausted long before the filesystem is")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn arrival_is_disabled_and_not_double_prefixed() {
        let tmp = TempDir::new().expect("tempdir");
        let root = tmp.path();

        let plain = root.join("Blue Dress");
        std::fs::create_dir(&plain).expect("create");
        let landed = land_disabled(&plain, root).expect("land");
        assert_eq!(
            landed.file_name().unwrap().to_string_lossy(),
            format!("{}Blue Dress", crate::DISABLED_PREFIX)
        );

        let already = root.join(format!("{}Red Dress", crate::DISABLED_PREFIX));
        std::fs::create_dir(&already).expect("create");
        let landed = land_disabled(&already, root).expect("land");
        assert_eq!(
            landed.file_name().unwrap().to_string_lossy(),
            format!("{}Red Dress", crate::DISABLED_PREFIX)
        );
    }

    #[test]
    fn a_taken_name_gets_a_suffix() {
        let tmp = TempDir::new().expect("tempdir");
        let root = tmp.path();
        std::fs::create_dir(root.join(format!("{}Boots", crate::DISABLED_PREFIX))).expect("create");

        let incoming = root.join("staged");
        std::fs::create_dir(&incoming).expect("create");
        std::fs::create_dir(incoming.join("Boots")).expect("create");

        let landed = land_disabled(&incoming.join("Boots"), root).expect("land");
        assert_eq!(
            landed.file_name().unwrap().to_string_lossy(),
            format!("{}Boots (2)", crate::DISABLED_PREFIX)
        );
    }

    #[test]
    fn existing_numeric_suffix_increments_without_nesting() {
        let tmp = TempDir::new().expect("tempdir");
        let root = tmp.path();

        let existing_ascii = root.join("Dress (2)");
        std::fs::create_dir(&existing_ascii).expect("create");
        assert_eq!(
            unique_destination(existing_ascii)
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "Dress (3)"
        );

        let existing_fullwidth = root.join("Dress （2）");
        std::fs::create_dir(&existing_fullwidth).expect("create");
        assert_eq!(
            unique_destination(existing_fullwidth)
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "Dress (3)"
        );
    }
}
