//! Blocking, fail-safe GameBanana API client.

use crate::shared::errors::ScannerError;
use crate::shared::sync::lock;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::types::{GameBananaConfig, GameBananaGame, GameBananaRef, GameBananaResult};

const API_TIMEOUT_SECS: u64 = 5;
const RATE_LIMIT_MS: u64 = 1000;
const AUTH_RETRY_COOLDOWN: Duration = Duration::from_secs(300);

// Store the fetched token so we don't spam the Auth endpoint
static GB_AUTH_TOKEN: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static GB_AUTH_COOLDOWN_UNTIL: LazyLock<Mutex<Option<Instant>>> =
    LazyLock::new(|| Mutex::new(None));
static GB_HTTP_CLIENT: LazyLock<Option<reqwest::blocking::Client>> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(API_TIMEOUT_SECS))
        .build()
        .ok()
});

/// Fetch file names and optional mod name from GameBanana API.
///
/// Uses `reqwest::blocking::Client`. Returns `GameBananaResult::default()` on any
/// failure. Rate-limits at 1 request/second between sequential calls.
///
/// When `config.game` is set, uses it to validate that the mod belongs to
/// the expected game via the secondary Core/Item/Data endpoint.
pub fn fetch_gamebanana_metadata(
    refs: &[GameBananaRef],
    config: &GameBananaConfig,
) -> GameBananaResult {
    fetch_gamebanana_metadata_with_timeout(refs, config, Duration::from_secs(API_TIMEOUT_SECS))
}

/// Same as [`fetch_gamebanana_metadata`], with a caller-provided HTTP timeout.
///
/// Import enrichment uses a short timeout so remote metadata never holds up
/// local import analysis. Existing deep-matcher callers retain the default.
pub fn fetch_gamebanana_metadata_with_timeout(
    refs: &[GameBananaRef],
    config: &GameBananaConfig,
    timeout: Duration,
) -> GameBananaResult {
    if refs.is_empty() {
        return GameBananaResult::default();
    }

    let Some(client) = GB_HTTP_CLIENT.as_ref() else {
        log::warn!("GB: failed to build shared HTTP client");
        return GameBananaResult::default();
    };

    let mut all_stems = Vec::new();
    let mut mod_name: Option<String> = None;
    let mut root_category: Option<String> = None;
    let mut description_keywords = Vec::new();

    for (i, gb_ref) in refs.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(RATE_LIMIT_MS));
        }

        // Optional: validate game ownership via Core/Item/Data
        if let Some(game) = config.game {
            if !validate_game_ownership(client, gb_ref, game, timeout) {
                log::debug!(
                    "GB: skipping {}/{} — does not belong to game {}",
                    gb_ref.item_type,
                    gb_ref.item_id,
                    game.slug(),
                );
                continue;
            }
        }

        // Primary: fetch file list via v11 endpoint
        let mut file_list_url = format!(
            "https://api.gamebanana.com/Core/Item/Data?itemtype={}&itemid={}&fields=name,Files().aFiles(),RootCategory().name,description&return_keys=1",
            gb_ref.item_type, gb_ref.item_id
        );

        if let Some(token) = get_gb_auth_token(client, timeout) {
            file_list_url.push_str(&format!("&_sToken={}", token));
        }

        match fetch_json_value(client, &file_list_url, timeout) {
            Ok(json) => {
                // Extract mod name
                if let Some(name) = json.get("name").and_then(|v| v.as_str()) {
                    if mod_name.is_none() {
                        mod_name = Some(name.to_string());
                    }
                }

                // Extract root category
                if let Some(cat) = json.get("RootCategory().name").and_then(|v| v.as_str()) {
                    if root_category.is_none() {
                        root_category = Some(cat.to_string());
                    }
                }

                // Extract description and tokenize
                if let Some(desc) = json.get("description").and_then(|v| v.as_str()) {
                    if description_keywords.is_empty() {
                        // Strip basic HTML tags before tokenizing
                        let clean_desc = strip_html_tags(desc);
                        let tokens = crate::modules::workspace::domain::normalizer::preprocess_text(
                            &clean_desc,
                        );
                        description_keywords.extend(tokens.into_iter().filter(|w| w.len() >= 3));
                    }
                }

                // Extract file stems from Files().aFiles()
                // GameBanana API returns this field as an object map, e.g. {"1234": {"_sFile": "...", ...}}
                // or optionally as an array if sparsely serialized, so we handle both cleanly.
                if let Some(files_map) = json.get("Files().aFiles()") {
                    if let Some(obj) = files_map.as_object() {
                        for (_id, file_obj) in obj {
                            if let Some(filename) = file_obj.get("_sFile").and_then(|v| v.as_str())
                            {
                                let stem = strip_extension(filename);
                                let normalized =
                                    crate::modules::workspace::domain::normalizer::normalize_for_matching_default(
                                        &stem,
                                    );
                                if !normalized.is_empty() {
                                    all_stems.push(normalized);
                                }
                            }
                        }
                    } else if let Some(arr) = files_map.as_array() {
                        for file_obj in arr {
                            if let Some(filename) = file_obj.get("_sFile").and_then(|v| v.as_str())
                            {
                                let stem = strip_extension(filename);
                                let normalized =
                                    crate::modules::workspace::domain::normalizer::normalize_for_matching_default(
                                        &stem,
                                    );
                                if !normalized.is_empty() {
                                    all_stems.push(normalized);
                                }
                            }
                        }
                    }
                }
            }
            Err(e) => {
                log::warn!(
                    "GB: v11 data fetch failed for {}/{}: {e}",
                    gb_ref.item_type,
                    gb_ref.item_id,
                );
            }
        }
    }

    // Deduplicate description keywords
    description_keywords.sort();
    description_keywords.dedup();

    GameBananaResult {
        file_stems: all_stems,
        mod_name,
        root_category,
        description_keywords,
    }
}

