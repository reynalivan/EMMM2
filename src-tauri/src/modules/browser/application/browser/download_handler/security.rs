use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use reqwest::{Client, StatusCode};
use tauri::{AppHandle, Emitter};

use crate::modules::browser::application::browser::browser_service;
use crate::shared::errors::BrowserError;

/// Bound a dead connection and a stalled read without limiting the overall
/// duration of a large file that is still streaming data.
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(45);

/// Max hops followed when validating download redirects manually.
const MAX_DOWNLOAD_REDIRECTS: usize = 5;

/// Safety cushion required beyond remaining download bytes before streaming starts.
const DISK_SPACE_SAFETY_MARGIN_BYTES: u64 = 16 * 1024 * 1024;

/// Reused across downloads so the connection pool and TLS config survive a
/// multi-select from one host.
static HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

/// Identify GameBanana download navigations that should not replace the
/// visible mod page while WebView2 hands the transfer to its downloader.
pub fn is_gamebanana_download_url(url: &str) -> bool {
    let Ok(parsed) = tauri::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let is_gamebanana_host = host == "gamebanana.com" || host.ends_with(".gamebanana.com");
    is_gamebanana_host && parsed.path().starts_with("/mods/download/")
}

#[cfg(any(target_os = "windows", test))]
pub(in crate::modules::browser::application::browser) fn content_disposition_filename(
    disposition: &str,
) -> Option<String> {
    let mut quoted = false;
    let mut escaped = false;
    let parameters = disposition.split(|character| {
        if escaped {
            escaped = false;
            return false;
        }
        if quoted && character == '\\' {
            escaped = true;
            return false;
        }
        if character == '"' {
            quoted = !quoted;
        }
        character == ';' && !quoted
    });
    let mut plain = None;
    let mut extended = None;
    for parameter in parameters {
        let Some((name, value)) = parameter.trim().split_once('=') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("filename*") {
            extended = extended.or_else(|| decode_extended_filename(value.trim()));
        } else if name.trim().eq_ignore_ascii_case("filename") && plain.is_none() {
            plain = Some(value.trim().trim_matches('"').to_string());
        }
    }
    extended
        .or(plain)
        .map(|value| {
            value
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&value)
                .to_string()
        })
        .filter(|value| !value.trim().is_empty() && !value.chars().any(char::is_control))
}

#[cfg(any(target_os = "windows", test))]
fn decode_extended_filename(value: &str) -> Option<String> {
    let mut parts = value.splitn(3, '\'');
    let charset = parts.next()?;
    parts.next()?;
    let encoded = parts.next()?;
    if !encoded.is_ascii()
        || encoded.as_bytes().iter().enumerate().any(|(index, byte)| {
            *byte == b'%'
                && !encoded
                    .as_bytes()
                    .get(index + 1..index + 3)
                    .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return None;
    }
    let bytes = urlencoding::decode_binary(encoded.as_bytes());
    if charset.eq_ignore_ascii_case("UTF-8") {
        String::from_utf8(bytes.into_owned()).ok()
    } else if charset.eq_ignore_ascii_case("ISO-8859-1") {
        Some(bytes.iter().map(|byte| char::from(*byte)).collect())
    } else {
        None
    }
}

pub(super) fn http_client() -> Result<&'static Client, BrowserError> {
    if let Some(client) = HTTP_CLIENT.get() {
        return Ok(client);
    }
    let client = Client::builder()
        .user_agent(concat!(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) EMMM/",
            env!("CARGO_PKG_VERSION")
        ))
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| BrowserError::Download(format!("failed to create HTTP client: {e}")))?;
    Ok(HTTP_CLIENT.get_or_init(|| client))
}

pub(super) fn validate_gamebanana_download_url(raw: &str) -> Result<tauri::Url, BrowserError> {
    let normalized = crate::modules::discover::api::validate_gamebanana_download_url(raw)
        .map_err(|_| BrowserError::Download("download.blocked_redirect".to_string()))?;
    tauri::Url::parse(&normalized)
        .map_err(|_| BrowserError::Download("download.blocked_redirect".to_string()))
}

pub(super) fn validate_download_hop_url(
    raw: &str,
    is_gamebanana_provenance: bool,
) -> Result<tauri::Url, BrowserError> {
    if is_gamebanana_provenance {
        return validate_gamebanana_download_url(raw);
    }
    browser_service::validate_public_download_url(raw)
        .map_err(|_| BrowserError::Download("download.blocked_redirect".to_string()))
}

