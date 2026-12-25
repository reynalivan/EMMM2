use super::cache::{
    category_cache, coalesced_fetch, disk_feed_snapshot_path, disk_file_tree_snapshot_path,
    feed_cache, file_tree_cache, inflight_categories, inflight_feeds, inflight_file_trees,
    inflight_subcategories, lookup_category_cache, lookup_lru_cache, store_category_cache,
    subcategory_cache, suggestions_cache, FetchOutcome, CATEGORY_CACHE_TTL, DETAIL_STALE_TTL,
    FEED_CACHE_TTL, FEED_STALE_TTL, FILE_TREE_CACHE_TTL,
};
use super::rate_limit::{
    api_client, check_upstream_outage_or_rate_limit, classify_reqwest_error, gb_response_error,
    read_gb_json, wait_for_rate_limit_slot, GB_API_BASE,
};
use super::schema::{
    flatten_archive_file_tree, map_raw_categories, parse_feed_records, RawFeedResponse,
    RawFileDetailResponse, RawGameProfilePage, RawGbCategory,
};
use crate::modules::discover::domain::{
    DiscoverCategoryDto, DiscoverFeedResponse, DiscoverModSummaryDto,
};
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

fn stale_or_err<T>(stale: Option<T>, err: AppError) -> Result<FetchOutcome<T>, AppError> {
    match stale {
        Some(value) => Ok(FetchOutcome::Stale(value)),
        None => Err(err),
    }
}

async fn send_gb_get(
    url: impl reqwest::IntoUrl,
    context: &str,
) -> Result<(tokio::sync::SemaphorePermit<'static>, reqwest::Response), AppError> {
    let permit = wait_for_rate_limit_slot().await?;
    let client = api_client()?;
    let res = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| classify_reqwest_error(context, &err))?;
    check_upstream_outage_or_rate_limit(&res).await?;
    Ok((permit, res))
}

pub async fn get_categories_with_disk(
    gb_game_id: u64,
    cache_root: Option<&Path>,
) -> Result<Vec<DiscoverCategoryDto>, AppError> {
    let cache = category_cache();
    let disk_path = cache_root.map(|dir| dir.join(format!("categories_v2_{gb_game_id}.json")));

    coalesced_fetch(
        inflight_categories(),
        gb_game_id,
        disk_path.as_deref(),
        CATEGORY_CACHE_TTL,
        |key| lookup_category_cache(cache, key),
        |key, cats, is_negative| store_category_cache(cache, key, cats, is_negative),
        |stale_fallback| async move {
            let url = format!("{GB_API_BASE}/Mod/Categories?_idGameRow={gb_game_id}&_sSort=a_to_z");
            let permit = match wait_for_rate_limit_slot().await {
                Ok(permit) => permit,
                Err(err) => return stale_or_err(stale_fallback, err),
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
                    store_category_cache(cache, &gb_game_id, Vec::new(), true);
                    return Err(AppError::Io(format!(
                        "GameBanana categories request failed: {err}"
                    )));
                }
            };

            if let Err(err) = check_upstream_outage_or_rate_limit(&res).await {
                return stale_or_err(stale_fallback, err);
            }

            let mut categories = if res.status().is_success() {
                match read_gb_json::<Vec<RawGbCategory>>(res, "GameBanana categories").await {
                    Ok(raw) => map_raw_categories(raw, None),
                    Err(err) if err.to_string().contains("HTML maintenance response") => {
                        return stale_or_err(stale_fallback, err);
                    }
                    Err(_) => Vec::new(),
                }
            } else {
                Vec::new()
            };

            // Release the outer semaphore permit before acquiring one for the fallback request.
            drop(permit);

            if categories.is_empty() {
                if let Ok(_fallback_permit) = wait_for_rate_limit_slot().await {
                    let profile_url = format!("{GB_API_BASE}/Game/{gb_game_id}/ProfilePage");
                    if let Ok(profile_res) = client
                        .get(&profile_url)
                        .header("Accept", "application/json")
                        .send()
                        .await
                    {
                        if profile_res.status().is_success() {
                            if let Ok(parsed) = profile_res.json::<RawGameProfilePage>().await {
                                categories = map_raw_categories(
                                    parsed.mod_root_categories.unwrap_or_default(),
                                    None,
                                );
                            }
                        }
                    }
                }
            }

            if categories.is_empty() {
                return Ok(match stale_fallback {
                    Some(stale) => FetchOutcome::Stale(stale),
                    None => FetchOutcome::Negative(Vec::new()),
                });
            }

            Ok(FetchOutcome::Fresh(categories))
        },
    )
    .await
}

