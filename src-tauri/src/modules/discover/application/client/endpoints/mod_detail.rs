use super::super::cache::{
    coalesced_fetch, detail_cache, disk_detail_snapshot_path, inflight_details,
    inflight_post_replies, lookup_lru_cache, post_replies_cache, FetchOutcome, DETAIL_CACHE_TTL,
    DETAIL_STALE_TTL,
};
use super::super::rate_limit::{
    api_client, check_upstream_outage_or_rate_limit, classify_reqwest_error, gb_response_error,
    read_gb_json, record_rate_limit_cooldown, wait_for_rate_limit_slot, GB_API_BASE,
};
use super::super::schema::{
    extract_alternate_sources, extract_credits, extract_embed_urls, extract_license_checklist,
    extract_requirements, extract_tags, map_files, map_mod_summary, map_post_record,
    RawAuthorMatch, RawDownloadPage, RawGbRecord, RawPostsResponse, RawUpdatesResponse,
};
use crate::modules::discover::domain::{
    sanitize_description_to_lines, sanitize_rich_html, DiscoverAuthorMatchDto, DiscoverCommentDto,
    DiscoverModDetailDto, DiscoverUpdateEntryDto,
};
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use reqwest::StatusCode;
use std::path::Path;
use std::time::Instant;

pub async fn get_mod_detail(mod_id: u64) -> Result<DiscoverModDetailDto, AppError> {
    get_mod_detail_with_disk(mod_id, None).await
}

