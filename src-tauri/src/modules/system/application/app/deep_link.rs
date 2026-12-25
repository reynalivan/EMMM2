use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use tauri::Url;

/// Sanitized custom-protocol deep-link intent extracted in Rust before notifying the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeepLinkIntentDto {
    OpenGame {
        game_target: String,
    },
    OpenDiscoverMod {
        #[specta(type = f64)]
        mod_id: u64,
        #[specta(type = Option<f64>)]
        file_id: Option<u64>,
        game_hint: Option<String>,
    },
}

/// Extract the first valid `emmm://` URI from CLI argument vector.
pub fn parse_deep_link_from_args(args: &[String]) -> Option<DeepLinkIntentDto> {
    for arg in args {
        let trimmed = arg.trim();
        if !trimmed.to_ascii_lowercase().starts_with("emmm://") {
            continue;
        }
        match parse_emmm_uri(trimmed) {
            Ok(intent) => return Some(intent),
            Err(error) => {
                log::warn!("Rejected deep link argument: {error}");
            }
        }
    }
    None
}

/// Strict allowlisted parser for `emmm://` URIs.
///
/// Supported routes:
/// - `emmm://open?game=<id_or_alias>`
/// - `emmm://gb/mod/<mod_id>[?file=<file_id>&game=<hint>]`
/// - `emmm://install/<mod_id>[?file=<file_id>&game=<hint>]`
/// - `emmm://gamebanana/<mod_id>[?file=<file_id>&game=<hint>]`
pub fn parse_emmm_uri(raw: &str) -> Result<DeepLinkIntentDto, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 || trimmed.chars().any(char::is_control) {
        return Err(AppError::Validation("Malformed deep link URI".to_string()));
    }

    let parsed = Url::parse(trimmed)
        .map_err(|err| AppError::Validation(format!("Invalid deep link URI: {err}")))?;
    if !parsed.scheme().eq_ignore_ascii_case("emmm") {
        return Err(AppError::Security(
            "Unsupported URI scheme for EMMM deep link".to_string(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::Security(
            "Credentials inside deep link URI are forbidden".to_string(),
        ));
    }

    let host = parsed
        .host_str()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|iter| iter.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();

    let mut query_game: Option<String> = None;
    let mut query_file: Option<u64> = None;
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "game" => {
                let cleaned = sanitize_game_hint(&v)?;
                if !cleaned.is_empty() {
                    query_game = Some(cleaned);
                }
            }
            "file" => {
                query_file = Some(parse_positive_u64(&v, "file")?);
            }
            _ => {}
        }
    }

    match (host.as_str(), segments.as_slice()) {
        ("open", []) => {
            let game_target = query_game.ok_or_else(|| {
                AppError::Validation("emmm://open requires a non-empty 'game' query".to_string())
            })?;
            Ok(DeepLinkIntentDto::OpenGame { game_target })
        }
        ("gb", ["mod", mod_id_raw]) | ("install", [mod_id_raw]) | ("gamebanana", [mod_id_raw]) => {
            Ok(DeepLinkIntentDto::OpenDiscoverMod {
                mod_id: parse_positive_u64(mod_id_raw, "mod_id")?,
                file_id: query_file,
                game_hint: query_game,
            })
        }
        _ => Err(AppError::Validation(format!(
            "Unsupported emmm:// deep-link route: {host}"
        ))),
    }
}

fn parse_positive_u64(raw: &str, field: &str) -> Result<u64, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::Validation(format!(
            "Invalid numeric deep link parameter '{field}'"
        )));
    }
    let val = trimmed
        .parse::<u64>()
        .map_err(|_| AppError::Validation(format!("Overflow in parameter '{field}'")))?;
    if val == 0 {
        return Err(AppError::Validation(format!(
            "Parameter '{field}' must be greater than zero"
        )));
    }
    Ok(val)
}

fn sanitize_game_hint(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.len() > 64 {
        return Err(AppError::Validation(
            "Deep link game parameter is too long".to_string(),
        ));
    }
    if trimmed
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    {
        return Err(AppError::Security(
            "Deep link game parameter contains disallowed characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Routing outcome for a 1-click GameBanana deep link against already-installed mods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "route", rename_all = "snake_case")]
pub enum OneClickRouteDecision {
    InstallNew,
    UpdateExisting { local_mod_id: String },
    AlreadyInstalled { local_mod_id: String },
}

/// Auto-route a 1-click install click to update flow when the target GameBanana mod is
/// already linked locally, or short-circuit when the exact same file ID is installed.
pub fn resolve_one_click_route(
    requested_file_id: Option<u64>,
    linked_mod_id: Option<&str>,
    installed_file_id: Option<u64>,
) -> OneClickRouteDecision {
    let Some(mod_id) = linked_mod_id.filter(|s| !s.trim().is_empty()) else {
        return OneClickRouteDecision::InstallNew;
    };
    if let (Some(req), Some(inst)) = (requested_file_id, installed_file_id) {
        if req == inst {
            return OneClickRouteDecision::AlreadyInstalled {
                local_mod_id: mod_id.to_string(),
            };
        }
    }
    OneClickRouteDecision::UpdateExisting {
        local_mod_id: mod_id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_deep_link_from_args, parse_emmm_uri, DeepLinkIntentDto};

    #[test]
    fn parses_allowlisted_deep_link_routes() {
        assert_eq!(
            parse_emmm_uri("emmm://open?game=gimi").unwrap(),
            DeepLinkIntentDto::OpenGame {
                game_target: "gimi".to_string()
            }
        );
        assert_eq!(
            parse_emmm_uri("emmm://gb/mod/512345?file=1400222&game=wwmi").unwrap(),
            DeepLinkIntentDto::OpenDiscoverMod {
                mod_id: 512345,
                file_id: Some(1400222),
                game_hint: Some("wwmi".to_string()),
            }
        );
        assert_eq!(
            parse_emmm_uri("emmm://install/9876").unwrap(),
            DeepLinkIntentDto::OpenDiscoverMod {
                mod_id: 9876,
                file_id: None,
                game_hint: None,
            }
        );
    }

    #[test]
    fn rejects_unsafe_or_unknown_deep_links() {
        assert!(parse_emmm_uri("emmm://exec?cmd=calc.exe").is_err());
        assert!(parse_emmm_uri("javascript:alert(1)").is_err());
        assert!(parse_emmm_uri("emmm://install/abc").is_err());
        assert!(parse_emmm_uri("emmm://open?game=../etc").is_err());
        assert!(parse_emmm_uri("emmm://user:pass@install/12").is_err());
        assert!(parse_deep_link_from_args(&["emmm.exe".into(), "emmm://exec".into()]).is_none());
    }

    #[test]
    fn resolves_one_click_route_to_install_update_or_duplicate() {
        use super::{resolve_one_click_route, OneClickRouteDecision};
        assert_eq!(
            resolve_one_click_route(Some(10), None, None),
            OneClickRouteDecision::InstallNew
        );
        assert_eq!(
            resolve_one_click_route(Some(10), Some("mod-1"), Some(10)),
            OneClickRouteDecision::AlreadyInstalled {
                local_mod_id: "mod-1".into(),
            }
        );
        assert_eq!(
            resolve_one_click_route(Some(20), Some("mod-1"), Some(10)),
            OneClickRouteDecision::UpdateExisting {
                local_mod_id: "mod-1".into(),
            }
        );
    }
}
