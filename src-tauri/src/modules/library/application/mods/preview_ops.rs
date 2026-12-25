//! Pure preview/INI file operations for a mod folder.
//! Moved out of `commands::mods::preview_cmds` so the read-model services can
//! use them without depending on the command layer.

use crate::modules::library::application::ini::document::{self as ini_document, IniDocument};
use crate::modules::library::application::ini::write as ini_write;
use crate::modules::library::application::mods::preview_image;
use crate::modules::workspace::api::scanner::core::thumbnail;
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

pub(crate) fn is_network_or_device_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};

    path.components().any(|component| {
        matches!(
            component,
            Component::Prefix(prefix)
                if matches!(
                    prefix.kind(),
                    Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(..)
                )
        )
    })
}

pub(crate) use crate::platform::images::has_supported_image_extension;

pub(crate) fn validate_thumbnail_source_path(source_path: &str) -> Result<PathBuf, AppError> {
    let source_path_obj = Path::new(source_path);
    if is_network_or_device_path(source_path_obj) {
        return Err(AppError::Validation(
            "Network and device paths are not permitted for thumbnail imports".into(),
        ));
    }
    if !source_path_obj.is_absolute() {
        return Err(AppError::Validation(
            "Thumbnail source path must be an absolute local file path".into(),
        ));
    }

    if !has_supported_image_extension(source_path_obj) {
        return Err(AppError::Validation(
            "Thumbnail source must be a supported image file (png, jpg, jpeg, webp, gif)".into(),
        ));
    }

    let canonical = source_path_obj.canonicalize().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound(format!("Source file does not exist: {source_path}"))
        } else {
            AppError::Io(error.to_string())
        }
    })?;
    if is_network_or_device_path(&canonical) {
        return Err(AppError::Validation(
            "Network and device paths are not permitted for thumbnail imports".into(),
        ));
    }
    if !canonical.is_file() {
        return Err(AppError::NotFound(format!(
            "Source file does not exist: {source_path}"
        )));
    }

    Ok(canonical)
}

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
    use image::ImageFormat;
    use std::io::Cursor;

    ensure_image_size(image_data)?;
    let image = crate::platform::images::decode_bounded_image_from_bytes_with_limits(
        image_data,
        MAX_THUMBNAIL_DIMENSION,
        MAX_THUMBNAIL_DECODE_BYTES,
    )
    .map_err(|error| {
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

pub(crate) fn validate_ini_filename(file_name: &str) -> Result<(), AppError> {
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

fn resolve_ini_path_with_canonical_root(
    mod_root: &Path,
    canonical_root: &Path,
    file_name: &str,
) -> Result<PathBuf, AppError> {
    validate_ini_filename(file_name)?;

    let target = mod_root.join(file_name);
    let metadata = std::fs::symlink_metadata(&target).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::Metadata(MetadataError::NotFound(format!(
                "INI file not found: {}",
                target.display()
            )))
        } else {
            AppError::Io(error.to_string())
        }
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(AppError::Metadata(MetadataError::Security(
            "INI target must be a regular non-linked file".to_string(),
        )));
    }

    let canonical_target = target.canonicalize()?;
    if !canonical_target.starts_with(canonical_root) {
        return Err(AppError::Metadata(MetadataError::Security(
            "INI file path escapes mod folder".to_string(),
        )));
    }

    Ok(canonical_target)
}

pub(crate) fn resolve_ini_path(mod_root: &Path, file_name: &str) -> Result<PathBuf, AppError> {
    let canonical_root = mod_root.canonicalize()?;
    resolve_ini_path_with_canonical_root(mod_root, &canonical_root, file_name)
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
    let canonical_root = mod_root.canonicalize()?;
    list_mod_ini_files_inner(mod_root)?
        .into_par_iter()
        .map(|file| {
            let ini_path =
                resolve_ini_path_with_canonical_root(mod_root, &canonical_root, &file.filename)?;
            let document = ini_document::read_ini_document(&ini_path)?;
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
    let mod_root = mod_root.to_path_buf();
    let file_name = file_name.to_string();
    let expected_source_hash = expected_source_hash.to_string();
    tokio::task::spawn_blocking(move || {
        write_mod_ini_inner(&mod_root, &file_name, &expected_source_hash, line_updates)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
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
    if !has_supported_image_extension(&image) {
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

pub fn save_encoded_mod_preview_image_inner(
    mod_root: &Path,
    object_name: &str,
    encoded_webp: &[u8],
) -> Result<String, AppError> {
    let saved = preview_image::save_encoded_preview_webp(mod_root, object_name, encoded_webp)?;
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