// ── Helpers ──────────────────────────────────────────────────────────

/// Validate that a mod belongs to the expected game via Core/Item/Data.
///
/// Returns `true` on success or on any failure (fail-open: don't block
/// enrichment if validation itself fails).
fn validate_game_ownership(
    client: &reqwest::blocking::Client,
    gb_ref: &GameBananaRef,
    expected_game: GameBananaGame,
    timeout: Duration,
) -> bool {
    let mut url = format!(
        "https://api.gamebanana.com/Core/Item/Data?itemtype={}&itemid={}&fields=Game().name&return_keys=1",
        gb_ref.item_type, gb_ref.item_id
    );

    if let Some(token) = get_gb_auth_token(client, timeout) {
        url.push_str(&format!("&_sToken={}", token));
    }

    match fetch_json_value(client, &url, timeout) {
        Ok(json) => {
            // Check Game().name matches expected game name
            let actual_game_name = json.get("Game().name").and_then(|name| name.as_str());

            match actual_game_name {
                Some(name) => {
                    if name == expected_game.name() {
                        true
                    } else {
                        log::debug!(
                            "GB: validation failed, name mismatch. expected: {}, got: {}",
                            expected_game.name(),
                            name
                        );
                        false
                    }
                }
                None => {
                    log::debug!("GB: validation failed-open, could not parse Game().name");
                    true // fail-open if field missing
                }
            }
        }
        Err(e) => {
            log::debug!("GB: game validation failed (fail-open): {e}");
            true // fail-open
        }
    }
}

fn get_gb_auth_token(client: &reqwest::blocking::Client, timeout: Duration) -> Option<String> {
    if lock(&GB_AUTH_COOLDOWN_UNTIL)
        .as_ref()
        .is_some_and(|until| Instant::now() < *until)
    {
        return None;
    }

    {
        let lock = lock(&GB_AUTH_TOKEN);
        if let Some(token) = lock.as_ref() {
            return Some(token.clone());
        }
    }

    let app_id = std::env::var("GB_APP_ID").unwrap_or_default();
    let user_id = std::env::var("GB_USER_ID").unwrap_or_default();
    let api_password = std::env::var("GB_API_PASSWORD").unwrap_or_default();

    if app_id.is_empty() || user_id.is_empty() || api_password.is_empty() {
        log::debug!("GB: Auth credentials missing in environment, falling back to public API.");
        *lock(&GB_AUTH_COOLDOWN_UNTIL) = Some(Instant::now() + AUTH_RETRY_COOLDOWN);
        return None;
    }

    let url = format!(
        "https://api.gamebanana.com/Core/App/Authenticate?app_id={}&userid={}&api_password={}",
        urlencoding::encode(&app_id),
        urlencoding::encode(&user_id),
        urlencoding::encode(&api_password)
    );

    match fetch_json_value(client, &url, timeout) {
        Ok(json) => {
            if let Some(token) = json.get("_sToken").and_then(|v| v.as_str()) {
                let token_str = token.to_string();
                *lock(&GB_AUTH_TOKEN) = Some(token_str.clone());
                log::info!("GB: Successfully authenticated as app {}", app_id);
                Some(token_str)
            } else {
                log::warn!("GB: Authentication failed, token not found in response.");
                *lock(&GB_AUTH_COOLDOWN_UNTIL) = Some(Instant::now() + AUTH_RETRY_COOLDOWN);
                None
            }
        }
        Err(e) => {
            log::warn!("GB: Authentication request failed: {e}");
            *lock(&GB_AUTH_COOLDOWN_UNTIL) = Some(Instant::now() + AUTH_RETRY_COOLDOWN);
            None
        }
    }
}

fn fetch_json_value(
    client: &reqwest::blocking::Client,
    url: &str,
    timeout: Duration,
) -> Result<serde_json::Value, ScannerError> {
    let response = client
        .get(url)
        .timeout(timeout)
        .send()
        .map_err(reqwest::Error::without_url)?;

    if !response.status().is_success() {
        return Err(ScannerError::Validation(format!(
            "HTTP {}",
            response.status()
        )));
    }

    Ok(response
        .json::<serde_json::Value>()
        .map_err(reqwest::Error::without_url)?)
}

fn strip_extension(filename: &str) -> String {
    match filename.rsplit_once('.') {
        Some((stem, _ext)) => stem.to_string(),
        None => filename.to_string(),
    }
}

// Simple HTML tag stripper since GameBanana descriptions are rich text
fn strip_html_tags(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;

    for c in html.chars() {
        if c == '<' {
            in_tag = true;
        } else if c == '>' {
            in_tag = false;
        } else if !in_tag {
            text.push(c);
        }
    }

    // Convert minimal entities like &nbsp; to space (more complex ones handled by normalizer usually)
    text.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[cfg(test)]
mod tests {
    #[test]
    fn reqwest_errors_strip_credential_urls() {
        let client = reqwest::blocking::Client::new();
        let err = client
            .get("http://127.0.0.1:1/Core/App/Authenticate?api_password=supersecret&_sToken=tok123")
            .send()
            .unwrap_err()
            .without_url();
        let msg = err.to_string();
        assert!(!msg.contains("supersecret"), "leaked password: {msg}");
        assert!(!msg.contains("tok123"), "leaked token: {msg}");
    }
}