pub async fn get_mod_detail_with_disk(
    mod_id: u64,
    cache_root: Option<&Path>,
) -> Result<DiscoverModDetailDto, AppError> {
    let disk_path = cache_root.and_then(|root| disk_detail_snapshot_path(root, mod_id));
    coalesced_fetch(
        inflight_details(),
        mod_id,
        disk_path.as_deref(),
        DETAIL_CACHE_TTL,
        |key| {
            lookup_lru_cache(
                detail_cache(),
                key,
                DETAIL_CACHE_TTL,
                Some(DETAIL_STALE_TTL),
            )
        },
        |key, detail, _| {
            lock(detail_cache()).put(*key, (Instant::now(), detail));
        },
        |stale_fallback| async move {
            let url = format!("{GB_API_BASE}/Mod/{mod_id}/ProfilePage");
            let _permit = match wait_for_rate_limit_slot().await {
                Ok(permit) => permit,
                Err(err) => {
                    if let Some(stale) = stale_fallback {
                        return Ok(FetchOutcome::Stale(stale));
                    }
                    return Err(err);
                }
            };
            let client = api_client()?;
            let res = match client
                .get(&url)
                .header("Accept", "application/json")
                .send()
                .await
            {
                Ok(res) => res,
                Err(err) => {
                    if let Some(stale) = stale_fallback {
                        return Ok(FetchOutcome::Stale(stale));
                    }
                    return Err(classify_reqwest_error("GameBanana detail", &err));
                }
            };

            if let Err(err) = check_upstream_outage_or_rate_limit(&res).await {
                if let Some(stale) = stale_fallback {
                    return Ok(FetchOutcome::Stale(stale));
                }
                return Err(err);
            }

            if res.status() == StatusCode::NOT_FOUND || res.status() == StatusCode::GONE {
                return Err(AppError::NotFound(format!("GameBanana mod #{mod_id}")));
            }

            if !res.status().is_success() {
                if let Some(stale) = stale_fallback {
                    return Ok(FetchOutcome::Stale(stale));
                }
                return Err(
                    gb_response_error(&format!("GameBanana API for mod #{mod_id}"), res).await,
                );
            }

            let raw = read_gb_json::<RawGbRecord>(res, &format!("mod #{mod_id}")).await?;

            // Release the outer semaphore permit before issuing follow-up enrichment calls
            // to prevent self-deadlock when multiple detail fetches overlap.
            drop(_permit);

            let summary = map_mod_summary(&raw, true);
            if summary.id == 0 {
                return Err(AppError::NotFound(format!("GameBanana mod #{mod_id}")));
            }
            let mut files = map_files(mod_id, raw.files.as_deref().unwrap_or(&[]));
            let need_dl_page = files.is_empty() && summary.has_files;
            let need_updates = raw.has_updates == Some(true) || raw.updates_count.unwrap_or(0) > 0;
            let need_posts = summary.post_count > 0;

            let dl_fut = async {
                if !need_dl_page {
                    return None;
                }
                let _dl_permit = wait_for_rate_limit_slot().await.ok()?;
                let dl_url = format!("{GB_API_BASE}/Mod/{mod_id}/DownloadPage");
                let dl_res = client
                    .get(&dl_url)
                    .header("Accept", "application/json")
                    .send()
                    .await
                    .ok()?;
                if dl_res.status() == StatusCode::TOO_MANY_REQUESTS {
                    let _ = record_rate_limit_cooldown(dl_res.headers()).await;
                    return None;
                }
                if !dl_res.status().is_success() {
                    return None;
                }
                let dl_page = dl_res.json::<RawDownloadPage>().await.ok()?;
                dl_page.files.map(|raw_files| map_files(mod_id, &raw_files))
            };

            let updates_fut = async {
                if !need_updates {
                    return Vec::new();
                }
                let Some(_upd_permit) = wait_for_rate_limit_slot().await.ok() else {
                    return Vec::new();
                };
                let upd_url = format!("{GB_API_BASE}/Mod/{mod_id}/Updates?_nPage=1&_nPerpage=5");
                let Ok(upd_res) = client
                    .get(&upd_url)
                    .header("Accept", "application/json")
                    .send()
                    .await
                else {
                    return Vec::new();
                };
                if upd_res.status() == StatusCode::TOO_MANY_REQUESTS {
                    let _ = record_rate_limit_cooldown(upd_res.headers()).await;
                    return Vec::new();
                }
                if !upd_res.status().is_success() {
                    return Vec::new();
                }
                let Ok(upd_page) = upd_res.json::<RawUpdatesResponse>().await else {
                    return Vec::new();
                };
                upd_page
                    .records
                    .unwrap_or_default()
                    .into_iter()
                    .map(|u| DiscoverUpdateEntryDto {
                        title: u
                            .name
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Update")
                            .to_string(),
                        version: u
                            .version
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned),
                        date_added: u.date_added.unwrap_or(0),
                        changes: u
                            .text
                            .as_deref()
                            .map(sanitize_description_to_lines)
                            .unwrap_or_default(),
                    })
                    .collect()
            };

            let posts_fut = async {
                if !need_posts {
                    return Vec::new();
                }
                let Some(_posts_permit) = wait_for_rate_limit_slot().await.ok() else {
                    return Vec::new();
                };
                let posts_url =
                    format!("{GB_API_BASE}/Mod/{mod_id}/Posts?_nPage=1&_nPerpage=8&_sSort=popular");
                let Ok(posts_res) = client
                    .get(&posts_url)
                    .header("Accept", "application/json")
                    .send()
                    .await
                else {
                    return Vec::new();
                };
                if posts_res.status() == StatusCode::TOO_MANY_REQUESTS {
                    let _ = record_rate_limit_cooldown(posts_res.headers()).await;
                    return Vec::new();
                }
                if !posts_res.status().is_success() {
                    return Vec::new();
                }
                let Ok(posts_page) = posts_res.json::<RawPostsResponse>().await else {
                    return Vec::new();
                };
                posts_page
                    .records
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(map_post_record)
                    .collect()
            };

            let (fetched_files, updates, comments) = tokio::join!(dl_fut, updates_fut, posts_fut);
            if let Some(f) = fetched_files {
                files = f;
            }

            let description_lines = raw
                .text
                .as_deref()
                .map(sanitize_description_to_lines)
                .unwrap_or_default();
            let description_html = raw
                .text
                .as_deref()
                .map(sanitize_rich_html)
                .filter(|s| !s.is_empty());

            Ok(FetchOutcome::Fresh(DiscoverModDetailDto {
                id: summary.id,
                name: summary.name,
                profile_url: summary.profile_url,
                thumbnail_url: summary.thumbnail_url,
                images: summary.images,
                author_name: summary.author_name,
                author_avatar: summary.author_avatar,
                author_id: summary.author_id,
                author_url: summary.author_url,
                category_name: summary.category_name,
                subcategory_name: summary.subcategory_name,
                mapped_category: summary.mapped_category,
                like_count: summary.like_count,
                view_count: summary.view_count,
                post_count: summary.post_count,
                download_count: summary.download_count,
                date_added: summary.date_added,
                date_modified: summary.date_modified,
                date_updated: summary.date_updated,
                is_nsfw: summary.is_nsfw,
                is_obsolete: summary.is_obsolete,
                was_featured: summary.was_featured,
                has_files: summary.has_files,
                version: summary.version,
                description_lines,
                description_html,
                tags: extract_tags(raw.tags.as_ref()),
                alternate_sources: extract_alternate_sources(raw.alternate_file_sources.as_ref()),
                requirements: extract_requirements(raw.requirements.as_ref()),
                license_checklist: extract_license_checklist(raw.license_checklist.as_ref()),
                embed_urls: extract_embed_urls(raw.embeddables.as_ref()),
                subscriber_count: raw.subscriber_count,
                thanks_count: raw.thanks_count,
                is_withheld: raw.is_withheld.unwrap_or(false),
                is_trashed: raw.is_trashed.unwrap_or(false),
                credits: extract_credits(raw.credits.as_ref()),
                updates,
                comments,
                files,
            }))
        },
    )
    .await
}

