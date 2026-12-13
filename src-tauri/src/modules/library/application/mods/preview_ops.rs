//! Pure preview/INI file operations for a mod folder.
//! Moved out of `commands::mods::preview_cmds` so the read-model services can
//! use them without depending on the command layer.

use crate::modules::library::application::ini::document::{self as ini_document, IniDocument};
use crate::modules::library::application::ini::write as ini_write;
use crate::modules::library::application::mods::preview_image;
use crate::modules::workspace::application::scanner::core::thumbnail;
use crate::shared::errors::{AppError, MetadataError};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct IniFileEntry {
    pub filename: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct IniLineUpdate {
    #[specta(type = f64)]
    pub line_idx: usize,
    pub content: String,
}

const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
const MAX_THUMBNAIL_DIMENSION: u32 = 2_048;
const MAX_THUMBNAIL_DECODE_BYTES: u64 = 32 * 1024 * 1024;

pub(crate) fn read_bounded_image_bytes(path: &Path) -> Result<Vec<u8>, AppError> {
    use std::io::Read;

    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((MAX_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(image_too_large_error());
    }
    Ok(bytes)
}

fn image_too_large_error() -> AppError {
    AppError::Metadata(MetadataError::Validation(
        "Image too large. Max 10MB.".to_string(),
    ))
}

/// Rejects oversized pasted/saved preview images.
pub fn ensure_image_size(image_data: &[u8]) -> Result<(), AppError> {
    if image_data.len() > MAX_IMAGE_BYTES {
        return Err(image_too_large_error());
    }
    Ok(())
}

/// Rejects an oversized image before loading its bytes into memory.
pub fn ensure_image_file_size(path: &Path) -> Result<(), AppError> {
    if std::fs::metadata(path)?.len() > MAX_IMAGE_BYTES as u64 {
        return Err(image_too_large_error());
    }
    Ok(())
}

/// Decode and normalize externally supplied thumbnail bytes before saving them.
/// Keeping this here makes clipboard and object-creation imports share the same
/// size limit, decoder validation, and durable PNG representation.
pub fn normalize_thumbnail_png(image_data: &[u8]) -> Result<Vec<u8>, AppError> {
    use image::{ImageFormat, ImageReader, Limits};
    use std::io::Cursor;

    ensure_image_size(image_data)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_THUMBNAIL_DIMENSION);
    limits.max_image_height = Some(MAX_THUMBNAIL_DIMENSION);
    limits.max_alloc = Some(MAX_THUMBNAIL_DECODE_BYTES);
    let mut reader = ImageReader::new(Cursor::new(image_data))
        .with_guessed_format()
        .map_err(|error| {
            AppError::Metadata(MetadataError::Validation(format!(
                "Invalid image data: {error}"
            )))
        })?;
    reader.limits(limits);
    let image = reader.decode().map_err(|error| {
        AppError::Metadata(MetadataError::Validation(format!(
            "Invalid image data: {error}"
        )))
    })?;
    let mut encoded = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut encoded), ImageFormat::Png)
        .map_err(|error| AppError::Io(format!("Failed to encode image: {error}")))?;
    Ok(encoded)
}

fn validate_ini_filename(file_name: &str) -> Result<(), AppError> {
    if file_name.trim().is_empty() {
        return Err(AppError::Metadata(MetadataError::Validation(
            "INI filename cannot be empty".to_string(),
        )));
    }

    let name_path = Path::new(file_name);
    if name_path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::CurDir | Component::RootDir
        )
    }) {
        return Err(AppError::Metadata(MetadataError::Security(
            "Invalid INI filename path".to_string(),
        )));
    }

    let base_name = name_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if base_name.eq_ignore_ascii_case("desktop.ini") {
        return Err(AppError::Metadata(MetadataError::Validation(
            "desktop.ini is not a valid editable INI".to_string(),
        )));
    }
    if !name_path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
    {
        return Err(AppError::Metadata(MetadataError::Validation(
            "Only .ini files are supported".to_string(),
        )));
    }

    Ok(())
}

fn resolve_ini_path(mod_root: &Path, file_name: &str) -> Result<PathBuf, AppError> {
    validate_ini_filename(file_name)?;

    let target = mod_root.join(file_name);
    if !target.is_file() {
        return Err(AppError::Metadata(MetadataError::NotFound(format!(
            "INI file not found: {}",
            target.display()
        ))));
    }

    let canonical_root = mod_root.canonicalize()?;
    let canonical_target = target.canonicalize()?;
    if !canonical_target.starts_with(canonical_root) {
        return Err(AppError::Metadata(MetadataError::Security(
            "INI file path escapes mod folder".to_string(),
        )));
    }

    Ok(canonical_target)
}

