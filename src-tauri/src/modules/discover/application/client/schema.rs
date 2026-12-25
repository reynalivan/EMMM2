use crate::modules::discover::domain::{
    map_gb_category_to_stable, sanitize_rich_html, DiscoverAlternateSourceDto, DiscoverCategoryDto,
    DiscoverCommentDto, DiscoverCreditGroupDto, DiscoverFileEntryDto, DiscoverLicenseChecklistDto,
    DiscoverModSummaryDto, DiscoverRequirementDto,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(super) struct RawGbImage {
    #[serde(rename = "_sBaseUrl")]
    pub(super) base_url: Option<String>,
    #[serde(rename = "_sFile")]
    pub(super) file: Option<String>,
    #[serde(rename = "_sFile530")]
    pub(super) file_530: Option<String>,
    #[serde(rename = "_sFile220")]
    pub(super) file_220: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawGbPreviewMedia {
    #[serde(rename = "_aImages")]
    pub(super) images: Option<Vec<RawGbImage>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawGbSubmitter {
    #[serde(rename = "_idRow")]
    pub(super) id_row: Option<u64>,
    #[serde(rename = "_sName")]
    pub(super) name: Option<String>,
    #[serde(rename = "_sProfileUrl")]
    pub(super) profile_url: Option<String>,
    #[serde(rename = "_sAvatarUrl")]
    pub(super) avatar_url: Option<String>,
    #[serde(rename = "_sHdAvatarUrl")]
    pub(super) hd_avatar_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawGbNameHolder {
    #[serde(rename = "_sName")]
    pub(super) name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawGbFile {
    #[serde(rename = "_idRow")]
    pub(super) id_row: Option<u64>,
    #[serde(rename = "_sFile")]
    pub(super) file: Option<String>,
    #[serde(rename = "_nFilesize")]
    pub(super) filesize: Option<u64>,
    #[serde(rename = "_sDownloadUrl")]
    pub(super) download_url: Option<String>,
    #[serde(rename = "_nDownloadCount")]
    pub(super) download_count: Option<u64>,
    #[serde(rename = "_sMd5Checksum")]
    pub(super) md5: Option<String>,
    #[serde(rename = "_sAvResult")]
    pub(super) av_result: Option<String>,
    #[serde(rename = "_tsDateAdded")]
    pub(super) date_added: Option<u64>,
    #[serde(rename = "_sDescription")]
    pub(super) description: Option<String>,
    #[serde(rename = "_sVersion")]
    pub(super) version: Option<String>,
    #[serde(rename = "_bIsArchived")]
    pub(super) is_archived: Option<bool>,
    #[serde(rename = "_bHasContents")]
    pub(super) has_contents: Option<bool>,
    #[serde(rename = "_sAnalysisResult")]
    pub(super) analysis_result: Option<String>,
    #[serde(rename = "_sAnalysisResultVerbose")]
    pub(super) analysis_verbose: Option<String>,
    #[serde(rename = "_bContainsExe")]
    pub(super) contains_exe: Option<bool>,
    #[serde(rename = "_aAnalysisWarnings")]
    pub(super) analysis_warnings: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawGbRecord {
    #[serde(rename = "_idRow")]
    pub(super) id_row: Option<u64>,
    #[serde(rename = "_sModelName")]
    pub(super) model_name: Option<String>,
    #[serde(rename = "_sName")]
    pub(super) name: Option<String>,
    #[serde(rename = "_sProfileUrl")]
    pub(super) profile_url: Option<String>,
    #[serde(rename = "_aPreviewMedia")]
    pub(super) preview_media: Option<RawGbPreviewMedia>,
    #[serde(rename = "_aSubmitter")]
    pub(super) submitter: Option<RawGbSubmitter>,
    #[serde(rename = "_aRootCategory")]
    pub(super) root_category: Option<RawGbNameHolder>,
    #[serde(rename = "_aCategory")]
    pub(super) category: Option<RawGbNameHolder>,
    #[serde(rename = "_nLikeCount")]
    pub(super) like_count: Option<u64>,
    #[serde(rename = "_nViewCount")]
    pub(super) view_count: Option<u64>,
    #[serde(rename = "_nPostCount")]
    pub(super) post_count: Option<u64>,
    #[serde(rename = "_nDownloadCount")]
    pub(super) download_count: Option<u64>,
    #[serde(rename = "_tsDateAdded")]
    pub(super) date_added: Option<u64>,
    #[serde(rename = "_tsDateModified")]
    pub(super) date_modified: Option<u64>,
    #[serde(rename = "_tsDateUpdated")]
    pub(super) date_updated: Option<u64>,
    #[serde(rename = "_bHasContentRatings")]
    pub(super) has_content_ratings: Option<bool>,
    #[serde(rename = "_bIsNsfw")]
    pub(super) is_nsfw: Option<bool>,
    #[serde(rename = "_bIsObsolete")]
    pub(super) is_obsolete: Option<bool>,
    #[serde(rename = "_bWasFeatured")]
    pub(super) was_featured: Option<bool>,
    #[serde(rename = "_bHasFiles")]
    pub(super) has_files: Option<bool>,
    #[serde(rename = "_bHasUpdates")]
    pub(super) has_updates: Option<bool>,
    #[serde(rename = "_nUpdatesCount")]
    pub(super) updates_count: Option<u64>,
    #[serde(rename = "_sVersion")]
    pub(super) version: Option<String>,
    #[serde(rename = "_sText")]
    pub(super) text: Option<String>,
    #[serde(rename = "_aTags")]
    pub(super) tags: Option<serde_json::Value>,
    #[serde(rename = "_aCredits")]
    pub(super) credits: Option<serde_json::Value>,
    #[serde(rename = "_aAlternateFileSources")]
    pub(super) alternate_file_sources: Option<serde_json::Value>,
    #[serde(rename = "_aRequirements")]
    pub(super) requirements: Option<serde_json::Value>,
    #[serde(rename = "_aLicenseChecklist")]
    pub(super) license_checklist: Option<serde_json::Value>,
    #[serde(rename = "_aEmbeddables")]
    pub(super) embeddables: Option<serde_json::Value>,
    #[serde(rename = "_nSubscriberCount")]
    pub(super) subscriber_count: Option<u64>,
    #[serde(rename = "_nThanksCount")]
    pub(super) thanks_count: Option<u64>,
    #[serde(rename = "_bIsWithheld")]
    pub(super) is_withheld: Option<bool>,
    #[serde(rename = "_bIsTrashed")]
    pub(super) is_trashed: Option<bool>,
    #[serde(rename = "_aFiles")]
    pub(super) files: Option<Vec<RawGbFile>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawPostPoster {
    #[serde(rename = "_sName")]
    pub(super) name: Option<String>,
    #[serde(rename = "_sAvatarUrl")]
    pub(super) avatar_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawPostRecord {
    #[serde(rename = "_idRow")]
    pub(super) id_row: Option<u64>,
    #[serde(rename = "_tsDateAdded")]
    pub(super) date_added: Option<u64>,
    #[serde(rename = "_iPinLevel")]
    pub(super) pin_level: Option<i64>,
    #[serde(rename = "_nStampScore")]
    pub(super) stamp_score: Option<i64>,
    #[serde(rename = "_aLabels")]
    pub(super) labels: Option<Vec<String>>,
    #[serde(rename = "_sText")]
    pub(super) text: Option<String>,
    #[serde(rename = "_aPoster")]
    pub(super) poster: Option<RawPostPoster>,
    #[serde(rename = "_nReplyCount")]
    pub(super) reply_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawPostsResponse {
    #[serde(rename = "_aRecords")]
    pub(super) records: Option<Vec<RawPostRecord>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawFileDetailResponse {
    #[serde(rename = "_aArchiveFileTree")]
    pub(super) archive_file_tree: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawUpdateRecord {
    #[serde(rename = "_sName")]
    pub(super) name: Option<String>,
    #[serde(rename = "_sVersion")]
    pub(super) version: Option<String>,
    #[serde(rename = "_tsDateAdded")]
    pub(super) date_added: Option<u64>,
    #[serde(rename = "_sText")]
    pub(super) text: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawUpdatesResponse {
    #[serde(rename = "_aRecords")]
    pub(super) records: Option<Vec<RawUpdateRecord>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawGbCategory {
    #[serde(rename = "_idRow")]
    pub(super) id_row: Option<u64>,
    #[serde(rename = "_sName")]
    pub(super) name: Option<String>,
    #[serde(rename = "_nItemCount")]
    pub(super) item_count: Option<u64>,
    #[serde(rename = "_nCategoryCount")]
    pub(super) category_count: Option<u64>,
    #[serde(rename = "_sUrl")]
    pub(super) url: Option<String>,
    #[serde(rename = "_sIconUrl")]
    pub(super) icon_url: Option<String>,
    #[serde(rename = "_bIsObsolete")]
    pub(super) is_obsolete: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawGameProfilePage {
    #[serde(rename = "_aModRootCategories")]
    pub(super) mod_root_categories: Option<Vec<RawGbCategory>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawFeedMetadata {
    #[serde(rename = "_nRecordCount")]
    pub(super) record_count: Option<u64>,
    #[serde(rename = "_bIsComplete")]
    pub(super) is_complete: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawFeedResponse {
    #[serde(rename = "_aRecords")]
    pub(super) records: Option<Vec<RawGbRecord>>,
    #[serde(rename = "_aMetadata")]
    pub(super) metadata: Option<RawFeedMetadata>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawDownloadPage {
    #[serde(rename = "_aFiles")]
    pub(super) files: Option<Vec<RawGbFile>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawAuthorMatch {
    pub(super) id: Option<u64>,
    pub(super) name: Option<String>,
    pub(super) avatar: Option<String>,
}

fn is_trashed_post(labels: &[String], body_html: &str) -> bool {
    if labels
        .iter()
        .any(|label| label.trim().eq_ignore_ascii_case("trashed"))
    {
        return true;
    }
    let mut plain = String::with_capacity(body_html.len());
    let mut in_tag = false;
    for ch in body_html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                plain.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => plain.push(ch),
            _ => {}
        }
    }
    let normalized = plain
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    normalized == "[trashed]" || normalized == "trashed"
}

pub(super) fn map_post_record(p: RawPostRecord) -> Option<DiscoverCommentDto> {
    let body_html = p
        .text
        .as_deref()
        .map(sanitize_rich_html)
        .filter(|s| !s.is_empty())?;
    let labels = p.labels.unwrap_or_default();
    if is_trashed_post(&labels, &body_html) {
        return None;
    }
    Some(DiscoverCommentDto {
        id: p.id_row.unwrap_or(0),
        author_name: p
            .poster
            .as_ref()
            .and_then(|u| u.name.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Member".to_string()),
        author_avatar: p
            .poster
            .and_then(|u| u.avatar_url)
            .filter(|u| u.starts_with("https://")),
        labels,
        is_pinned: p.pin_level.unwrap_or(0) > 0,
        stamp_score: p.stamp_score.unwrap_or(0),
        date_added: p.date_added.unwrap_or(0),
        reply_count: p.reply_count.unwrap_or(0),
        body_html,
    })
}

pub(super) fn extract_images(raw: &RawGbRecord, prefer_full: bool) -> Vec<String> {
    let Some(imgs) = raw.preview_media.as_ref().and_then(|pm| pm.images.as_ref()) else {
        return Vec::new();
    };
    let mut urls = Vec::with_capacity(imgs.len());
    for img in imgs {
        let Some(base) = img.base_url.as_deref() else {
            continue;
        };
        let file = if prefer_full {
            img.file
                .as_deref()
                .or(img.file_530.as_deref())
                .or(img.file_220.as_deref())
        } else {
            img.file_530
                .as_deref()
                .or(img.file.as_deref())
                .or(img.file_220.as_deref())
        };
        if let Some(f) = file {
            urls.push(format!("{base}/{f}"));
        }
    }
    urls
}

pub(super) fn extract_tags(value: Option<&serde_json::Value>) -> Vec<String> {
    let Some(items) = value.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut tags = Vec::new();
    for item in items {
        let candidate = item
            .as_str()
            .map(str::trim)
            .or_else(|| {
                item.get("_sTitle")
                    .or_else(|| item.get("_sName"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
            })
            .filter(|s| !s.is_empty());
        if let Some(tag) = candidate {
            if !tags
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(tag))
            {
                tags.push(tag.to_string());
            }
        }
    }
    tags
}

pub(super) fn extract_credits(value: Option<&serde_json::Value>) -> Vec<DiscoverCreditGroupDto> {
    let Some(groups) = value.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for group in groups {
        let group_name = group
            .get("_sGroupName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Contributors")
            .to_string();
        let authors = group
            .get("_aAuthors")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|author| {
                        author
                            .get("_sName")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned)
                    })
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        if !authors.is_empty() {
            result.push(DiscoverCreditGroupDto {
                group_name,
                authors,
            });
        }
    }
    result
}

pub(super) fn extract_alternate_sources(
    value: Option<&serde_json::Value>,
) -> Vec<DiscoverAlternateSourceDto> {
    let Some(entries) = value.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        let raw_url = entry
            .get("url")
            .or_else(|| entry.get("_sUrl"))
            .and_then(|v| v.as_str())
            .map(str::trim);
        let Some(url) = raw_url.filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        else {
            continue;
        };
        let description = entry
            .get("description")
            .or_else(|| entry.get("_sDescription"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        out.push(DiscoverAlternateSourceDto {
            url: url.to_string(),
            description,
        });
    }
    out
}

pub(super) fn extract_requirements(
    value: Option<&serde_json::Value>,
) -> Vec<DiscoverRequirementDto> {
    let Some(entries) = value.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        if let Some(pair) = entry.as_array() {
            let Some(name) = pair
                .first()
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let url = pair
                .get(1)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                .map(ToOwned::to_owned);
            let gb_item_id = url
                .as_deref()
                .and_then(|u| crate::modules::discover::domain::parse_gamebanana_mod_url(u).ok());
            out.push(DiscoverRequirementDto {
                name: name.to_string(),
                url,
                gb_item_id,
            });
        } else if let Some(obj) = entry.as_object() {
            let Some(name) = obj
                .get("_sName")
                .or_else(|| obj.get("name"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let url = obj
                .get("_sUrl")
                .or_else(|| obj.get("url"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                .map(ToOwned::to_owned);
            let gb_item_id = url
                .as_deref()
                .and_then(|u| crate::modules::discover::domain::parse_gamebanana_mod_url(u).ok());
            out.push(DiscoverRequirementDto {
                name: name.to_string(),
                url,
                gb_item_id,
            });
        }
    }
    out
}

pub(super) fn extract_license_checklist(
    value: Option<&serde_json::Value>,
) -> Option<DiscoverLicenseChecklistDto> {
    let obj = value?.as_object()?;
    let read_list = |key: &str| -> Vec<String> {
        obj.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let checklist = DiscoverLicenseChecklistDto {
        yes: read_list("yes"),
        ask: read_list("ask"),
        no: read_list("no"),
    };
    if checklist.yes.is_empty() && checklist.ask.is_empty() && checklist.no.is_empty() {
        None
    } else {
        Some(checklist)
    }
}

fn collect_https_urls(value: &serde_json::Value, out: &mut Vec<String>) {
    if out.len() >= 12 {
        return;
    }
    match value {
        serde_json::Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.starts_with("https://")
                && !trimmed.contains("images.gamebanana.com")
                && !out.iter().any(|u| u == trimmed)
            {
                out.push(trimmed.to_string());
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_https_urls(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                if k == "_sSrcUrl" || k == "_sUrl" || k == "url" || v.is_object() || v.is_array() {
                    collect_https_urls(v, out);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn extract_embed_urls(value: Option<&serde_json::Value>) -> Vec<String> {
    let mut urls = Vec::new();
    if let Some(val) = value {
        collect_https_urls(val, &mut urls);
    }
    urls
}

fn flatten_archive_tree_inner(value: &serde_json::Value, prefix: &str, out: &mut Vec<String>) {
    const MAX_ENTRIES: usize = 300;
    if out.len() >= MAX_ENTRIES {
        return;
    }
    match value {
        serde_json::Value::String(name) => {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                let path = if prefix.is_empty() {
                    trimmed.to_string()
                } else {
                    format!("{prefix}/{trimmed}")
                };
                out.push(path);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                flatten_archive_tree_inner(item, prefix, out);
                if out.len() >= MAX_ENTRIES {
                    break;
                }
            }
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for key in keys {
                let next_prefix = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}/{key}")
                };
                if let Some(child) = map.get(key) {
                    if child.is_null() {
                        out.push(next_prefix);
                    } else {
                        flatten_archive_tree_inner(child, &next_prefix, out);
                    }
                }
                if out.len() >= MAX_ENTRIES {
                    break;
                }
            }
        }
        _ => {}
    }
}

pub(super) fn flatten_archive_file_tree(value: Option<&serde_json::Value>) -> Vec<String> {
    let Some(val) = value else {
        return Vec::new();
    };
    let mut out = Vec::new();
    flatten_archive_tree_inner(val, "", &mut out);
    out
}

pub(super) fn map_mod_summary(
    raw: &RawGbRecord,
    prefer_full_images: bool,
) -> DiscoverModSummaryDto {
    let id = raw.id_row.unwrap_or(0);
    let images = extract_images(raw, prefer_full_images);
    let thumbnail_url = images.first().cloned();
    let root_name = raw
        .root_category
        .as_ref()
        .and_then(|c| c.name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let sub_name = raw
        .category
        .as_ref()
        .and_then(|c| c.name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let category_name = root_name.or(sub_name).unwrap_or("Mods").to_string();
    let subcategory_name = sub_name
        .filter(|s| !s.eq_ignore_ascii_case(&category_name))
        .map(ToOwned::to_owned);
    let mapped_category = map_gb_category_to_stable(&category_name).to_string();
    let date_added = raw.date_added.unwrap_or(0);
    let date_modified = raw.date_modified.unwrap_or(date_added);
    let date_updated = raw.date_updated.unwrap_or(date_modified);

    DiscoverModSummaryDto {
        id,
        name: raw
            .name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Untitled Mod".to_string()),
        profile_url: raw
            .profile_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("https://gamebanana.com/mods/{id}")),
        thumbnail_url,
        images,
        author_name: raw
            .submitter
            .as_ref()
            .and_then(|s| s.name.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Unknown Creator".to_string()),
        author_avatar: raw
            .submitter
            .as_ref()
            .and_then(|s| s.avatar_url.clone().or_else(|| s.hd_avatar_url.clone())),
        author_id: raw.submitter.as_ref().and_then(|s| s.id_row),
        author_url: raw
            .submitter
            .as_ref()
            .and_then(|s| s.profile_url.clone())
            .filter(|u| u.starts_with("https://")),
        category_name,
        subcategory_name,
        mapped_category,
        like_count: raw.like_count.unwrap_or(0),
        view_count: raw.view_count.unwrap_or(0),
        post_count: raw.post_count.unwrap_or(0),
        download_count: raw.download_count,
        date_added,
        date_modified,
        date_updated,
        is_nsfw: raw.is_nsfw.unwrap_or(false) || raw.has_content_ratings.unwrap_or(false),
        is_obsolete: raw.is_obsolete.unwrap_or(false),
        was_featured: raw.was_featured.unwrap_or(false),
        has_files: raw.has_files.unwrap_or(true),
        version: raw.version.clone().filter(|v| !v.trim().is_empty()),
    }
}

pub(super) fn map_files(mod_id: u64, raw_files: &[RawGbFile]) -> Vec<DiscoverFileEntryDto> {
    raw_files
        .iter()
        .map(|f| {
            let file_id = f.id_row.unwrap_or(0);
            DiscoverFileEntryDto {
                id: file_id,
                file_name: f
                    .file
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("mod_{mod_id}.zip")),
                filesize: f.filesize.unwrap_or(0),
                download_url: f
                    .download_url
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("https://gamebanana.com/dl/{file_id}")),
                download_count: f.download_count.unwrap_or(0),
                md5: f.md5.clone().filter(|s| !s.trim().is_empty()),
                av_result: f.av_result.clone(),
                date_added: f.date_added.unwrap_or(0),
                description: f
                    .description
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned),
                version: f
                    .version
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned),
                is_archived: f.is_archived.unwrap_or(false),
                has_contents: f.has_contents.unwrap_or(false),
                analysis_result: f.analysis_result.clone(),
                analysis_verbose: f.analysis_verbose.clone(),
                contains_exe: f.contains_exe.unwrap_or(false),
                analysis_warnings: f
                    .analysis_warnings
                    .clone()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|w| w.trim().to_string())
                    .filter(|w| !w.is_empty())
                    .collect(),
            }
        })
        .collect()
}

pub(super) fn map_raw_categories(
    raw: Vec<RawGbCategory>,
    parent_id: Option<u64>,
) -> Vec<DiscoverCategoryDto> {
    raw.into_iter()
        .filter(|c| !c.is_obsolete.unwrap_or(false))
        .filter_map(|c| {
            let id = c.id_row?;
            if id == 0 {
                return None;
            }
            let name = c.name.unwrap_or_else(|| "Category".to_string());
            let mapped_category = map_gb_category_to_stable(&name).to_string();
            Some(DiscoverCategoryDto {
                id,
                name,
                mapped_category,
                item_count: c.item_count.unwrap_or(0),
                url: c.url,
                icon_url: c.icon_url.filter(|u| u.starts_with("https://")),
                subcategory_count: c.category_count.unwrap_or(0),
                parent_id,
            })
        })
        .collect()
}

pub(super) fn parse_feed_records(records: Vec<RawGbRecord>) -> Vec<DiscoverModSummaryDto> {
    records
        .iter()
        .filter(|rec| {
            rec.model_name
                .as_deref()
                .is_none_or(|m| m.eq_ignore_ascii_case("Mod"))
        })
        .map(|rec| map_mod_summary(rec, false))
        .filter(|m| m.id > 0)
        .collect()
}