/// Lazy-load nested replies for a GameBanana comment post (`_nReplyCount > 0`).
pub async fn get_post_replies(
    post_id: u64,
    page: u32,
) -> Result<Vec<DiscoverCommentDto>, AppError> {
    if post_id == 0 {
        return Err(AppError::Validation("Invalid post ID".to_string()));
    }
    let page = page.max(1);
    let cache_key = (post_id, page);

    coalesced_fetch(
        inflight_post_replies(),
        cache_key,
        None,
        DETAIL_CACHE_TTL,
        |key| lookup_lru_cache(post_replies_cache(), key, DETAIL_CACHE_TTL, None),
        |key, replies, _| {
            lock(post_replies_cache()).put(*key, (Instant::now(), replies));
        },
        |_stale| async move {
            let url = format!("{GB_API_BASE}/Post/{post_id}/Posts?_nPage={page}&_nPerpage=10");
            let _permit = wait_for_rate_limit_slot().await?;
            let client = api_client()?;
            let res = client
                .get(&url)
                .header("Accept", "application/json")
                .send()
                .await
                .map_err(|err| classify_reqwest_error("GameBanana post replies", &err))?;

            check_upstream_outage_or_rate_limit(&res).await?;
            if !res.status().is_success() {
                return Err(gb_response_error("GameBanana API for post replies", res).await);
            }

            let page_data =
                read_gb_json::<RawPostsResponse>(res, "GameBanana post replies").await?;

            let replies: Vec<DiscoverCommentDto> = page_data
                .records
                .unwrap_or_default()
                .into_iter()
                .filter_map(map_post_record)
                .collect();

            Ok(FetchOutcome::Fresh(replies))
        },
    )
    .await
}

/// Resolve an exact GameBanana username to a member profile via `/Core/Member/Match`.
pub async fn resolve_author_by_username(
    username: &str,
) -> Result<Option<DiscoverAuthorMatchDto>, AppError> {
    let trimmed = username.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(AppError::Validation(
            "Author username must be between 1 and 64 characters".to_string(),
        ));
    }

    let mut url = reqwest::Url::parse("https://api.gamebanana.com/Core/Member/Match")
        .map_err(|err| AppError::Internal(format!("Invalid GB Member Match URL: {err}")))?;
    url.query_pairs_mut().append_pair("username", trimmed);

    let _permit = wait_for_rate_limit_slot().await?;
    let client = api_client()?;
    let res = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| classify_reqwest_error("GameBanana author lookup", &err))?;

    check_upstream_outage_or_rate_limit(&res).await?;
    if !res.status().is_success() {
        return Err(gb_response_error("GameBanana API for author lookup", res).await);
    }

    let matches = read_gb_json::<Vec<RawAuthorMatch>>(res, "GameBanana author lookup").await?;

    let first = matches.into_iter().find_map(|entry| {
        let id = entry.id.filter(|&v| v > 0)?;
        let name = entry
            .name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| trimmed.to_string());
        let avatar_url = entry
            .avatar
            .map(|u| u.trim().to_string())
            .filter(|u| u.starts_with("https://"));
        Some(DiscoverAuthorMatchDto {
            id,
            name,
            avatar_url,
        })
    });

    Ok(first)
}