pub fn resolve_image_path(mod_root: &Path, image_path: &str) -> Result<PathBuf, AppError> {
    if image_path.trim().is_empty() {
        return Err(AppError::Metadata(MetadataError::Validation(
            "Image path cannot be empty".to_string(),
        )));
    }

    let raw = Path::new(image_path);
    let candidate = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        mod_root.join(raw)
    };

    let canonical_root = mod_root.canonicalize().map_err(|e| {
        AppError::Metadata(MetadataError::NotFound(format!(
            "Failed to resolve mod folder: {e}"
        )))
    })?;

    // Use canonicalize to resolve symlinks and '..' if any (though PathGuard should prevent escaping)
    let canonical_target = candidate.canonicalize().map_err(|e| {
        AppError::Metadata(MetadataError::NotFound(format!(
            "Failed to resolve image path: {e}"
        )))
    })?;

    if !canonical_target.starts_with(&canonical_root) {
        return Err(AppError::Metadata(MetadataError::Security(
            "Image path escapes mod folder".to_string(),
        )));
    }

    Ok(canonical_target)
}

pub fn list_mod_ini_files_inner(mod_root: &Path) -> Result<Vec<IniFileEntry>, AppError> {
    let files = ini_document::list_ini_files(mod_root)?;
    Ok(files
        .into_iter()
        .map(|path| IniFileEntry {
            filename: path
                .strip_prefix(mod_root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/"),
            path: path.to_string_lossy().to_string(),
        })
        .collect())
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct IniDocumentEntry {
    pub filename: String,
    pub document: IniDocument,
}

pub fn read_mod_ini_documents_inner(mod_root: &Path) -> Result<Vec<IniDocumentEntry>, AppError> {
    list_mod_ini_files_inner(mod_root)?
        .into_par_iter()
        .map(|file| {
            let document = read_mod_ini_inner(mod_root, &file.filename)?;
            Ok(IniDocumentEntry {
                filename: file.filename,
                document,
            })
        })
        .collect()
}

pub fn read_mod_ini_inner(mod_root: &Path, file_name: &str) -> Result<IniDocument, AppError> {
    let ini_path = resolve_ini_path(mod_root, file_name)?;
    ini_document::read_ini_document(&ini_path)
}

pub fn write_mod_ini_inner(
    mod_root: &Path,
    file_name: &str,
    expected_source_hash: &str,
    line_updates: Vec<IniLineUpdate>,
) -> Result<(), AppError> {
    let ini_path = resolve_ini_path(mod_root, file_name)?;
    let document = ini_document::read_ini_document(&ini_path)?;
    let updates: Vec<(usize, String)> = line_updates
        .into_iter()
        .map(|u| (u.line_idx, u.content))
        .collect();

    ini_write::save_ini_with_updates(&document, expected_source_hash, &updates)
}

pub async fn write_mod_ini_locked_inner(
    _op_guard: &crate::platform::fs::operation_lock::OpGuard,
    mod_root: &Path,
    file_name: &str,
    expected_source_hash: &str,
    line_updates: Vec<IniLineUpdate>,
) -> Result<(), AppError> {
    write_mod_ini_inner(mod_root, file_name, expected_source_hash, line_updates)
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ModPreviewImage {
    pub path: String,
    pub is_hidden: bool,
}

pub fn list_mod_preview_images_with_visibility_inner(
    mod_root: &Path,
) -> Result<Vec<ModPreviewImage>, AppError> {
    if !mod_root.is_dir() {
        return Err(AppError::Validation(
            "Selected preview folder is unavailable".to_string(),
        ));
    }
    Ok(
        crate::platform::images::preview_visibility::apply_visibility(
            mod_root,
            thumbnail::list_all_preview_images(mod_root),
        )?
        .into_iter()
        .map(|entry| ModPreviewImage {
            is_hidden: entry.is_hidden,
            path: entry.path.to_string_lossy().to_string(),
        })
        .collect(),
    )
}

pub fn set_mod_preview_image_hidden_inner(
    mod_root: &Path,
    image_path: &str,
    hidden: bool,
) -> Result<(), AppError> {
    let image = resolve_image_path(mod_root, image_path)?;
    if !thumbnail::is_image_file(&image) {
        return Err(AppError::Validation(
            "Only preview images have visibility settings".to_string(),
        ));
    }
    crate::platform::images::preview_visibility::set_hidden(mod_root, &[image], hidden)?;
    crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate_folder(
        &mod_root.to_string_lossy(),
    );
    Ok(())
}

pub fn save_mod_preview_image_inner(
    mod_root: &Path,
    object_name: &str,
    image_data: &[u8],
) -> Result<String, AppError> {
    let saved = preview_image::save_preview_image(mod_root, object_name, image_data)?;
    Ok(saved.to_string_lossy().to_string())
}

pub fn remove_mod_preview_image_inner(mod_root: &Path, image_path: &str) -> Result<(), AppError> {
    let target = resolve_image_path(mod_root, image_path)?;
    preview_image::remove_preview_image(mod_root, &target)
}

pub fn clear_mod_preview_images_inner(mod_root: &Path) -> Result<Vec<String>, AppError> {
    preview_image::clear_preview_images(mod_root)
}

#[cfg(test)]
#[path = "tests/preview_ops_tests.rs"]
mod tests;
