use super::cache::{base_assets_cache_root, sanitize_filename};
use super::matching::{game_slug, is_target_file_name, mirror_repo_for_game, repo_for_game};
use crate::modules::games::api::domain::models::GameType;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TREE_CACHE_TTL_SECS: u64 = 24 * 60 * 60;
const HTTP_TIMEOUT_SECS: u64 = 15;
const MAX_DOWNLOAD_FILES: usize = 10;
const MAX_TREE_JSON_BYTES: u64 = 10 * 1024 * 1024;
const MAX_HTML_FALLBACK_BYTES: u64 = 4 * 1024 * 1024;
const MAX_REDIRECT_HOPS: usize = 5;
pub(super) const MAX_DOWNLOAD_TOTAL_BYTES: u64 = 30 * 1024 * 1024;
const USER_AGENT: &str = "EMMM2-Mod3dBaseAssets/1.0";
const ALLOWED_BASE_ASSET_HOSTS: &[&str] =
    &["api.github.com", "github.com", "raw.githubusercontent.com"];

fn validate_base_asset_url(url: &reqwest::Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err("Base asset download only allows HTTPS URLs".to_string());
    }
    if !matches!(url.port(), None | Some(443)) {
        return Err("Base asset download only allows HTTPS port 443".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Base asset download forbids embedded URL credentials".to_string());
    }
    let host = url
        .host_str()
        .map(|h| crate::platform::net::normalize_host(h).to_ascii_lowercase())
        .ok_or_else(|| "Base asset URL is missing host".to_string())?;
    if !ALLOWED_BASE_ASSET_HOSTS.contains(&host.as_str()) {
        return Err(format!("Blocked unexpected base asset host: {host}"));
    }
    Ok(())
}

fn read_blocking_bytes_capped(
    resp: reqwest::blocking::Response,
    max_bytes: u64,
    label: &str,
) -> Result<Vec<u8>, String> {
    use std::io::Read;

    if resp.content_length().is_some_and(|len| len > max_bytes) {
        return Err(format!("{label} exceeded {max_bytes} byte limit"));
    }
    let mut buf = Vec::new();
    resp.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading {label}: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("{label} exceeded {max_bytes} byte limit"));
    }
    Ok(buf)
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedTree {
    fetched_at_secs: u64,
    paths: Vec<String>,
}

fn fetch_or_load_tree(
    game_cache_dir: &Path,
    owner: &str,
    repo: &str,
    branch: &str,
    tree_prefix: &str,
    client: &reqwest::blocking::Client,
) -> Result<Vec<String>, String> {
    let cache_path = game_cache_dir.join(format!("_tree_cache_{owner}_{repo}.json"));
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stale_cached: Option<Vec<String>> = match std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<CachedTree>(&raw).ok())
    {
        Some(cached) if now_secs.saturating_sub(cached.fetched_at_secs) < TREE_CACHE_TTL_SECS => {
            return Ok(cached.paths);
        }
        Some(cached) => Some(cached.paths),
        None => None,
    };

    let url = format!("https://api.github.com/repos/{owner}/{repo}/git/trees/{branch}?recursive=1");
    let parsed_url =
        reqwest::Url::parse(&url).map_err(|e| format!("Invalid asset index URL: {e}"))?;
    validate_base_asset_url(&parsed_url)?;
    let resp = client
        .get(parsed_url)
        .send()
        .map_err(|e| format!("Failed to fetch asset index: {e}"))?;
    validate_base_asset_url(resp.url())?;
    let status = resp.status();
    if status.as_u16() == 403 || status.as_u16() == 429 {
        if let Some(paths) = stale_cached {
            return Ok(paths);
        }
        return Err(format!("GitHub API rate limit ({status}) — falling back"));
    }
    if !status.is_success() {
        if let Some(paths) = stale_cached {
            return Ok(paths);
        }
        return Err(format!("Asset index returned HTTP {status}"));
    }
    let body = read_blocking_bytes_capped(resp, MAX_TREE_JSON_BYTES, "asset index JSON")?;
    let json: serde_json::Value =
        serde_json::from_slice(&body).map_err(|e| format!("Invalid asset index JSON: {e}"))?;
    let paths: Vec<String> = json
        .get("tree")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    if item.get("type").and_then(|v| v.as_str())? != "blob" {
                        return None;
                    }
                    item.get("path")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string)
                })
                .filter(|p| p.starts_with(tree_prefix))
                .collect()
        })
        .unwrap_or_default();

    let _ = std::fs::create_dir_all(game_cache_dir);
    let _ = std::fs::write(
        &cache_path,
        serde_json::to_string(&CachedTree {
            fetched_at_secs: now_secs,
            paths: paths.clone(),
        })
        .unwrap_or_default(),
    );
    Ok(paths)
}

