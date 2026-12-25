use crate::modules::workspace::api::scanner::core::thumbnail;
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
const MAX_SANITIZED_OBJECT_NAME_LEN: usize = 64;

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
    } else if cleaned.len() > MAX_SANITIZED_OBJECT_NAME_LEN {
        let truncated = cleaned[..MAX_SANITIZED_OBJECT_NAME_LEN].trim_matches('_');
        if truncated.is_empty() {
            "mod".to_string()
        } else {
            truncated.to_string()
        }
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

pub fn encode_preview_webp(image_data: &[u8]) -> Result<Vec<u8>, AppError> {
    let image = crate::platform::images::decode_bounded_image_from_bytes(image_data)
        .map_err(|error| AppError::Validation(format!("Invalid preview image data: {error}")))?;

    let resized = if image.width() > MAX_WIDTH || image.height() > MAX_HEIGHT {
        image.resize(MAX_WIDTH, MAX_HEIGHT, FilterType::Lanczos3)
    } else {
        image
    };

    let mut encoded = Vec::new();
    resized.write_to(&mut Cursor::new(&mut encoded), ImageFormat::WebP)?;
    Ok(encoded)
}

pub fn save_encoded_preview_webp(
    mod_root: &Path,
    object_name: &str,
    encoded_webp: &[u8],
) -> Result<PathBuf, AppError> {
    if !mod_root.exists() || !mod_root.is_dir() {
        return Err(AppError::Internal(format!(
            "Invalid mod folder: {}",
            mod_root.display()
        )));
    }

    let filename = next_preview_filename(mod_root, object_name)?;
    let target_path = mod_root.join(filename);
    crate::platform::fs::atomic_file::atomic_write(&target_path, encoded_webp)?;
    crate::platform::images::preview_visibility::set_hidden(
        mod_root,
        std::slice::from_ref(&target_path),
        false,
    )?;
    ThumbnailCache::invalidate(&target_path);
    Ok(target_path)
}

pub fn save_preview_image(
    mod_root: &Path,
    object_name: &str,
    image_data: &[u8],
) -> Result<PathBuf, AppError> {
    let encoded = encode_preview_webp(image_data)?;
    save_encoded_preview_webp(mod_root, object_name, &encoded)
}

/// Writes a normalized PNG as `preview_custom.png`, ensuring old L2 cache files
/// are cleared before replacement and folder visibility/cache are refreshed.
pub fn write_custom_thumbnail(
    folder_dir: &Path,
    normalized_png: &[u8],
) -> Result<PathBuf, AppError> {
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

pub async fn download_bounded_preview_image_from_url(raw_url: &str) -> Result<Vec<u8>, AppError> {
    use futures_util::StreamExt;
    use std::time::Duration;

    const MAX_PREVIEW_URL_BYTES: usize = 10 * 1024 * 1024;

    let parsed = reqwest::Url::parse(raw_url.trim())
        .map_err(|err| AppError::Validation(format!("Invalid preview image URL: {err}")))?;
    if parsed.scheme() != "https" {
        return Err(AppError::Security(
            "Only HTTPS image URLs are allowed".to_string(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::Security(
            "Credentials inside preview image URLs are forbidden".to_string(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Validation("Image URL must include a host".to_string()))?;
    let host_clean = crate::platform::net::normalize_host(host).to_string();
    let lower_host = host_clean.to_ascii_lowercase();
    if lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
    {
        return Err(AppError::Security(
            "Localhost image URLs are not permitted".to_string(),
        ));
    }
    if let Ok(ip) = lower_host.parse::<std::net::IpAddr>() {
        if crate::platform::net::is_disallowed_ip(ip) {
            return Err(AppError::Security(
                "Private or loopback IP image URLs are not permitted".to_string(),
            ));
        }
    }

    let port = parsed.port_or_known_default().unwrap_or(443);
    let resolved = crate::platform::net::resolve_public_socket_addrs(&host_clean, port).await?;
    let client = crate::platform::net::build_pinned_http_client(
        &host_clean,
        &resolved,
        Duration::from_secs(15),
        concat!("EMMM/", env!("CARGO_PKG_VERSION")),
    )?;

    let response = client
        .get(parsed)
        .send()
        .await
        .map_err(|err| AppError::Io(format!("Failed to download preview image: {err}")))?;

    if !response.status().is_success() {
        return Err(AppError::Io(format!(
            "Preview image server returned HTTP {}",
            response.status()
        )));
    }

    if let Some(len) = response.content_length() {
        if len as usize > MAX_PREVIEW_URL_BYTES {
            return Err(AppError::Validation(
                "Remote preview image exceeds 10 MB limit".to_string(),
            ));
        }
    }

    let mut buffer = Vec::with_capacity(64 * 1024);
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|err| AppError::Io(format!("Preview stream error: {err}")))?;
        if buffer.len() + bytes.len() > MAX_PREVIEW_URL_BYTES {
            return Err(AppError::Validation(
                "Remote preview image exceeds 10 MB limit".to_string(),
            ));
        }
        buffer.extend_from_slice(&bytes);
    }

    Ok(buffer)
}

#[cfg(test)]
#[path = "tests/preview_image_tests.rs"]
mod tests;
