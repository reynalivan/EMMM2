use crate::shared::errors::AppError;

/// Strict parser accepting GameBanana mod URLs (`https://gamebanana.com/mods/<id>` or `/m/<id>`)
/// or pure positive numeric mod IDs. Rejects insecure schemes, credentials, and non-GameBanana hosts.
pub fn parse_gamebanana_mod_url(raw: &str) -> Result<u64, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "Enter a GameBanana mod URL or numeric mod ID".to_string(),
        ));
    }

    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        let id = trimmed
            .parse::<u64>()
            .map_err(|_| AppError::Validation("Invalid numeric GameBanana mod ID".to_string()))?;
        if id == 0 {
            return Err(AppError::Validation(
                "GameBanana mod ID must be greater than zero".to_string(),
            ));
        }
        return Ok(id);
    }

    let parsed = ::url::Url::parse(trimmed)
        .map_err(|err| AppError::Validation(format!("Invalid GameBanana URL: {err}")))?;
    if parsed.scheme() != "https" {
        return Err(AppError::Security(
            "Only HTTPS GameBanana URLs are supported".to_string(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::Security(
            "Credentials in GameBanana URLs are not allowed".to_string(),
        ));
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Validation("GameBanana URL is missing host".to_string()))?
        .to_ascii_lowercase();
    if host != "gamebanana.com" && host != "www.gamebanana.com" {
        return Err(AppError::Validation(
            "URL host must be gamebanana.com or www.gamebanana.com".to_string(),
        ));
    }

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|iter| iter.filter(|seg| !seg.is_empty()).collect())
        .unwrap_or_default();
    let id_str = match segments.as_slice() {
        ["mods", id, ..] if is_valid_gb_segment(id) => *id,
        ["m", id, ..] if is_valid_gb_segment(id) => *id,
        _ => {
            return Err(AppError::Validation(
                "URL must point to a GameBanana mod page (/mods/<id>)".to_string(),
            ));
        }
    };

    let id = id_str
        .parse::<u64>()
        .map_err(|_| AppError::Validation("Invalid GameBanana mod ID in URL".to_string()))?;
    if id == 0 {
        return Err(AppError::Validation(
            "GameBanana mod ID must be greater than zero".to_string(),
        ));
    }
    Ok(id)
}

fn is_valid_gb_segment(segment: &str) -> bool {
    !segment.is_empty() && segment.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::parse_gamebanana_mod_url;

    #[test]
    fn parses_numeric_and_https_gamebanana_mod_urls() {
        assert_eq!(parse_gamebanana_mod_url("512345").unwrap(), 512345);
        assert_eq!(
            parse_gamebanana_mod_url("https://gamebanana.com/mods/512345").unwrap(),
            512345
        );
        assert_eq!(
            parse_gamebanana_mod_url("https://www.gamebanana.com/mods/600123?post=9#files")
                .unwrap(),
            600123
        );
        assert_eq!(
            parse_gamebanana_mod_url("https://gamebanana.com/m/42").unwrap(),
            42
        );
    }

    #[test]
    fn rejects_insecure_non_gb_and_invalid_urls() {
        assert!(parse_gamebanana_mod_url("").is_err());
        assert!(parse_gamebanana_mod_url("0").is_err());
        assert!(parse_gamebanana_mod_url("http://gamebanana.com/mods/512345").is_err());
        assert!(parse_gamebanana_mod_url("https://evil.example/mods/512345").is_err());
        assert!(parse_gamebanana_mod_url("https://gamebanana.com/tools/123").is_err());
        assert!(parse_gamebanana_mod_url("https://user@gamebanana.com/mods/123").is_err());
        assert!(parse_gamebanana_mod_url("javascript:alert(1)").is_err());
    }
}
