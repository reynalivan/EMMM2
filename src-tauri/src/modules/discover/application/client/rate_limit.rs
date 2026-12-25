use crate::shared::errors::AppError;
use reqwest::{Client, StatusCode};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

pub(super) const GB_API_BASE: &str = "https://gamebanana.com/apiv11";
const API_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_CONCURRENT_API_REQUESTS: usize = 3;
const MIN_API_REQUEST_INTERVAL: Duration = Duration::from_millis(200);
const DEFAULT_RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(15);
const DEFAULT_SERVER_DOWN_COOLDOWN: Duration = Duration::from_secs(20);
pub(super) const MAX_RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CooldownKind {
    RateLimited,
    ServerDown,
}

#[derive(Default)]
struct RateLimitState {
    next_allowed_at: Option<Instant>,
    cooldown_until: Option<Instant>,
    cooldown_kind: Option<CooldownKind>,
}

static API_CLIENT: OnceLock<Client> = OnceLock::new();
static API_SEMAPHORE: OnceLock<Semaphore> = OnceLock::new();
static RATE_LIMIT_STATE: OnceLock<AsyncMutex<RateLimitState>> = OnceLock::new();

pub(super) fn classify_reqwest_error(context: &str, err: &reqwest::Error) -> AppError {
    if err.is_timeout() {
        AppError::Io(format!("{context} timed out: {err}"))
    } else if err.is_connect() {
        AppError::Io(format!("{context} offline or failed to connect: {err}"))
    } else {
        AppError::Io(format!("{context} request failed: {err}"))
    }
}

pub(super) fn is_server_down_status(status: StatusCode) -> bool {
    status.is_server_error() || (520..=530).contains(&status.as_u16())
}

pub(super) fn is_html_response(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|val| val.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"))
}

pub(super) fn body_looks_like_html(body: &[u8]) -> bool {
    let trimmed = body.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(body);
    let Some(first) = trimmed.iter().copied().find(|b| !b.is_ascii_whitespace()) else {
        return false;
    };
    first == b'<'
}

pub(super) async fn read_gb_json<T: serde::de::DeserializeOwned>(
    res: reqwest::Response,
    context: &str,
) -> Result<T, AppError> {
    let status = res.status();
    let headers = res.headers().clone();
    let body = res
        .bytes()
        .await
        .map_err(|err| AppError::Io(format!("Failed to read {context}: {err}")))?;
    // GameBanana occasionally serves valid JSON (e.g. /Mod/Categories) with Content-Type: text/html.
    // Only treat the response as a maintenance page when the body itself begins with HTML markup.
    if is_html_response(&headers) && body_looks_like_html(&body) {
        let cooldown = record_cooldown(&headers, CooldownKind::ServerDown).await;
        return Err(AppError::Io(format!(
            "GameBanana server returned HTML maintenance response (HTTP {}). Retry in {}s.",
            status.as_u16(),
            cooldown.as_secs()
        )));
    }
    serde_json::from_slice::<T>(&body)
        .map_err(|err| AppError::Io(format!("Failed to parse {context}: {err}")))
}

fn parse_retry_after_with_default(
    headers: &reqwest::header::HeaderMap,
    default: Duration,
) -> Duration {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|val| val.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|secs| Duration::from_secs(secs.clamp(1, MAX_RATE_LIMIT_COOLDOWN.as_secs())))
        .unwrap_or(default)
}

#[cfg(test)]
pub(super) fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Duration {
    parse_retry_after_with_default(headers, DEFAULT_RATE_LIMIT_COOLDOWN)
}

async fn record_cooldown(headers: &reqwest::header::HeaderMap, kind: CooldownKind) -> Duration {
    let default = match kind {
        CooldownKind::RateLimited => DEFAULT_RATE_LIMIT_COOLDOWN,
        CooldownKind::ServerDown => DEFAULT_SERVER_DOWN_COOLDOWN,
    };
    let cooldown = parse_retry_after_with_default(headers, default);
    let mut state = RATE_LIMIT_STATE
        .get_or_init(|| AsyncMutex::new(RateLimitState::default()))
        .lock()
        .await;
    state.cooldown_until = Some(Instant::now() + cooldown);
    state.cooldown_kind = Some(kind);
    cooldown
}

