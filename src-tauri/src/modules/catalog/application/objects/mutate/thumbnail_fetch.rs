use crate::modules::catalog::domain::objects::CreateObjectThumbnail;
use crate::shared::errors::AppError;
use futures_util::StreamExt;

const REMOTE_THUMBNAIL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const MAX_THUMBNAIL_BYTES: usize = 10 * 1024 * 1024;

pub(super) fn invalid_remote_thumbnail_url(message: impl Into<String>) -> AppError {
    AppError::Validation(format!("Invalid thumbnail URL: {}", message.into()))
}

fn is_disallowed_thumbnail_address(address: std::net::IpAddr) -> bool {
    crate::platform::net::is_disallowed_ip(address)
}

pub(super) fn validate_remote_thumbnail_url(value: &str) -> Result<reqwest::Url, AppError> {
    let url = reqwest::Url::parse(value.trim())
        .map_err(|_| invalid_remote_thumbnail_url("enter a valid HTTP(S) URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid_remote_thumbnail_url(
            "only HTTP(S) URLs are allowed",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid_remote_thumbnail_url("credentials are not allowed"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| invalid_remote_thumbnail_url("a host is required"))?;
    let normalized_host = crate::platform::net::normalize_host(host);
    let lower_host = normalized_host.to_ascii_lowercase();
    if lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
    {
        return Err(invalid_remote_thumbnail_url("local hosts are not allowed"));
    }
    if let Ok(address) = normalized_host.parse::<std::net::IpAddr>() {
        if is_disallowed_thumbnail_address(address) {
            return Err(invalid_remote_thumbnail_url(
                "local network addresses are not allowed",
            ));
        }
    }
    Ok(url)
}

pub(super) fn validate_remote_thumbnail_addresses(
    addresses: Vec<std::net::SocketAddr>,
) -> Result<Vec<std::net::SocketAddr>, AppError> {
    if addresses.is_empty()
        || addresses
            .iter()
            .any(|address| is_disallowed_thumbnail_address(address.ip()))
    {
        return Err(invalid_remote_thumbnail_url(
            "local network addresses are not allowed",
        ));
    }
    Ok(addresses)
}

async fn resolve_remote_thumbnail_host(
    url: &reqwest::Url,
) -> Result<Option<(String, Vec<std::net::SocketAddr>)>, AppError> {
    let host = url
        .host_str()
        .ok_or_else(|| invalid_remote_thumbnail_url("a host is required"))?;
    let normalized_host = crate::platform::net::normalize_host(host);
    if normalized_host.parse::<std::net::IpAddr>().is_ok() {
        return Ok(None);
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let addresses = tokio::net::lookup_host((normalized_host, port))
        .await
        .map_err(|error| invalid_remote_thumbnail_url(format!("host lookup failed: {error}")))?;
    let addresses = validate_remote_thumbnail_addresses(addresses.collect())?;
    Ok(Some((normalized_host.to_string(), addresses)))
}

async fn fetch_remote_thumbnail(url: &str) -> Result<Vec<u8>, AppError> {
    let url = validate_remote_thumbnail_url(url)?;
    let resolved_host = resolve_remote_thumbnail_host(&url).await?;
    let mut client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REMOTE_THUMBNAIL_TIMEOUT);
    if let Some((host, addresses)) = resolved_host {
        client = client.resolve_to_addrs(&host, &addresses);
    }
    let client = client
        .build()
        .map_err(|error| AppError::Io(format!("Failed to prepare thumbnail download: {error}")))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| AppError::Io(format!("Failed to download thumbnail: {error}")))?;
    if !response.status().is_success() {
        return Err(AppError::Validation(format!(
            "Thumbnail URL returned HTTP {}",
            response.status()
        )));
    }

    if response
        .content_length()
        .is_some_and(|length| length > MAX_THUMBNAIL_BYTES as u64)
    {
        return Err(AppError::Validation(
            "Thumbnail image is larger than 10MB".to_string(),
        ));
    }

    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|error| AppError::Io(format!("Failed to download thumbnail: {error}")))?;
        if bytes.len().saturating_add(chunk.len()) > MAX_THUMBNAIL_BYTES {
            return Err(AppError::Validation(
                "Thumbnail image is larger than 10MB".to_string(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn materialize_thumbnail_source(
    source: &CreateObjectThumbnail,
) -> Result<Vec<u8>, AppError> {
    let bytes = match source {
        CreateObjectThumbnail::File { source_path } => {
            let owned_path = source_path.clone();
            tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
                let canonical = crate::modules::library::api::mods::preview_ops::validate_thumbnail_source_path(&owned_path)?;
                crate::modules::library::api::mods::preview_ops::read_bounded_image_bytes(&canonical)
            })
            .await
            .map_err(|error| AppError::Io(error.to_string()))??
        }
        CreateObjectThumbnail::Clipboard { image_data } => {
            if image_data.len() > MAX_THUMBNAIL_BYTES {
                return Err(AppError::Validation(
                    "Thumbnail image is larger than 10MB".to_string(),
                ));
            }
            image_data.clone()
        }
        CreateObjectThumbnail::Url { url } => fetch_remote_thumbnail(url).await?,
    };
    crate::modules::library::api::mods::preview_ops::normalize_thumbnail_png(&bytes)
}

#[cfg(test)]
mod tests {
    use super::{materialize_thumbnail_source, MAX_THUMBNAIL_BYTES};
    use crate::modules::catalog::domain::objects::CreateObjectThumbnail;
    use crate::shared::errors::AppError;

    #[tokio::test]
    async fn clipboard_thumbnail_rejects_oversized_payload_before_decode() {
        let oversized = CreateObjectThumbnail::Clipboard {
            image_data: vec![0_u8; MAX_THUMBNAIL_BYTES + 1],
        };
        let error = materialize_thumbnail_source(&oversized)
            .await
            .expect_err("oversized clipboard thumbnail must be rejected");
        assert!(matches!(
            error,
            AppError::Validation(message) if message.contains("10MB")
        ));
    }
}