pub async fn get_subcategories_with_disk(
    parent_category_id: u64,
    cache_root: Option<&Path>,
) -> Result<Vec<DiscoverCategoryDto>, AppError> {
    if parent_category_id == 0 {
        return Ok(Vec::new());
    }
    let cache = subcategory_cache();
    let disk_path =
        cache_root.map(|dir| dir.join(format!("subcategories_{parent_category_id}.json")));

    coalesced_fetch(
        inflight_subcategories(),
        parent_category_id,
        disk_path.as_deref(),
        CATEGORY_CACHE_TTL,
        |key| lookup_category_cache(cache, key),
        |key, cats, is_negative| store_category_cache(cache, key, cats, is_negative),
        |stale_fallback| async move {
            let url = format!(
                "{GB_API_BASE}/Mod/Categories?_idCategoryRow={parent_category_id}&_sSort=a_to_z"
            );
            let (_permit, res) = match send_gb_get(&url, "GameBanana subcategories").await {
                Ok(pair) => pair,
                Err(err) => return stale_or_err(stale_fallback, err),
            };
            if !res.status().is_success() {
                return Ok(match stale_fallback {
                    Some(stale) => FetchOutcome::Stale(stale),
                    None => FetchOutcome::Negative(Vec::new()),
                });
            }

            let raw =
                match read_gb_json::<Vec<RawGbCategory>>(res, "GameBanana subcategories").await {
                    Ok(raw) => raw,
                    Err(err) if err.to_string().contains("HTML maintenance response") => {
                        return stale_or_err(stale_fallback, err);
                    }
                    Err(_) => {
                        return Ok(match stale_fallback {
                            Some(stale) => FetchOutcome::Stale(stale),
                            None => FetchOutcome::Negative(Vec::new()),
                        });
                    }
                };

            Ok(FetchOutcome::Fresh(map_raw_categories(
                raw,
                Some(parent_category_id),
            )))
        },
    )
    .await
}

pub async fn get_search_suggestions(gb_game_id: u64, query: &str) -> Result<Vec<String>, AppError> {
    let trimmed = query.trim();
    if trimmed.len() < 2 {
        return Ok(Vec::new());
    }
    let cache_key = format!("{gb_game_id}:{}", trimmed.to_ascii_lowercase());
    {
        let mut cache = lock(suggestions_cache());
        if let Some((fetched_at, cached)) = cache.get(&cache_key) {
            if fetched_at.elapsed() < Duration::from_secs(120) {
                return Ok(cached.clone());
            }
        }
    }

    let _permit = wait_for_rate_limit_slot().await?;
    let mut url = reqwest::Url::parse(&format!("{GB_API_BASE}/Util/Search/Suggestions"))
        .map_err(|err| AppError::Internal(format!("Invalid GB API base: {err}")))?;
    url.query_pairs_mut()
        .append_pair("_sSearchString", trimmed)
        .append_pair("_sModelName", "Mod")
        .append_pair("_idGameRow", &gb_game_id.to_string());

    let client = api_client()?;
    let res = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| classify_reqwest_error("GameBanana suggestions", &err))?;

    if !res.status().is_success() {
        return Ok(Vec::new());
    }

    let suggestions = res.json::<Vec<String>>().await.unwrap_or_default();
    let cleaned: Vec<String> = suggestions
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(10)
        .collect();
    lock(suggestions_cache()).put(cache_key, (Instant::now(), cleaned.clone()));
    Ok(cleaned)
}

pub async fn get_file_contents(file_id: u64) -> Result<Vec<String>, AppError> {
    get_file_contents_with_disk(file_id, None).await
}

