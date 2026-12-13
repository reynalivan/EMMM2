use crate::modules::workspace::application::scanner::core::thumbnail;
use crate::platform::images::thumbnail_cache::ThumbnailCache;
use crate::shared::errors::AppError;
use image::{imageops::FilterType, ImageFormat};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use thumbnail::is_image_file;

const MAX_WIDTH: u32 = 1920;
const MAX_HEIGHT: u32 = 1080;

pub fn sanitize_object_name(value: &str) -> String {
    let mut out = String::new();
    let mut previous_underscore = false;

    for ch in value.chars() {
        let normalized = if ch.is_ascii_alphanumeric() {
            Some(ch.to_ascii_lowercase())
        } else if ch == '_' || ch == '-' || ch.is_whitespace() {
            Some('_')
        } else {
            None
        };

        let Some(c) = normalized else {
            continue;
        };

        if c == '_' {
            if previous_underscore {
                continue;
            }
            previous_underscore = true;
            out.push(c);
            continue;
        }

        previous_underscore = false;
        out.push(c);
    }

    let cleaned = out.trim_matches('_').to_string();
    if cleaned.is_empty() {
        "mod".to_string()
    } else {
        cleaned
    }
}

pub fn next_preview_filename(mod_root: &Path, object_name: &str) -> Result<String, AppError> {
    if !mod_root.exists() || !mod_root.is_dir() {
        return Err(AppError::Internal(format!(
            "Invalid mod folder: {}",
            mod_root.display()
        )));
    }

    let base = format!("preview_{}", sanitize_object_name(object_name));
    let mut used: HashSet<usize> = HashSet::new();

    let entries = fs::read_dir(mod_root)?;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        let expected = format!("{}.webp", base);
        if lower == expected {
            used.insert(0);
            continue;
        }

        let prefix = base.to_string();
        if !lower.starts_with(&prefix) || !lower.ends_with(".webp") {
            continue;
        }

        let Some(stem) = Path::new(&lower).file_stem().and_then(|s| s.to_str()) else {
            continue;
        };

        if let Some(number_part) = stem.strip_prefix(&format!("{}_", base)) {
            if let Ok(number) = number_part.parse::<usize>() {
                used.insert(number);
            }
        }
    }

    if !used.contains(&0) {
        return Ok(format!("{}.webp", base));
    }

    for suffix in 1..10_000 {
        if !used.contains(&suffix) {
            let filename = format!("{}_{}.webp", base, suffix);
            if !mod_root.join(&filename).exists() {
                return Ok(filename);
            }
        }
    }

    Err(AppError::Internal(
        "Unable to allocate preview image filename".to_string(),
    ))
}

pub fn save_preview_image(
    mod_root: &Path,
    object_name: &str,
    image_data: &[u8],
) -> Result<PathBuf, AppError> {
    if !mod_root.exists() || !mod_root.is_dir() {
        return Err(AppError::Internal(format!(
            "Invalid mod folder: {}",
            mod_root.display()
        )));
    }

    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8_192);
    limits.max_image_height = Some(8_192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let mut reader = image::ImageReader::new(Cursor::new(image_data))
        .with_guessed_format()
        .map_err(|error| AppError::Validation(format!("Invalid preview image data: {error}")))?;
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|error| AppError::Validation(format!("Invalid preview image data: {error}")))?;

    let resized = if image.width() > MAX_WIDTH || image.height() > MAX_HEIGHT {
        image.resize(MAX_WIDTH, MAX_HEIGHT, FilterType::Lanczos3)
    } else {
        image
    };

    let filename = next_preview_filename(mod_root, object_name)?;
    let target_path = mod_root.join(filename);

    let mut encoded = Vec::new();
    resized.write_to(&mut Cursor::new(&mut encoded), ImageFormat::WebP)?;

    crate::platform::fs::atomic_file::atomic_write(&target_path, &encoded)?;

    ThumbnailCache::invalidate(&target_path);
    Ok(target_path)
}

/// Writes a normalized PNG as `preview_custom.png`, ensuring old L2 cache files
/// are cleared before replacement and folder visibility/cache are refreshed.
pub fn write_custom_thumbnail(folder_dir: &Path, normalized_png: &[u8]) -> Result<PathBuf, AppError> {
    let target_path = folder_dir.join("preview_custom.png");
    // Invalidate BEFORE atomic_write so the old file's NTFS File ID is
    // still resolvable to remove its L2 .webp without leaving orphans.
    ThumbnailCache::invalidate(&target_path);
    crate::platform::fs::atomic_file::atomic_write(&target_path, normalized_png)?;

    crate::platform::images::preview_visibility::set_hidden(
        folder_dir,
        std::slice::from_ref(&target_path),
        false,
    )?;
    ThumbnailCache::invalidate_folder(&folder_dir.to_string_lossy());
    Ok(target_path)
}

pub fn remove_preview_image(mod_root: &Path, image_path: &Path) -> Result<(), AppError> {
    let canonical_root = mod_root.canonicalize()?;
    let canonical_target = image_path.canonicalize()?;

    if !canonical_target.starts_with(&canonical_root) {
        return Err(AppError::Internal(
            "Image path escapes mod folder".to_string(),
        ));
    }

    if !canonical_target.is_file() || !is_image_file(&canonical_target) {
        return Err(AppError::Internal(
            "Target is not a valid image file".to_string(),
        ));
    }

    crate::platform::images::preview_visibility::set_hidden(
        mod_root,
        std::slice::from_ref(&canonical_target),
        true,
    )?;
    ThumbnailCache::invalidate_folder(&canonical_root.to_string_lossy());
    Ok(())
}

pub fn clear_preview_images(mod_root: &Path) -> Result<Vec<String>, AppError> {
    if !mod_root.exists() || !mod_root.is_dir() {
        return Err(AppError::Internal(format!(
            "Invalid mod folder: {}",
            mod_root.display()
        )));
    }

    let mut unique = BTreeSet::new();
    for path in thumbnail::list_preview_images(mod_root) {
        unique.insert(path);
    }

    let images: Vec<_> = unique.into_iter().collect();
    crate::platform::images::preview_visibility::set_hidden(mod_root, &images, true)?;
    ThumbnailCache::invalidate_folder(&mod_root.to_string_lossy());
    Ok(images
        .iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect())
}

#[cfg(test)]
#[path = "tests/preview_image_tests.rs"]
mod tests;