pub(in crate::modules::browser::application::browser) async fn send_with_validated_redirects(
    _client: &Client,
    initial_url: &str,
    extra_headers: &[(reqwest::header::HeaderName, String)],
    is_gamebanana_provenance: bool,
) -> Result<reqwest::Response, BrowserError> {
    let mut current = validate_download_hop_url(initial_url, is_gamebanana_provenance)?;
    for hop in 0..=MAX_DOWNLOAD_REDIRECTS {
        let host = current
            .host_str()
            .ok_or_else(|| BrowserError::Download("download.blocked_redirect".to_string()))?;
        let port = current.port_or_known_default().unwrap_or(443);
        let pinned_addrs = crate::platform::net::resolve_public_socket_addrs(host, port)
            .await
            .map_err(|_| BrowserError::Download("download.blocked_redirect".to_string()))?;
        let host_clean = host.trim_start_matches('[').trim_end_matches(']');
        let hop_client = Client::builder()
            .user_agent(concat!(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) EMMM/",
                env!("CARGO_PKG_VERSION")
            ))
            .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
            .read_timeout(DOWNLOAD_READ_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(host_clean, &pinned_addrs)
            .build()
            .map_err(|e| BrowserError::Download(format!("failed to create HTTP client: {e}")))?;

        let mut req = hop_client
            .get(current.as_str())
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        for (name, value) in extra_headers {
            req = req.header(name, value);
        }
        let res = req
            .send()
            .await
            .map_err(|error| BrowserError::Download(request_failure_code(&error).to_string()))?;
        if res.status().is_redirection() {
            if hop == MAX_DOWNLOAD_REDIRECTS {
                return Err(BrowserError::Download(
                    "download.too_many_redirects".to_string(),
                ));
            }
            let location = res
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| BrowserError::Download("download.blocked_redirect".to_string()))?;
            let next = current
                .join(location)
                .map_err(|_| BrowserError::Download("download.blocked_redirect".to_string()))?;
            if current.scheme().eq_ignore_ascii_case("https")
                && next.scheme().eq_ignore_ascii_case("http")
            {
                return Err(BrowserError::Download(
                    "download.blocked_redirect".to_string(),
                ));
            }
            current = validate_download_hop_url(next.as_str(), is_gamebanana_provenance)?;
            continue;
        }
        return Ok(res);
    }
    Err(BrowserError::Download(
        "download.too_many_redirects".to_string(),
    ))
}

pub(in crate::modules::browser::application::browser) fn has_unexpected_content_encoding(
    headers: &reqwest::header::HeaderMap,
) -> bool {
    let Some(raw) = headers.get(reqwest::header::CONTENT_ENCODING) else {
        return false;
    };
    let Ok(val) = raw.to_str() else {
        return true;
    };
    !val.trim().eq_ignore_ascii_case("identity")
}

fn available_free_bytes(destination: &Path) -> Option<u64> {
    let dir = destination.parent().unwrap_or(destination);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

        let wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_available: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(free_available)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = dir;
        None
    }
}

pub(super) fn ensure_disk_space_with(
    available: Option<u64>,
    required_bytes: u64,
    margin_bytes: u64,
) -> Result<(), BrowserError> {
    let Some(free) = available else {
        return Ok(());
    };
    if free < required_bytes.saturating_add(margin_bytes) {
        return Err(BrowserError::Download("download.disk_full".to_string()));
    }
    Ok(())
}

pub(in crate::modules::browser::application::browser) fn ensure_disk_space(
    destination: &Path,
    required_bytes: u64,
) -> Result<(), BrowserError> {
    ensure_disk_space_with(
        available_free_bytes(destination),
        required_bytes,
        DISK_SPACE_SAFETY_MARGIN_BYTES,
    )
}

pub(super) fn request_failure_code(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "download.timeout"
    } else if error.is_connect() || error.is_body() {
        "download.offline"
    } else {
        "download.failed"
    }
}

pub(super) fn response_failure_code(status: StatusCode) -> &'static str {
    match status {
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => "download.timeout",
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => "download.access_denied",
        StatusCode::GONE => "download.link_expired",
        StatusCode::TOO_MANY_REQUESTS => "download.rate_limited",
        StatusCode::NOT_FOUND => "download.not_found",
        status if status.is_server_error() => "download.server",
        _ => "download.failed",
    }
}