pub async fn get_file_contents_with_disk(
    file_id: u64,
    cache_root: Option<&Path>,
) -> Result<Vec<String>, AppError> {
    if file_id == 0 {
        return Ok(Vec::new());
    }
    let disk_path = cache_root.and_then(|root| disk_file_tree_snapshot_path(root, file_id));
    coalesced_fetch(
        inflight_file_trees(),
        file_id,
        disk_path.as_deref(),
        FILE_TREE_CACHE_TTL,
        |key| {
            lookup_lru_cache(
                file_tree_cache(),
                key,
                FILE_TREE_CACHE_TTL,
                Some(DETAIL_STALE_TTL),
            )
        },
        |key, tree, _| {
            lock(file_tree_cache()).put(*key, (Instant::now(), tree));
        },
        |stale_fallback| async move {
            let url = format!("{GB_API_BASE}/File/{file_id}");
            let (_permit, res) = match send_gb_get(&url, "GameBanana file tree").await {
                Ok(pair) => pair,
                Err(err) => return stale_or_err(stale_fallback, err),
            };
            if !res.status().is_success() {
                let err = gb_response_error("GameBanana file API", res).await;
                return stale_or_err(stale_fallback, err);
            }
            let parsed =
                read_gb_json::<RawFileDetailResponse>(res, &format!("file #{file_id} contents"))
                    .await?;
            Ok(FetchOutcome::Fresh(flatten_archive_file_tree(
                parsed.archive_file_tree.as_ref(),
            )))
        },
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_feed_url(
    gb_game_id: u64,
    page: u32,
    per_page: u32,
    sort: Option<&str>,
    category_id: Option<u64>,
    search: Option<&str>,
    author_id: Option<u64>,
    featured_only: bool,
) -> Result<reqwest::Url, AppError> {
    let page = page.max(1);
    let per_page = per_page.clamp(1, 50);
    let search_trimmed = search.map(str::trim).filter(|s| s.len() >= 2);
    let sort_raw = sort.unwrap_or("").trim();
    let sort_lower = sort_raw.to_ascii_lowercase();

    let mut url = reqwest::Url::parse(GB_API_BASE)
        .map_err(|err| AppError::Internal(format!("Invalid GB API base: {err}")))?;

    if let Some(aid) = author_id.filter(|id| *id > 0) {
        url.set_path(&format!("/apiv11/Member/{aid}/SubFeed"));
        url.query_pairs_mut()
            .append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", &per_page.to_string());
    } else if let Some(q) = search_trimmed {
        url.set_path("/apiv11/Util/Search/Results");
        let order = if sort_lower.contains("newest") || sort_lower == "new" {
            "date"
        } else if sort_lower.contains("updated") {
            "udate"
        } else if sort_lower.contains("liked")
            || sort_lower.contains("viewed")
            || sort_lower.contains("downloaded")
            || sort_lower == "top"
        {
            "popularity"
        } else {
            "best_match"
        };
        url.query_pairs_mut()
            .append_pair("_sModelName", "Mod")
            .append_pair("_idGameRow", &gb_game_id.to_string())
            .append_pair("_sSearchString", q)
            .append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", &per_page.to_string())
            .append_pair("_sOrder", order);
    } else if featured_only && category_id.is_none_or(|id| id == 0) {
        url.set_path("/apiv11/Util/List/Featured");
        url.query_pairs_mut()
            .append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", &per_page.to_string())
            .append_pair("_sModelName", "Mod")
            .append_pair("_idGameRow", &gb_game_id.to_string());
    } else if let Some(cat_id) = category_id.filter(|id| *id > 0) {
        url.set_path("/apiv11/Mod/Index");
        let mut qp = url.query_pairs_mut();
        qp.append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", &per_page.to_string())
            .append_pair("_aFilters[Generic_Category]", &cat_id.to_string());
        // GameBanana API v11 /Mod/Index rejects _sSort=Generic_Default with HTTP 400.
        if !sort_raw.is_empty() && !sort_raw.eq_ignore_ascii_case("Generic_Default") {
            qp.append_pair("_sSort", sort_raw);
        }
    } else if sort_lower.contains("liked")
        || sort_lower.contains("downloaded")
        || sort_lower.contains("viewed")
        || sort_lower == "top"
    {
        url.set_path("/apiv11/Mod/Index");
        let effective_sort = if sort_lower == "top" {
            "Generic_MostLiked"
        } else {
            sort_raw
        };
        url.query_pairs_mut()
            .append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", &per_page.to_string())
            .append_pair("_aFilters[Generic_Game]", &gb_game_id.to_string())
            .append_pair("_sSort", effective_sort);
    } else {
        url.set_path(&format!("/apiv11/Game/{gb_game_id}/Subfeed"));
        let subfeed_sort = if sort_lower == "new" || sort_lower.contains("newest") {
            "new"
        } else if sort_lower.contains("updated") {
            "updated"
        } else {
            "default"
        };
        url.query_pairs_mut()
            .append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", &per_page.to_string())
            .append_pair("_csvModelInclusions", "Mod")
            .append_pair("_sSort", subfeed_sort);
    }

    Ok(url)
}

#[allow(dead_code, clippy::too_many_arguments)]
pub async fn get_feed(
    gb_game_id: u64,
    page: u32,
    per_page: u32,
    sort: Option<&str>,
    category_id: Option<u64>,
    search: Option<&str>,
) -> Result<DiscoverFeedResponse, AppError> {
    get_feed_with_disk(
        gb_game_id,
        page,
        per_page,
        sort,
        category_id,
        search,
        None,
        false,
        None,
    )
    .await
}

pub(super) fn sort_mod_summaries(items: &mut [DiscoverModSummaryDto], sort: Option<&str>) {
    let raw_sort = sort.unwrap_or("").trim().to_ascii_lowercase();
    if raw_sort.contains("liked") || raw_sort == "top" {
        items.sort_by(|a, b| {
            b.like_count
                .cmp(&a.like_count)
                .then_with(|| a.id.cmp(&b.id))
        });
    } else if raw_sort.contains("viewed") {
        items.sort_by(|a, b| {
            b.view_count
                .cmp(&a.view_count)
                .then_with(|| a.id.cmp(&b.id))
        });
    } else if raw_sort.contains("downloaded") {
        items.sort_by(|a, b| {
            b.download_count
                .unwrap_or(0)
                .cmp(&a.download_count.unwrap_or(0))
                .then_with(|| a.id.cmp(&b.id))
        });
    } else if raw_sort.contains("newest") || raw_sort == "new" {
        items.sort_by(|a, b| {
            b.date_added
                .cmp(&a.date_added)
                .then_with(|| a.id.cmp(&b.id))
        });
    } else if raw_sort.contains("modified") || raw_sort.contains("updated") {
        items.sort_by(|a, b| {
            let ta = a.date_updated.max(a.date_modified);
            let tb = b.date_updated.max(b.date_modified);
            tb.cmp(&ta).then_with(|| a.id.cmp(&b.id))
        });
    }
}

pub(super) fn filter_and_sort_category_items(
    items: Vec<DiscoverModSummaryDto>,
    search: &str,
    sort: Option<&str>,
) -> Vec<DiscoverModSummaryDto> {
    let needle = search.trim().to_ascii_lowercase();
    let mut filtered: Vec<DiscoverModSummaryDto> = items
        .into_iter()
        .filter(|item| {
            if needle.is_empty() {
                return true;
            }
            item.name.to_ascii_lowercase().contains(&needle)
                || item.author_name.to_ascii_lowercase().contains(&needle)
                || item.category_name.to_ascii_lowercase().contains(&needle)
                || item
                    .subcategory_name
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    sort_mod_summaries(&mut filtered, sort);
    filtered
}

/// Snapshot of recently modified mods from `/apiv11/Mod/Index` used as a cheap pre-pass
/// before issuing per-mod `/ProfilePage` update checks.
#[derive(Debug, Clone, Default)]
pub struct ModIndexSnapshot {
    /// Maps GameBanana mod ID -> latest timestamp (`max(date_updated, date_modified, date_added)`).
    pub timestamps: HashMap<u64, u64>,
    /// Minimum timestamp observed across fetched pages.
    pub oldest_ts: u64,
    /// True when the API indicated all game mods were covered within `max_pages`.
    pub reached_end: bool,
}

pub async fn get_game_mod_index_snapshot(
    gb_game_id: u64,
    max_pages: u32,
) -> Result<ModIndexSnapshot, AppError> {
    let mut snapshot = ModIndexSnapshot::default();
    let pages = max_pages.clamp(1, 5);
    const PER_PAGE: u32 = 50;

    for page in 1..=pages {
        let mut url = reqwest::Url::parse(&format!("{GB_API_BASE}/Mod/Index"))
            .map_err(|err| AppError::Internal(format!("Invalid GB API base: {err}")))?;
        url.query_pairs_mut()
            .append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", &PER_PAGE.to_string())
            .append_pair("_aFilters[Generic_Game]", &gb_game_id.to_string())
            .append_pair("_sSort", "Generic_LatestModified");

        let (_permit, res) = send_gb_get(url, "GameBanana mod index snapshot").await?;
        if !res.status().is_success() {
            return Err(gb_response_error("GameBanana mod index snapshot", res).await);
        }
        let raw = read_gb_json::<RawFeedResponse>(res, "GameBanana mod index snapshot").await?;
        let records = parse_feed_records(raw.records.unwrap_or_default());
        let fetched_count = records.len();
        let meta_complete = raw.metadata.as_ref().and_then(|m| m.is_complete);

        for item in records {
            if item.id == 0 {
                continue;
            }
            // Match `remote_date_modified` persisted by update_checker and GB Generic_LatestModified sort.
            let ts = item.date_modified.max(item.date_added);
            if ts > 0 {
                snapshot.oldest_ts = if snapshot.oldest_ts == 0 {
                    ts
                } else {
                    snapshot.oldest_ts.min(ts)
                };
            }
            snapshot
                .timestamps
                .entry(item.id)
                .and_modify(|prev| *prev = (*prev).max(ts))
                .or_insert(ts);
        }

        if meta_complete == Some(true) || (fetched_count as u32) < PER_PAGE {
            snapshot.reached_end = !snapshot.timestamps.is_empty();
            break;
        }
    }

    Ok(snapshot)
}

#[allow(clippy::too_many_arguments)]
async fn fetch_category_search_feed(
    gb_game_id: u64,
    category_id: u64,
    search: &str,
    page: u32,
    per_page: u32,
    sort: Option<&str>,
    featured_only: bool,
    cache_root: Option<&Path>,
) -> Result<DiscoverFeedResponse, AppError> {
    let search_owned = search.trim().to_string();
    let sort_owned = sort.map(str::to_string);
    let cache_key = format!(
        "catsearch:{gb_game_id}:{category_id}:{}:{page}:{per_page}:{featured_only}:{}",
        sort_owned.as_deref().unwrap_or(""),
        search_owned.to_ascii_lowercase()
    );
    let disk_path = cache_root.and_then(|root| {
        disk_feed_snapshot_path(
            root,
            gb_game_id,
            page,
            per_page,
            sort,
            Some(category_id),
            Some(&search_owned),
            None,
            featured_only,
        )
    });

    coalesced_fetch(
        inflight_feeds(),
        cache_key,
        disk_path.as_deref(),
        FEED_CACHE_TTL,
        |key| lookup_lru_cache(feed_cache(), key, FEED_CACHE_TTL, Some(FEED_STALE_TTL)),
        |key, response, _| {
            lock(feed_cache()).put(key.clone(), (Instant::now(), response));
        },
        |stale_fallback| async move {
            const FETCH_PER_PAGE: u32 = 50;
            const MAX_SCAN_PAGES: u32 = 2;
            let mut collected = Vec::new();

            for scan_page in 1..=MAX_SCAN_PAGES {
                let scan_url = build_feed_url(
                    gb_game_id,
                    scan_page,
                    FETCH_PER_PAGE,
                    sort_owned.as_deref(),
                    Some(category_id),
                    None,
                    None,
                    false,
                )?;
                let (_permit, res) = match send_gb_get(scan_url, "GameBanana category search").await
                {
                    Ok(pair) => pair,
                    Err(err) => return stale_or_err(stale_fallback, err),
                };
                if !res.status().is_success() {
                    let err = gb_response_error("GameBanana API", res).await;
                    return stale_or_err(stale_fallback, err);
                }
                let raw =
                    read_gb_json::<RawFeedResponse>(res, "GameBanana category search").await?;
                let batch = parse_feed_records(raw.records.unwrap_or_default());
                let batch_len = batch.len();
                let meta_complete = raw.metadata.as_ref().and_then(|m| m.is_complete);
                collected.extend(batch);
                if meta_complete == Some(true) || (batch_len as u32) < FETCH_PER_PAGE {
                    break;
                }
            }

            if featured_only {
                collected.retain(|item| item.was_featured);
            }
            let filtered =
                filter_and_sort_category_items(collected, &search_owned, sort_owned.as_deref());
            let total = filtered.len() as u64;
            let start = ((page.saturating_sub(1)) as usize).saturating_mul(per_page as usize);
            let items: Vec<DiscoverModSummaryDto> = filtered
                .into_iter()
                .skip(start)
                .take(per_page as usize)
                .collect();
            // Cap pagination to the scanned window so Next never leads to an empty ghost page.
            let is_complete = start.saturating_add(items.len()) as u64 >= total;

            Ok(FetchOutcome::Fresh(DiscoverFeedResponse {
                items,
                total,
                page,
                is_complete,
            }))
        },
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn get_feed_with_disk(
    gb_game_id: u64,
    page: u32,
    per_page: u32,
    sort: Option<&str>,
    category_id: Option<u64>,
    search: Option<&str>,
    author_id: Option<u64>,
    featured_only: bool,
    cache_root: Option<&Path>,
) -> Result<DiscoverFeedResponse, AppError> {
    let page = page.max(1);
    let per_page = per_page.clamp(1, 50);
    let search_trimmed = search.map(str::trim).filter(|s| s.len() >= 2);
    // GameBanana /Util/Search/Results ignores category_id and /Mod/Index rejects Generic_Name.
    if let (Some(cat_id), Some(q)) = (category_id.filter(|id| *id > 0), search_trimmed) {
        if author_id.is_none_or(|id| id == 0) {
            return fetch_category_search_feed(
                gb_game_id,
                cat_id,
                q,
                page,
                per_page,
                sort,
                featured_only,
                cache_root,
            )
            .await;
        }
    }
    let url = build_feed_url(
        gb_game_id,
        page,
        per_page,
        sort,
        category_id,
        search,
        author_id,
        featured_only,
    )?;
    let cache_key = url.to_string();
    let disk_path = cache_root.and_then(|root| {
        disk_feed_snapshot_path(
            root,
            gb_game_id,
            page,
            per_page,
            sort,
            category_id,
            search,
            author_id,
            featured_only,
        )
    });

    coalesced_fetch(
        inflight_feeds(),
        cache_key,
        disk_path.as_deref(),
        FEED_CACHE_TTL,
        |key| lookup_lru_cache(feed_cache(), key, FEED_CACHE_TTL, Some(FEED_STALE_TTL)),
        |key, response, _| {
            lock(feed_cache()).put(key.clone(), (Instant::now(), response));
        },
        |stale_fallback| async move {
            let (_permit, res) = match send_gb_get(url, "GameBanana feed").await {
                Ok(pair) => pair,
                Err(err) => return stale_or_err(stale_fallback, err),
            };
            if !res.status().is_success() {
                let err = gb_response_error("GameBanana API", res).await;
                return stale_or_err(stale_fallback, err);
            }

            let raw = read_gb_json::<RawFeedResponse>(res, "GameBanana feed").await?;

            let items = parse_feed_records(raw.records.unwrap_or_default());

            let total = raw
                .metadata
                .as_ref()
                .and_then(|m| m.record_count)
                .unwrap_or(items.len() as u64);
            let is_complete = raw
                .metadata
                .as_ref()
                .and_then(|m| m.is_complete)
                .unwrap_or((items.len() as u32) < per_page);

            Ok(FetchOutcome::Fresh(DiscoverFeedResponse {
                items,
                total,
                page,
                is_complete,
            }))
        },
    )
    .await
}

mod mod_detail;
pub use mod_detail::*;
