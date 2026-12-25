//! Blocking, fail-safe GameBanana API client.

use crate::shared::errors::ScannerError;
use std::io::Read;
use std::sync::LazyLock;
use std::time::Duration;

use super::types::{GameBananaConfig, GameBananaGame, GameBananaRef, GameBananaResult};

const API_TIMEOUT_SECS: u64 = 5;
const RATE_LIMIT_MS: u64 = 1000;
const MAX_GB_RESPONSE_BYTES: usize = 1024 * 1024;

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
        let Some(item_type) = allowed_item_type(&gb_ref.item_type) else {
            log::warn!("GB: skipping disallowed item_type {:?}", gb_ref.item_type);
            continue;
        };

        if i > 0 {
            std::thread::sleep(Duration::from_millis(RATE_LIMIT_MS));
        }

        // Optional: validate game ownership via Core/Item/Data
        if let Some(game) = config.game {
            if !validate_game_ownership(client, gb_ref, game, timeout) {
                log::debug!(
                    "GB: skipping {}/{} — does not belong to game {}",
                    item_type,
                    gb_ref.item_id,
                    game.slug(),
                );
                continue;
            }
        }

        // Primary: fetch file list via public Core/Item/Data endpoint
        let file_list_url = format!(
            "https://api.gamebanana.com/Core/Item/Data?itemtype={}&itemid={}&fields=name,Files().aFiles(),RootCategory().name,description&return_keys=1",
            item_type, gb_ref.item_id
        );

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

fn allowed_item_type(item_type: &str) -> Option<&'static str> {
    match item_type {
        "Mod" => Some("Mod"),
        "Tool" => Some("Tool"),
        "Script" => Some("Script"),
        "Skin" => Some("Skin"),
        _ => None,
    }
}

/// Validate that a mod belongs to the expected game via Core/Item/Data.
///
/// Returns `true` only when `Game().name` matches `expected_game.name()`.
/// Returns `false` on mismatch, missing field, disallowed `item_type`, or any
/// request/parse error (fail-closed).
fn validate_game_ownership(
    client: &reqwest::blocking::Client,
    gb_ref: &GameBananaRef,
    expected_game: GameBananaGame,
    timeout: Duration,
) -> bool {
    let Some(item_type) = allowed_item_type(&gb_ref.item_type) else {
        log::debug!("GB: validation failed-closed, disallowed item_type");
        return false;
    };
    let url = format!(
        "https://api.gamebanana.com/Core/Item/Data?itemtype={}&itemid={}&fields=Game().name&return_keys=1",
        item_type, gb_ref.item_id
    );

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
                    log::debug!("GB: validation failed-closed, missing Game().name");
                    false
                }
            }
        }
        Err(e) => {
            log::debug!("GB: game validation failed (fail-closed): {e}");
            false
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

    if let Some(len) = response.content_length() {
        if len > MAX_GB_RESPONSE_BYTES as u64 {
            return Err(ScannerError::Validation(format!(
                "GameBanana API response too large ({len} bytes)"
            )));
        }
    }

    let mut body = Vec::new();
    response
        .take((MAX_GB_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|e| ScannerError::Validation(format!("Failed reading GB API body: {e}")))?;
    if body.len() > MAX_GB_RESPONSE_BYTES {
        return Err(ScannerError::Validation(
            "GameBanana API response exceeded size limit".to_string(),
        ));
    }

    serde_json::from_slice::<serde_json::Value>(&body)
        .map_err(|e| ScannerError::Validation(format!("Invalid GB API JSON: {e}")))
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
    use super::{fetch_gamebanana_metadata, strip_extension, strip_html_tags};
    use crate::modules::matching::application::deep_matcher::analysis::gamebanana::types::GameBananaConfig;

    #[test]
    fn strip_helpers_clean_html_and_extensions() {
        assert_eq!(strip_extension("ayaka_skin.zip"), "ayaka_skin");
        assert_eq!(
            strip_html_tags("<p>Hello &amp; <b>World</b></p>"),
            "Hello & World"
        );
    }

    #[test]
    fn empty_refs_returns_default_without_network() {
        let res = fetch_gamebanana_metadata(&[], &GameBananaConfig::default());
        assert!(res.file_stems.is_empty());
        assert!(res.mod_name.is_none());
    }

    #[test]
    fn allowed_item_type_accepts_only_known_types() {
        for allowed in ["Mod", "Tool", "Script", "Skin"] {
            assert_eq!(super::allowed_item_type(allowed), Some(allowed));
        }
        assert_eq!(super::allowed_item_type("Mod&evil=1"), None);
        assert_eq!(super::allowed_item_type("mod"), None);
        assert_eq!(super::allowed_item_type(""), None);
    }
}