pub(in crate::modules::browser::application::browser) fn validate_downloaded_archive_magic_for(
    payload_path: &Path,
    destination: &Path,
) -> Result<(), BrowserError> {
    use std::io::Read;

    let Some(ext) = destination
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
    else {
        return Ok(());
    };
    let expected_signatures: &[&[u8]] = match ext.as_str() {
        "zip" => &[b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08"],
        "rar" => &[b"Rar!\x1a\x07"],
        "7z" => &[&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]],
        "gz" => &[&[0x1F, 0x8B]],
        _ => return Ok(()),
    };

    let mut file = std::fs::File::open(payload_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            BrowserError::Download("download.missing_staged_file".to_string())
        } else {
            BrowserError::Download("download.corrupt_archive".to_string())
        }
    })?;
    let mut header = [0u8; 8];
    let read_len = file
        .read(&mut header)
        .map_err(|_| BrowserError::Download("download.corrupt_archive".to_string()))?;
    if read_len == 0 {
        return Err(BrowserError::Download("download.empty_file".to_string()));
    }
    let slice = &header[..read_len];
    if expected_signatures.iter().any(|sig| slice.starts_with(sig)) {
        Ok(())
    } else {
        Err(BrowserError::Download(
            "download.corrupt_archive".to_string(),
        ))
    }
}

pub(super) fn is_transient_download_error(code: &str) -> bool {
    matches!(
        code,
        "download.timeout" | "download.offline" | "download.server"
    )
}

pub(super) fn part_file_path(destination: &Path, download_id: &str) -> PathBuf {
    destination
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".emmm-download-{download_id}.part"))
}

pub(super) fn response_accepts_ranges(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("bytes"))
        })
}

pub(super) fn parse_content_range_total(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())?;
    let (_, total_part) = raw.rsplit_once('/')?;
    let trimmed = total_part.trim();
    if trimmed == "*" {
        return None;
    }
    trimmed.parse::<u64>().ok()
}

pub(super) fn persist_part_noclobber(part_path: &Path, destination: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(part_path, destination) {
        Ok(()) => {
            let _ = std::fs::remove_file(part_path);
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
            if destination.exists() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "destination already exists",
                ));
            }
            std::fs::rename(part_path, destination)
        }
        Err(error) => Err(error),
    }
}

pub(super) async fn sleep_while_active(
    duration: Duration,
    cancel_flag: &AtomicBool,
    pause_flag: &AtomicBool,
) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        if cancel_flag.load(Ordering::Relaxed) || pause_flag.load(Ordering::Relaxed) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        tokio::time::sleep(std::cmp::min(Duration::from_millis(100), deadline - now)).await;
    }
}

pub(in crate::modules::browser::application::browser) fn emit_download_information_failure(
    app: &AppHandle,
    request_id: &str,
    source_url: &str,
    reason: &str,
) {
    let _ = app.emit(
        "browser:download-information-failed",
        serde_json::json!({
            "id": request_id,
            "source_url": source_url,
            "reason": reason,
        }),
    );
}

pub(super) fn strong_resume_validator(headers: &reqwest::header::HeaderMap) -> Option<String> {
    if let Some(etag) = headers
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.starts_with("W/"))
    {
        return Some(etag.to_string());
    }
    headers
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(in crate::modules::browser::application::browser) fn is_dangerous_mime_type(
    mime: Option<&str>,
) -> bool {
    let Some(raw) = mime else {
        return false;
    };
    let normalized = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "application/x-msdownload"
            | "application/x-msdos-program"
            | "application/x-dosexec"
            | "application/x-msi"
            | "application/x-executable"
            | "application/vnd.microsoft.portable-executable"
            | "application/x-sh"
            | "application/x-csh"
            | "application/x-bat"
            | "application/x-powershell"
            | "application/javascript"
            | "text/javascript"
            | "application/ecmascript"
    )
}

pub(in crate::modules::browser::application::browser) fn is_html_mime_type(
    mime: Option<&str>,
) -> bool {
    let Some(raw) = mime else {
        return false;
    };
    let normalized = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(normalized.as_str(), "text/html" | "application/xhtml+xml")
}

pub(in crate::modules::browser::application::browser) fn native_download_risk_level(
    filename: &str,
    mime_type: Option<&str>,
) -> Option<&'static str> {
    if blocked_download(filename) || is_dangerous_mime_type(mime_type) {
        return Some("blocked");
    }
    let expects_html = Path::new(filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "html" | "htm"));
    if !expects_html && is_html_mime_type(mime_type) {
        return Some("warning");
    }
    None
}

pub(in crate::modules::browser::application::browser) fn blocked_download(filename: &str) -> bool {
    let trimmed = filename.trim_matches(['\0']);
    if browser_service::is_reserved_windows_filename(trimmed) {
        return true;
    }
    let sanitized = browser_service::sanitize_filename(trimmed);
    browser_service::is_reserved_windows_filename(&sanitized)
        || crate::shared::payload_security::blocked_mod_payload_extension(Path::new(&sanitized))
            .is_some()
}