pub(super) async fn record_rate_limit_cooldown(headers: &reqwest::header::HeaderMap) -> Duration {
    record_cooldown(headers, CooldownKind::RateLimited).await
}

fn is_safe_gb_error_code(code: &str) -> bool {
    (1..=80).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Extract a sanitized GameBanana `_sErrorCode` token without echoing untrusted text.
pub fn extract_safe_gb_error_code(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let code = value.get("_sErrorCode")?.as_str()?;
    is_safe_gb_error_code(code).then(|| code.to_string())
}

fn format_gb_http_error(context: &str, status: StatusCode, body: &[u8]) -> AppError {
    let suffix = extract_safe_gb_error_code(body)
        .map(|code| format!(" [{code}]"))
        .unwrap_or_default();
    AppError::Io(format!("{context} returned HTTP {status}{suffix}"))
}

pub(super) async fn gb_response_error(context: &str, res: reqwest::Response) -> AppError {
    let status = res.status();
    let body = res.bytes().await.unwrap_or_default();
    format_gb_http_error(context, status, &body)
}

pub(super) async fn check_upstream_outage_or_rate_limit(
    res: &reqwest::Response,
) -> Result<(), AppError> {
    if res.status() == StatusCode::TOO_MANY_REQUESTS {
        let cooldown = record_cooldown(res.headers(), CooldownKind::RateLimited).await;
        return Err(AppError::Io(format!(
            "GameBanana API rate-limited (HTTP 429). Retry in {}s.",
            cooldown.as_secs()
        )));
    }
    if is_server_down_status(res.status()) {
        let cooldown = record_cooldown(res.headers(), CooldownKind::ServerDown).await;
        return Err(AppError::Io(format!(
            "GameBanana server unavailable (HTTP {}). Retry in {}s.",
            res.status().as_u16(),
            cooldown.as_secs()
        )));
    }
    Ok(())
}

pub(super) async fn wait_for_rate_limit_slot(
) -> Result<tokio::sync::SemaphorePermit<'static>, AppError> {
    let permit = API_SEMAPHORE
        .get_or_init(|| Semaphore::new(MAX_CONCURRENT_API_REQUESTS))
        .acquire()
        .await
        .map_err(|_| AppError::Internal("API rate limiter closed".to_string()))?;

    let sleep_duration = {
        let mut state = RATE_LIMIT_STATE
            .get_or_init(|| AsyncMutex::new(RateLimitState::default()))
            .lock()
            .await;
        let now = Instant::now();
        if let Some(until) = state.cooldown_until {
            if now < until {
                let remaining = until.saturating_duration_since(now).as_secs().max(1);
                let msg = match state.cooldown_kind.unwrap_or(CooldownKind::RateLimited) {
                    CooldownKind::RateLimited => {
                        format!("GameBanana API rate-limited (HTTP 429). Retry in {remaining}s.")
                    }
                    CooldownKind::ServerDown => {
                        format!("GameBanana server unavailable (HTTP 503). Retry in {remaining}s.")
                    }
                };
                return Err(AppError::Io(msg));
            }
            state.cooldown_until = None;
            state.cooldown_kind = None;
        }
        let earliest = state.next_allowed_at.unwrap_or(now).max(now);
        state.next_allowed_at = Some(earliest + MIN_API_REQUEST_INTERVAL);
        earliest.saturating_duration_since(now)
    };

    if !sleep_duration.is_zero() {
        tokio::time::sleep(sleep_duration).await;
    }

    Ok(permit)
}

pub(super) fn api_client() -> Result<&'static Client, AppError> {
    if let Some(client) = API_CLIENT.get() {
        return Ok(client);
    }
    let client = Client::builder()
        .user_agent(concat!(
            "EMMM/",
            env!("CARGO_PKG_VERSION"),
            " (Desktop Mod Manager)"
        ))
        .timeout(API_TIMEOUT)
        .build()
        .map_err(|err| AppError::Io(format!("Failed to initialize HTTP client: {err}")))?;
    Ok(API_CLIENT.get_or_init(|| client))
}