/// Extracts `.fbx` and `*Face*Diffuse*.png` paths under `Models/Characters/<Char>/Default/`
/// from a GitHub directory HTML page (avoids GitHub REST API rate limits).
pub fn extract_gimi_fbx_paths_from_html(html: &str, prefix: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut search_from = 0;
    while let Some(rel_idx) = html[search_from..].find(prefix) {
        let start = search_from + rel_idx;
        let rest = &html[start..];
        let end = rest.find(['"', '\\', '<', '>', '\'']).unwrap_or(rest.len());
        let candidate = rest[..end].trim();
        search_from = start + end.max(1);
        let lower = candidate.to_ascii_lowercase();
        if (lower.ends_with(".fbx")
            || (lower.contains("face") && lower.contains("diffuse") && lower.ends_with(".png")))
            && !candidate.contains("..")
            && seen.insert(candidate.to_string())
        {
            out.push(candidate.to_string());
        }
    }
    out
}

pub(super) fn encode_github_path(rel: &str) -> String {
    rel.replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
}

fn try_download_gimi_fbx_via_html_fallback(
    game_cache_dir: &Path,
    char_tokens: &[String],
    client: &reqwest::blocking::Client,
) -> Result<bool, String> {
    for tok in char_tokens {
        let Some(safe_char) = sanitize_filename(tok) else {
            continue;
        };
        let encoded_char = encode_github_path(&safe_char);
        let candidate_dirs = [
            (
                format!("https://github.com/zeroruka/GI-Assets/tree/main/Models/Characters/{encoded_char}/Default"),
                format!("Models/Characters/{safe_char}/Default/"),
            ),
            (
                format!("https://github.com/zeroruka/GI-Assets/tree/main/Models/Characters/{encoded_char}"),
                format!("Models/Characters/{safe_char}/"),
            ),
        ];
        for (page_url, prefix) in candidate_dirs {
            let Ok(parsed_page_url) = reqwest::Url::parse(&page_url) else {
                continue;
            };
            if validate_base_asset_url(&parsed_page_url).is_err() {
                continue;
            }
            let Ok(resp) = client.get(parsed_page_url).send() else {
                continue;
            };
            if validate_base_asset_url(resp.url()).is_err() || !resp.status().is_success() {
                continue;
            }
            let Ok(html_bytes) =
                read_blocking_bytes_capped(resp, MAX_HTML_FALLBACK_BYTES, "GitHub directory HTML")
            else {
                continue;
            };
            let html = String::from_utf8_lossy(&html_bytes);
            let paths: Vec<String> = extract_gimi_fbx_paths_from_html(&html, &prefix)
                .into_iter()
                .filter(|p| !p[prefix.len()..].contains('/'))
                .collect();
            if paths.is_empty() {
                continue;
            }
            let dest_dir = game_cache_dir.join(&safe_char);
            std::fs::create_dir_all(&dest_dir)
                .map_err(|e| format!("Failed to create cache dir: {e}"))?;
            let mut total_bytes: u64 = 0;
            let mut downloaded_any = false;
            for rel in paths {
                let fname = rel.rsplit('/').next().unwrap_or("");
                let Some(safe_fname) = sanitize_filename(fname) else {
                    continue;
                };
                let dest = dest_dir.join(&safe_fname);
                if dest.is_file() {
                    downloaded_any = true;
                    continue;
                }
                let raw_url = format!(
                    "https://raw.githubusercontent.com/zeroruka/GI-Assets/main/{}",
                    encode_github_path(&rel)
                );
                let Ok(parsed_raw_url) = reqwest::Url::parse(&raw_url) else {
                    continue;
                };
                if validate_base_asset_url(&parsed_raw_url).is_err() {
                    continue;
                }
                let Ok(file_resp) = client.get(parsed_raw_url).send() else {
                    continue;
                };
                if validate_base_asset_url(file_resp.url()).is_err()
                    || !file_resp.status().is_success()
                {
                    continue;
                }
                let remaining = MAX_DOWNLOAD_TOTAL_BYTES.saturating_sub(total_bytes);
                let bytes = read_blocking_bytes_capped(file_resp, remaining, &safe_fname)
                    .map_err(|_| "Base asset download exceeded 30 MB limit".to_string())?;
                total_bytes += bytes.len() as u64;
                std::fs::write(&dest, &bytes)
                    .map_err(|e| format!("Failed saving {safe_fname}: {e}"))?;
                downloaded_any = true;
            }
            if downloaded_any {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Matches a repository tree against `PlayerCharacterData/`, `WeaponData/<Category>/`,
/// `NPCData/`, `EnemyData/`, or `zeroruka/GI-Assets`'s `Models/Characters/`.
pub(super) fn extract_matching_asset_prefix(
    tree_paths: &[String],
    is_gi_assets_layout: bool,
    lower_tokens: &[String],
) -> Option<(String, String)> {
    let normalize = |seg: &str| -> String {
        seg.chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase()
    };
    if is_gi_assets_layout {
        let mut root_match: Option<(String, String)> = None;
        for path in tree_paths {
            let parts: Vec<&str> = path.split('/').collect();
            if parts.len() >= 4
                && parts[0] == "Models"
                && parts[1] == "Characters"
                && lower_tokens.iter().any(|tok| tok == &normalize(parts[2]))
            {
                let name = parts[2].to_string();
                if parts.len() >= 5 && parts[3].eq_ignore_ascii_case("Default") {
                    return Some((name.clone(), format!("Models/Characters/{name}/Default/")));
                }
                if parts.len() == 4 && root_match.is_none() {
                    root_match = Some((name.clone(), format!("Models/Characters/{name}/")));
                }
            }
        }
        return root_match;
    }
    const DIRECT_ROOTS: &[&str] = &["PlayerCharacterData", "NPCData", "EnemyData"];
    for root in DIRECT_ROOTS {
        for path in tree_paths {
            let parts: Vec<&str> = path.split('/').collect();
            if parts.len() == 3
                && parts[0] == *root
                && lower_tokens.iter().any(|tok| tok == &normalize(parts[1]))
            {
                let name = parts[1].to_string();
                return Some((name.clone(), format!("{root}/{name}/")));
            }
        }
    }
    for path in tree_paths {
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() == 4
            && parts[0] == "WeaponData"
            && lower_tokens.iter().any(|tok| tok == &normalize(parts[2]))
        {
            let name = parts[2].to_string();
            return Some((name.clone(), format!("WeaponData/{}/{name}/", parts[1])));
        }
    }
    None
}

fn try_download_from_repo(
    game_type: GameType,
    game_cache_dir: &Path,
    owner: &str,
    repo: &str,
    branch: &str,
    char_tokens: &[String],
    client: &reqwest::blocking::Client,
) -> Result<bool, String> {
    let is_gi_assets_layout = repo.eq_ignore_ascii_case("GI-Assets");
    let tree_prefix = if is_gi_assets_layout {
        "Models/Characters/"
    } else {
        ""
    };
    let tree_paths = fetch_or_load_tree(game_cache_dir, owner, repo, branch, tree_prefix, client)?;

    let lower_tokens: Vec<String> = char_tokens.iter().map(|t| t.to_ascii_lowercase()).collect();
    let Some((char_folder, prefix_path)) =
        extract_matching_asset_prefix(&tree_paths, is_gi_assets_layout, &lower_tokens)
    else {
        return Ok(false);
    };
    let Some(safe_char_folder) = sanitize_filename(&char_folder) else {
        return Ok(false);
    };
    let max_files = if game_type == GameType::Wwmi {
        24
    } else if game_type == GameType::Srmi {
        20
    } else {
        MAX_DOWNLOAD_FILES
    };
    let to_download: Vec<&String> = tree_paths
        .iter()
        .filter(|p| p.starts_with(&prefix_path))
        .filter(|p| {
            let fname = p.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
            if is_gi_assets_layout {
                if p[prefix_path.len()..].contains('/') {
                    return false;
                }
                fname.ends_with(".fbx")
                    || (fname.contains("face")
                        && fname.contains("diffuse")
                        && fname.ends_with(".png"))
            } else if game_type == GameType::Wwmi {
                fname == "metadata.json"
                    || (fname.starts_with("component ")
                        && (fname.ends_with(".fmt")
                            || fname.ends_with(".vb")
                            || fname.ends_with(".ib")))
                    || (fname.starts_with("components-") && fname.ends_with(".dds"))
            } else {
                let want_part = is_target_file_name(&fname, game_type)
                    || (game_type == GameType::Srmi
                        && fname.contains("hair")
                        && !fname.contains("shadow"));
                fname == "hash.json"
                    || (want_part
                        && (fname.ends_with(".txt")
                            || fname.contains("diffuse") && fname.ends_with(".dds")))
            }
        })
        .take(max_files)
        .collect();

    if to_download.is_empty() {
        return Ok(false);
    }

    let dest_dir = game_cache_dir.join(&safe_char_folder);
    std::fs::create_dir_all(&dest_dir).map_err(|e| format!("Failed to create cache dir: {e}"))?;

    let mut total_bytes: u64 = 0;
    let mut downloaded_any = false;
    for rel in to_download {
        let fname = rel.rsplit('/').next().unwrap_or("");
        let Some(safe_fname) = sanitize_filename(fname) else {
            continue;
        };
        let dest = dest_dir.join(&safe_fname);
        if dest.is_file() {
            downloaded_any = true;
            continue;
        }
        let encoded_rel = encode_github_path(rel);
        let raw_url =
            format!("https://raw.githubusercontent.com/{owner}/{repo}/{branch}/{encoded_rel}");
        let parsed_raw_url =
            reqwest::Url::parse(&raw_url).map_err(|e| format!("Invalid asset URL: {e}"))?;
        validate_base_asset_url(&parsed_raw_url)?;
        let resp = client
            .get(parsed_raw_url)
            .send()
            .map_err(|e| format!("Failed to download {safe_fname}: {e}"))?;
        validate_base_asset_url(resp.url())?;
        if !resp.status().is_success() {
            continue;
        }
        let remaining = MAX_DOWNLOAD_TOTAL_BYTES.saturating_sub(total_bytes);
        let bytes = read_blocking_bytes_capped(resp, remaining, &safe_fname)
            .map_err(|_| "Base asset download exceeded 30 MB limit".to_string())?;
        total_bytes += bytes.len() as u64;
        std::fs::write(&dest, &bytes).map_err(|e| format!("Failed saving {safe_fname}: {e}"))?;
        downloaded_any = true;
    }

    Ok(downloaded_any)
}

fn has_cached_fbx_matching(game_cache_dir: &Path, archetype_tag: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(game_cache_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let dir = entry.path();
        for sub in [dir.clone(), dir.join("Default")] {
            let Ok(files) = std::fs::read_dir(&sub) else {
                continue;
            };
            for f in files.flatten() {
                if f.file_type().is_ok_and(|t| t.is_file() && !t.is_symlink()) {
                    let lower = f.file_name().to_string_lossy().to_ascii_lowercase();
                    if lower.ends_with(".fbx") && lower.contains(archetype_tag) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub(super) fn try_download_character_assets(
    game_type: GameType,
    app_data_dir: &Path,
    char_tokens: &[String],
) -> Result<bool, String> {
    let Some((owner, repo, branch)) = repo_for_game(game_type) else {
        return Ok(false);
    };
    let Some(slug) = game_slug(game_type) else {
        return Ok(false);
    };
    if char_tokens.is_empty() {
        return Ok(false);
    }

    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error("Too many redirects while downloading base assets");
        }
        match validate_base_asset_url(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(err) => attempt.error(err),
        }
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .user_agent(USER_AGENT)
        .redirect(redirect_policy)
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let game_cache_dir = base_assets_cache_root(app_data_dir).join(slug);
    let primary = try_download_from_repo(
        game_type,
        &game_cache_dir,
        owner,
        repo,
        branch,
        char_tokens,
        &client,
    );
    match primary {
        Ok(true) => Ok(true),
        primary_res => {
            if game_type == GameType::Gimi {
                if let Ok(true) =
                    try_download_gimi_fbx_via_html_fallback(&game_cache_dir, char_tokens, &client)
                {
                    return Ok(true);
                }
            }
            if let Some((m_owner, m_repo, m_branch)) = mirror_repo_for_game(game_type) {
                if let Ok(true) = try_download_from_repo(
                    game_type,
                    &game_cache_dir,
                    m_owner,
                    m_repo,
                    m_branch,
                    char_tokens,
                    &client,
                ) {
                    // Mirror repos (e.g. GI-Model-Importer-Assets) provide FaceDiffuse.dds without `.fbx`.
                    // Ensure a matching-archetype template `.fbx` is cached so head proportions & UV match.
                    if game_type == GameType::Gimi {
                        let archetype = super::infer_gimi_archetype(char_tokens);
                        let archetype_tag = format!("_{archetype}_");
                        let has_matching_fbx =
                            has_cached_fbx_matching(&game_cache_dir, &archetype_tag);
                        if !has_matching_fbx {
                            let template_candidates: &[&str] = match archetype {
                                "loli" => &["Klee", "Qiqi"],
                                "lady" => &["Eula", "Clorinde", "Jean"],
                                "boy" => &["Aether", "Albedo"],
                                "male" => &["Diluc", "Kaeya", "Baizhu"],
                                _ => &["Amber", "Ganyu"],
                            };
                            for candidate in template_candidates {
                                let template_tokens = vec![(*candidate).to_string()];
                                let ok = try_download_from_repo(
                                    game_type,
                                    &game_cache_dir,
                                    owner,
                                    repo,
                                    branch,
                                    &template_tokens,
                                    &client,
                                )
                                .or_else(|_| {
                                    try_download_gimi_fbx_via_html_fallback(
                                        &game_cache_dir,
                                        &template_tokens,
                                        &client,
                                    )
                                });
                                if matches!(ok, Ok(true)) {
                                    break;
                                }
                            }
                        }
                    }
                    return Ok(true);
                }
            }
            primary_res
        }
    }
}
