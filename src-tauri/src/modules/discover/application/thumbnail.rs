#[cfg(test)]
use crate::modules::discover::domain::validate_gamebanana_https_url;
use crate::modules::discover::domain::validate_gamebanana_image_url;
use crate::platform::net::{build_pinned_http_client, resolve_public_socket_addrs};
use crate::shared::errors::AppError;
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Manager};

const MAX_THUMBNAIL_BYTES: usize = 5 * 1024 * 1024;
const THUMBNAIL_TIMEOUT: Duration = Duration::from_secs(8);
const THUMBNAIL_MAX_HOPS: usize = 3;

/// Validates a GameBanana HTTPS URL and resolves its DNS answers fail-closed
/// to public socket addresses.
#[cfg(test)]
pub(crate) async fn validate_public_gamebanana_url(raw: &str) -> Result<String, AppError> {
    let valid_url = validate_gamebanana_https_url(raw)?;
    let parsed = tauri::Url::parse(&valid_url)
        .map_err(|err| AppError::Validation(format!("Invalid URL: {err}")))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Validation("URL is missing host".to_string()))?;
    let port = parsed.port_or_known_default().unwrap_or(443);
    resolve_public_socket_addrs(host, port).await?;
    Ok(valid_url)
}

/// Sends a GET request to a GameBanana URL, applying `validate_url` and
/// DNS/IP pinning on the initial request and every redirect hop.
pub(crate) async fn send_gamebanana_get_pinned_with_validator(
    raw_url: &str,
    max_hops: usize,
    timeout: Duration,
    user_agent: &str,
    validate_url: fn(&str) -> Result<String, AppError>,
) -> Result<reqwest::Response, AppError> {
    let mut current = tauri::Url::parse(&validate_url(raw_url)?)
        .map_err(|err| AppError::Validation(format!("Invalid URL: {err}")))?;
    for hop in 0..=max_hops {
        let host = current
            .host_str()
            .ok_or_else(|| AppError::Validation("URL is missing host".to_string()))?;
        let port = current.port_or_known_default().unwrap_or(443);
        let addrs = resolve_public_socket_addrs(host, port).await?;
        let client = build_pinned_http_client(host, &addrs, timeout, user_agent)?;
        let response = client
            .get(current.clone())
            .send()
            .await
            .map_err(|err| AppError::Io(format!("HTTP request failed: {err}")))?;
        if response.status().is_redirection() {
            if hop == max_hops {
                return Err(AppError::Security("Too many HTTP redirects".to_string()));
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    AppError::Security("Redirect missing Location header".to_string())
                })?;
            let next = current
                .join(location)
                .map_err(|err| AppError::Validation(format!("Invalid redirect URL: {err}")))?;
            current = tauri::Url::parse(&validate_url(next.as_str())?)
                .map_err(|err| AppError::Validation(format!("Invalid redirect URL: {err}")))?;
            continue;
        }
        return Ok(response);
    }
    Err(AppError::Security("Too many HTTP redirects".to_string()))
}

/// Reads an HTTP response body incrementally, aborting immediately if the byte
/// count exceeds `max_bytes`.
pub(crate) async fn read_response_bytes_capped(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, AppError> {
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(AppError::Validation(format!(
            "Response exceeds maximum allowed size ({max_bytes} bytes)"
        )));
    }
    let mut buffer = Vec::with_capacity(64 * 1024);
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|err| AppError::Io(format!("Response stream error: {err}")))?;
        if buffer.len().saturating_add(bytes.len()) > max_bytes {
            return Err(AppError::Validation(format!(
                "Response exceeds maximum allowed size ({max_bytes} bytes)"
            )));
        }
        buffer.extend_from_slice(&bytes);
    }
    Ok(buffer)
}

fn detect_image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Download and cache a GameBanana preview thumbnail locally (fail-open).
pub async fn cache_thumbnail(app: &AppHandle, mod_id: u64, thumbnail_url: &str) -> Option<String> {
    let cache_dir: PathBuf = app.path().app_data_dir().ok()?.join("discover-thumbnails");
    for ext in ["png", "jpg", "webp"] {
        let existing = cache_dir.join(format!("{mod_id}.{ext}"));
        if tokio::fs::try_exists(&existing).await.unwrap_or(false) {
            return Some(existing.to_string_lossy().into_owned());
        }
    }

    let response = send_gamebanana_get_pinned_with_validator(
        thumbnail_url,
        THUMBNAIL_MAX_HOPS,
        THUMBNAIL_TIMEOUT,
        concat!("EMMM/", env!("CARGO_PKG_VERSION")),
        validate_gamebanana_image_url,
    )
    .await
    .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = read_response_bytes_capped(response, MAX_THUMBNAIL_BYTES)
        .await
        .ok()?;
    if bytes.is_empty() {
        return None;
    }
    let ext = detect_image_extension(&bytes)?;

    let target_path = cache_dir.join(format!("{mod_id}.{ext}"));
    let write_path = target_path.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&cache_dir)?;
        std::fs::write(&write_path, &bytes)
    })
    .await
    .ok()?
    .ok()?;

    Some(target_path.to_string_lossy().into_owned())
}

/// Remove cached Discover preview thumbnails older than `max_age_days`.
pub fn prune_thumbnail_cache(app_data_dir: &Path, max_age_days: u64) -> usize {
    let cache_dir = app_data_dir.join("discover-thumbnails");
    let Ok(entries) = std::fs::read_dir(&cache_dir) else {
        return 0;
    };
    let max_age = Duration::from_secs(max_age_days.saturating_mul(86_400));
    let now = SystemTime::now();
    let mut removed = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_expired = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age >= max_age);
        if is_expired && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }

    removed
}

#[cfg(test)]
mod tests {
    use super::{prune_thumbnail_cache, validate_public_gamebanana_url};

    #[test]
    fn prune_thumbnail_cache_removes_zero_day_expired_files() {
        let dir = tempfile::tempdir().unwrap();
        let cache_dir = dir.path().join("discover-thumbnails");
        std::fs::create_dir_all(&cache_dir).unwrap();
        let file = cache_dir.join("123.png");
        std::fs::write(&file, b"png").unwrap();

        assert_eq!(prune_thumbnail_cache(dir.path(), 30), 0);
        assert!(file.exists());

        assert_eq!(prune_thumbnail_cache(dir.path(), 0), 1);
        assert!(!file.exists());
    }

    #[tokio::test]
    async fn validate_public_gamebanana_url_rejects_localhost_subdomains_and_dns_errors() {
        assert!(
            validate_public_gamebanana_url("https://evil.localhost/img.png")
                .await
                .is_err()
        );
        assert!(validate_public_gamebanana_url("https://localhost./img.png")
            .await
            .is_err());
        assert!(
            validate_public_gamebanana_url("https://nonexistent.invalid/img.png")
                .await
                .is_err()
        );
    }
}
