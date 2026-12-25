pub mod archive_match;
pub mod html_sanitize;
pub mod update;
pub mod update_policy;
pub mod url;
pub use archive_match::*;
pub use html_sanitize::sanitize_rich_html;
pub use update::*;
pub use update_policy::*;
pub use url::parse_gamebanana_mod_url;

use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverAuthorMatchDto {
    #[specta(type = f64)]
    pub id: u64,
    pub name: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverCategoryDto {
    #[specta(type = f64)]
    pub id: u64,
    pub name: String,
    pub mapped_category: String,
    #[specta(type = f64)]
    pub item_count: u64,
    pub url: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    #[specta(type = f64)]
    pub subcategory_count: u64,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub parent_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverRequirementDto {
    pub name: String,
    pub url: Option<String>,
    #[serde(default)]
    #[specta(optional, type = f64)]
    pub gb_item_id: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct DiscoverLicenseChecklistDto {
    #[serde(default)]
    pub yes: Vec<String>,
    #[serde(default)]
    pub ask: Vec<String>,
    #[serde(default)]
    pub no: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverCommentDto {
    #[specta(type = f64)]
    pub id: u64,
    pub author_name: String,
    pub author_avatar: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub is_pinned: bool,
    pub stamp_score: i64,
    #[specta(type = f64)]
    pub date_added: u64,
    #[serde(default)]
    #[specta(type = f64)]
    pub reply_count: u64,
    pub body_html: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverModBackupDto {
    pub backup_id: String,
    pub mod_id: String,
    pub mod_name: String,
    pub original_folder_name: String,
    pub backup_path: String,
    pub previous_version: Option<String>,
    #[specta(type = Option<f64>)]
    pub gb_item_id: Option<u64>,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverModRestoreResultDto {
    pub mod_id: String,
    pub mod_name: String,
    pub restored_folder_path: String,
    pub restored_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct UpdateCarryoverOptions {
    pub preserve_info_json: bool,
    pub preserve_custom_preview: bool,
    pub preserve_ini_keybinds: bool,
}

impl Default for UpdateCarryoverOptions {
    fn default() -> Self {
        Self {
            preserve_info_json: true,
            preserve_custom_preview: true,
            preserve_ini_keybinds: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct UpdateCarryoverSummaryDto {
    pub preserved_info_json: bool,
    pub preserved_custom_preview: bool,
    pub carried_ini_keybinds: u32,
    pub skipped_ini_conflicts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModGbLinkDto {
    pub game_id: String,
    pub mod_path_key: String,
    #[specta(type = Option<f64>)]
    pub gb_item_id: Option<u64>,
    #[specta(type = Option<f64>)]
    pub gb_file_id: Option<u64>,
    pub profile_url: Option<String>,
    pub source: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverModUpdateResultDto {
    pub mod_id: String,
    pub mod_name: String,
    pub backup_path: Option<String>,
    pub updated_version: Option<String>,
    #[specta(type = f64)]
    pub updated_file_id: u64,
    pub updated_file_name: String,
    #[serde(default)]
    #[specta(optional)]
    pub carryover: Option<UpdateCarryoverSummaryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverAlternateSourceDto {
    pub url: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverCreditGroupDto {
    pub group_name: String,
    pub authors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverUpdateEntryDto {
    pub title: String,
    pub version: Option<String>,
    #[specta(type = f64)]
    pub date_added: u64,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverModSummaryDto {
    #[specta(type = f64)]
    pub id: u64,
    pub name: String,
    pub profile_url: String,
    pub thumbnail_url: Option<String>,
    pub images: Vec<String>,
    pub author_name: String,
    pub author_avatar: Option<String>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub author_id: Option<u64>,
    #[serde(default)]
    pub author_url: Option<String>,
    pub category_name: String,
    #[serde(default)]
    pub subcategory_name: Option<String>,
    pub mapped_category: String,
    #[specta(type = f64)]
    pub like_count: u64,
    #[specta(type = f64)]
    pub view_count: u64,
    #[specta(type = f64)]
    pub post_count: u64,
    #[specta(type = Option<f64>)]
    #[serde(default)]
    pub download_count: Option<u64>,
    #[specta(type = f64)]
    pub date_added: u64,
    #[specta(type = f64)]
    pub date_modified: u64,
    #[specta(type = f64)]
    #[serde(default)]
    pub date_updated: u64,
    pub is_nsfw: bool,
    #[serde(default)]
    pub is_obsolete: bool,
    pub was_featured: bool,
    pub has_files: bool,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverFileEntryDto {
    #[specta(type = f64)]
    pub id: u64,
    pub file_name: String,
    #[specta(type = f64)]
    pub filesize: u64,
    pub download_url: String,
    #[specta(type = f64)]
    pub download_count: u64,
    pub md5: Option<String>,
    pub av_result: Option<String>,
    #[specta(type = f64)]
    pub date_added: u64,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub is_archived: bool,
    #[serde(default)]
    pub has_contents: bool,
    #[serde(default)]
    pub analysis_result: Option<String>,
    #[serde(default)]
    pub analysis_verbose: Option<String>,
    #[serde(default)]
    pub contains_exe: bool,
    #[serde(default)]
    pub analysis_warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverModDetailDto {
    #[specta(type = f64)]
    pub id: u64,
    pub name: String,
    pub profile_url: String,
    pub thumbnail_url: Option<String>,
    pub images: Vec<String>,
    pub author_name: String,
    pub author_avatar: Option<String>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub author_id: Option<u64>,
    #[serde(default)]
    pub author_url: Option<String>,
    pub category_name: String,
    #[serde(default)]
    pub subcategory_name: Option<String>,
    pub mapped_category: String,
    #[specta(type = f64)]
    pub like_count: u64,
    #[specta(type = f64)]
    pub view_count: u64,
    #[specta(type = f64)]
    pub post_count: u64,
    #[specta(type = Option<f64>)]
    #[serde(default)]
    pub download_count: Option<u64>,
    #[specta(type = f64)]
    pub date_added: u64,
    #[specta(type = f64)]
    pub date_modified: u64,
    #[specta(type = f64)]
    #[serde(default)]
    pub date_updated: u64,
    pub is_nsfw: bool,
    #[serde(default)]
    pub is_obsolete: bool,
    pub was_featured: bool,
    pub has_files: bool,
    pub version: Option<String>,
    pub description_lines: Vec<String>,
    #[serde(default)]
    pub description_html: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub alternate_sources: Vec<DiscoverAlternateSourceDto>,
    #[serde(default)]
    pub requirements: Vec<DiscoverRequirementDto>,
    #[serde(default)]
    pub license_checklist: Option<DiscoverLicenseChecklistDto>,
    #[serde(default)]
    pub embed_urls: Vec<String>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub subscriber_count: Option<u64>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub thanks_count: Option<u64>,
    #[serde(default)]
    pub is_withheld: bool,
    #[serde(default)]
    pub is_trashed: bool,
    #[serde(default)]
    pub credits: Vec<DiscoverCreditGroupDto>,
    #[serde(default)]
    pub updates: Vec<DiscoverUpdateEntryDto>,
    #[serde(default)]
    pub comments: Vec<DiscoverCommentDto>,
    pub files: Vec<DiscoverFileEntryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverFeedRequest {
    pub game_id: String,
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    pub sort: Option<String>,
    #[specta(type = Option<f64>)]
    pub category_id: Option<u64>,
    pub search: Option<String>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub author_id: Option<u64>,
    #[serde(default)]
    pub featured_only: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverFeedResponse {
    pub items: Vec<DiscoverModSummaryDto>,
    #[specta(type = f64)]
    pub total: u64,
    pub page: u32,
    pub is_complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DiscoverDownloadRequest {
    pub game_id: String,
    #[specta(type = f64)]
    pub mod_id: u64,
    #[specta(type = f64)]
    pub file_id: u64,
    pub download_url: String,
    pub file_name: String,
    pub mod_name: String,
    pub author_name: Option<String>,
    pub category_name: Option<String>,
    pub thumbnail_url: Option<String>,
    pub preferred_object_id: Option<String>,
    #[serde(default)]
    pub file_md5: Option<String>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub date_added: Option<u64>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub date_modified: Option<u64>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub replaces_mod_id: Option<String>,
    #[serde(default)]
    #[specta(optional, type = Option<f64>)]
    pub expected_file_size: Option<u64>,
}

/// Deterministic mapping from GameBanana root category names to EMMM2 `StableCategory`.
pub fn map_gb_category_to_stable(category_name: &str) -> &'static str {
    let lower = category_name.to_ascii_lowercase();
    if lower.contains("weapon") || lower.contains("equipment") {
        return "Weapon";
    }
    if lower.contains("skin")
        || lower.contains("character")
        || lower.contains("costume")
        || lower.contains("outfit")
        || lower.contains("model")
    {
        return "Character";
    }
    if lower == "ui"
        || lower.contains("gui")
        || lower.contains("hud")
        || lower.contains("interface")
        || lower.contains("menu")
        || lower.contains("icon")
    {
        return "UI";
    }
    "Other"
}

pub use crate::platform::net::is_disallowed_ip;

/// Returns true when `host` matches GameBanana's download hosts
/// (`gamebanana.com`, `www.gamebanana.com`, `files.gamebanana.com`,
/// `dl.gamebanana.com`, or `filecache<digits>.gamebanana.com`).
pub fn is_allowed_gamebanana_download_host(host: &str) -> bool {
    let lower = crate::platform::net::normalize_host(host).to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "gamebanana.com" | "www.gamebanana.com" | "files.gamebanana.com" | "dl.gamebanana.com"
    ) {
        return true;
    }
    lower
        .strip_prefix("filecache")
        .and_then(|rest| rest.strip_suffix(".gamebanana.com"))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Returns true when `host` is `gamebanana.com` or a subdomain of `gamebanana.com`.
pub fn is_allowed_gamebanana_image_host(host: &str) -> bool {
    let lower = crate::platform::net::normalize_host(host).to_ascii_lowercase();
    lower == "gamebanana.com" || lower.ends_with(".gamebanana.com")
}

/// Validate that an external GameBanana URL uses HTTPS on port 443 without
/// embedded credentials and targets a public host.
pub fn validate_gamebanana_https_url(raw: &str) -> Result<String, AppError> {
    let parsed = ::url::Url::parse(raw.trim())
        .map_err(|err| AppError::Validation(format!("Invalid URL: {err}")))?;
    if parsed.scheme() != "https" {
        return Err(AppError::Security(
            "Only HTTPS URLs are permitted for GameBanana resources".to_string(),
        ));
    }
    if !matches!(parsed.port(), None | Some(443)) {
        return Err(AppError::Security(
            "Non-443 ports are not permitted for GameBanana resources".to_string(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::Security(
            "Embedded credentials are not permitted in GameBanana URLs".to_string(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Validation("URL is missing host".to_string()))?;
    let host_unbracketed = crate::platform::net::normalize_host(host).to_ascii_lowercase();
    if host_unbracketed == "localhost"
        || host_unbracketed.ends_with(".localhost")
        || host_unbracketed.ends_with(".local")
    {
        return Err(AppError::Security(
            "Localhost URLs are not permitted".to_string(),
        ));
    }
    if let Ok(ip) = host_unbracketed.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err(AppError::Security(
                "Private or loopback IP URLs are not permitted".to_string(),
            ));
        }
    }
    Ok(parsed.to_string())
}

/// Validate a GameBanana download/redirect URL (HTTPS:443, no userinfo, strict download host allowlist).
pub fn validate_gamebanana_download_url(raw: &str) -> Result<String, AppError> {
    let normalized = validate_gamebanana_https_url(raw)?;
    let parsed = ::url::Url::parse(&normalized)
        .map_err(|err| AppError::Validation(format!("Invalid URL: {err}")))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Validation("URL is missing host".to_string()))?;
    if !is_allowed_gamebanana_download_host(host) {
        return Err(AppError::Security(format!(
            "Disallowed GameBanana download host: {host}"
        )));
    }
    Ok(normalized)
}

/// Validate a GameBanana image/CDN URL (HTTPS:443, no userinfo, `gamebanana.com` or `*.gamebanana.com`).
pub fn validate_gamebanana_image_url(raw: &str) -> Result<String, AppError> {
    let normalized = validate_gamebanana_https_url(raw)?;
    let parsed = ::url::Url::parse(&normalized)
        .map_err(|err| AppError::Validation(format!("Invalid URL: {err}")))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Validation("URL is missing host".to_string()))?;
    if !is_allowed_gamebanana_image_host(host) {
        return Err(AppError::Security(format!(
            "Disallowed GameBanana image host: {host}"
        )));
    }
    Ok(normalized)
}

/// Strip HTML markup from GameBanana `_sText` descriptions into plain-text lines.
pub fn sanitize_description_to_lines(html: &str) -> Vec<String> {
    if html.trim().is_empty() {
        return Vec::new();
    }
    let mut normalized = String::with_capacity(html.len());
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                tag.push(tc);
            }
            let lower = tag.trim().to_ascii_lowercase();
            if lower.starts_with("br")
                || lower.starts_with("/p")
                || lower.starts_with("/div")
                || lower.starts_with("/li")
                || lower.starts_with("/h1")
                || lower.starts_with("/h2")
                || lower.starts_with("/h3")
                || lower.starts_with("/h4")
                || lower.starts_with("/h5")
                || lower.starts_with("/h6")
                || lower.starts_with("/tr")
            {
                normalized.push('\n');
            } else if lower == "li" || lower.starts_with("li ") {
                normalized.push_str("• ");
            }
        } else {
            normalized.push(c);
        }
    }

    let decoded = normalized
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");

    decoded
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        map_gb_category_to_stable, sanitize_description_to_lines, validate_gamebanana_https_url,
    };

    #[test]
    fn maps_gamebanana_categories_to_stable_category() {
        assert_eq!(map_gb_category_to_stable("Skins"), "Character");
        assert_eq!(map_gb_category_to_stable("Character Models"), "Character");
        assert_eq!(map_gb_category_to_stable("Weapon Skins"), "Weapon");
        assert_eq!(map_gb_category_to_stable("UI"), "UI");
        assert_eq!(map_gb_category_to_stable("HUD & Menus"), "UI");
        assert_eq!(map_gb_category_to_stable("Audio"), "Other");
    }

    #[test]
    fn rejects_non_https_and_private_urls() {
        assert!(validate_gamebanana_https_url("http://gamebanana.com/dl/1").is_err());
        assert!(validate_gamebanana_https_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_gamebanana_https_url("https://127.0.0.1/mod.zip").is_err());
        assert!(validate_gamebanana_https_url("https://localhost/mod.zip").is_err());
        assert!(validate_gamebanana_https_url("https://user:pass@gamebanana.com/dl/1").is_err());
        assert!(validate_gamebanana_https_url("https://gamebanana.com:8443/dl/1").is_err());
        assert!(validate_gamebanana_https_url("https://gamebanana.com/dl/123").is_ok());

        assert!(super::validate_gamebanana_download_url("https://gamebanana.com/dl/123").is_ok());
        assert!(
            super::validate_gamebanana_download_url("https://files.gamebanana.com/mods/a.zip")
                .is_ok()
        );
        assert!(
            super::validate_gamebanana_download_url("https://dl.gamebanana.com/mods/a.zip").is_ok()
        );
        assert!(super::validate_gamebanana_download_url(
            "https://filecache12.gamebanana.com/a.zip"
        )
        .is_ok());
        assert!(super::validate_gamebanana_download_url(
            "https://filecache-evil.gamebanana.com/a.zip"
        )
        .is_err());
        assert!(super::validate_gamebanana_download_url("https://evil.example/a.zip").is_err());
        assert!(
            super::validate_gamebanana_download_url("https://images.gamebanana.com/a.zip").is_err()
        );

        assert!(
            super::validate_gamebanana_image_url("https://images.gamebanana.com/img/ss/1.jpg")
                .is_ok()
        );
        assert!(
            super::validate_gamebanana_image_url("https://files.gamebanana.com/img/1.png").is_ok()
        );
        assert!(
            super::validate_gamebanana_image_url("https://evilgamebanana.com/img/1.png").is_err()
        );
        assert!(
            super::validate_gamebanana_image_url("https://images.gamebanana.com:8443/1.png")
                .is_err()
        );
    }

    #[test]
    fn sanitizes_html_description_without_tags() {
        let lines = sanitize_description_to_lines(
            "<p>Line &amp; 1<br/>Line 2</p><ul><li>Item A</li><li>Item B</li></ul>",
        );
        assert_eq!(lines, vec!["Line & 1", "Line 2", "• Item A", "• Item B"]);
    }
}
