//! Reviewed, manual imports for data-only catalog packs.
//!
//! A pack can arrive from a public GitHub release or a user-selected ZIP.
//! Both paths share the same bounded staging and validation path; activation
//! is always tied to the reviewed staging token.

use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use compress_tools::{ArchiveContents, ArchiveIteratorBuilder};

use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::asset_pack::{CatalogPack, CatalogPackRefreshResult, CatalogPackReview};
use super::pack_swap::PackSwap;
use crate::shared::errors::ScannerError;

#[path = "catalog_import_cleanup.rs"]
mod cleanup;
pub use cleanup::discard;

#[cfg(not(test))]
pub fn start_cleanup(app: &tauri::AppHandle) {
    cleanup::start_cleanup(app);
}

const ZIP_ASSET_NAME: &str = "catalog-pack.zip";
const STAGING_TTL: Duration = Duration::from_secs(10 * 60);
const MAX_RELEASE_METADATA_BYTES: usize = 1_024 * 1_024;
pub(crate) const MAX_ARCHIVE_BYTES: usize = 75 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_UNCOMPRESSED_BYTES: u64 = 150 * 1024 * 1024;
const MAX_PENDING_IMPORTS: usize = 3;

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CatalogImportPreview {
    pub staging_token: String,
    pub source_kind: String,
    pub source_label: String,
    pub source_url: Option<String>,
    pub release_tag: Option<String>,
    pub review: CatalogPackReview,
    pub replaces_active_pack: bool,
}

#[derive(Debug, Clone)]
pub struct InstalledCatalogProvenance {
    pub source_kind: String,
    pub source_url: Option<String>,
    pub repository: Option<String>,
    pub release_tag: Option<String>,
    pub archive_digest: String,
}

#[derive(Clone)]
struct PendingImport {
    staging_path: PathBuf,
    source_kind: String,
    source_url: Option<String>,
    repository: Option<String>,
    release_tag: Option<String>,
    archive_digest: String,
    expires_at: Instant,
}

#[derive(Default)]
pub struct CatalogImportState {
    pending: tokio::sync::Mutex<HashMap<String, PendingImport>>,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    id: u64,
    name: String,
}

pub async fn preview_github(
    state: &CatalogImportState,
    app_data_dir: &Path,
    source_url: &str,
) -> Result<CatalogImportPreview, ScannerError> {
    let source = GithubReleaseSource::parse(source_url)?;
    let release = fetch_release(&source).await?;
    let zip_asset_id = find_asset(&release.assets, ZIP_ASSET_NAME)?;
    let client = github_import_client()?;
    let archive =
        download_asset(&client, &source.repository, zip_asset_id, MAX_ARCHIVE_BYTES).await?;
    stage_archive(
        state,
        app_data_dir,
        archive,
        PendingSource {
            source_kind: "community".to_string(),
            source_url: Some(source.original),
            repository: Some(source.repository),
            release_tag: Some(release.tag_name),
        },
    )
    .await
}

pub async fn preview_local_archive(
    state: &CatalogImportState,
    app_data_dir: &Path,
    archive_path: &Path,
) -> Result<CatalogImportPreview, ScannerError> {
    let archive_path = archive_path.to_path_buf();
    let source_label = archive_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("catalog-pack.zip")
        .to_string();
    let archive = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, ScannerError> {
        validate_local_archive_path(&archive_path)?;
        let archive_metadata = std::fs::metadata(&archive_path)?;
        if archive_metadata.len() > MAX_ARCHIVE_BYTES as u64 {
            return Err(ScannerError::Validation(
                "Catalog ZIP exceeds the size limit".to_string(),
            ));
        }
        let archive = std::fs::read(&archive_path)?;
        if archive.len() > MAX_ARCHIVE_BYTES {
            return Err(ScannerError::Validation(
                "Catalog ZIP exceeds the size limit".to_string(),
            ));
        }
        Ok(archive)
    })
    .await
    .map_err(|error| ScannerError::Io(format!("Catalog archive read worker failed: {error}")))??;
    stage_archive(
        state,
        app_data_dir,
        archive,
        PendingSource {
            source_kind: "local".to_string(),
            source_url: None,
            repository: Some(source_label),
            release_tag: None,
        },
    )
    .await
}

pub(crate) async fn activate_staged_pack(
    app_data_dir: &Path,
    staging_path: &Path,
    pool: &sqlx::SqlitePool,
    provenance: &InstalledCatalogProvenance,
) -> Result<(), ScannerError> {
    let mut transaction = pool.begin().await?;
    record_provenance(&mut transaction, provenance).await?;
    let mut swap = PackSwap::begin(app_data_dir, staging_path)?;
    if let Err(error) = transaction.commit().await {
        swap.rollback().map_err(|rollback| {
            ScannerError::Io(format!(
                "Catalog database commit failed ({error}); rollback failed: {rollback}"
            ))
        })?;
        return Err(error.into());
    }
    swap.commit();
    Ok(())
}

pub async fn install(
    state: &CatalogImportState,
    app_data_dir: &Path,
    staging_token: &str,
    pool: &sqlx::SqlitePool,
) -> Result<CatalogPackRefreshResult, ScannerError> {
    let mut pending_entries = state.pending.lock().await;
    let pending = pending_entries.get(staging_token).cloned().ok_or_else(|| {
        ScannerError::Validation(
            "Catalog review has expired. Check the pack again before installing.".to_string(),
        )
    })?;
    if Instant::now() > pending.expires_at {
        cleanup::remove_staging(app_data_dir, &pending.staging_path)?;
        pending_entries.remove(staging_token);
        return Err(ScannerError::Validation(
            "Catalog review has expired. Check the pack again before installing.".to_string(),
        ));
    }
    // Confirm the staged content immediately before the atomic swap. The
    // original URL or ZIP is never re-read after the user has reviewed it.
    let review = CatalogPack::load_from_root(pending.staging_path.clone())?.review()?;
    let provenance = InstalledCatalogProvenance {
        source_kind: pending.source_kind,
        source_url: pending.source_url,
        repository: pending.repository,
        release_tag: pending.release_tag,
        archive_digest: pending.archive_digest,
    };
    activate_staged_pack(app_data_dir, &pending.staging_path, pool, &provenance).await?;
    pending_entries.remove(staging_token);
    Ok(CatalogPackRefreshResult {
        state: "ready".to_string(),
        entries: review.entries,
    })
}

async fn record_provenance(
    connection: &mut sqlx::SqliteConnection,
    provenance: &InstalledCatalogProvenance,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO catalog_pack_provenance (singleton, source_kind, source_url, repository, release_tag, asset_name, asset_digest)
         VALUES (1, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(singleton) DO UPDATE SET source_kind = excluded.source_kind, source_url = excluded.source_url,
             repository = excluded.repository, release_tag = excluded.release_tag, asset_name = excluded.asset_name,
             asset_digest = excluded.asset_digest, installed_at = CURRENT_TIMESTAMP",
    )
    .bind(&provenance.source_kind)
    .bind(&provenance.source_url)
    .bind(&provenance.repository)
    .bind(&provenance.release_tag)
    .bind(ZIP_ASSET_NAME)
    .bind(&provenance.archive_digest)
    .execute(connection)
    .await?;
    Ok(())
}

struct PendingSource {
    source_kind: String,
    source_url: Option<String>,
    repository: Option<String>,
    release_tag: Option<String>,
}

async fn stage_archive(
    state: &CatalogImportState,
    app_data_dir: &Path,
    archive: Vec<u8>,
    source: PendingSource,
) -> Result<CatalogImportPreview, ScannerError> {
    cleanup::prune(state, app_data_dir).await?;
    // Commands and cleanup hold CatalogUpdateState for the entire operation.
    if state.pending.lock().await.len() >= MAX_PENDING_IMPORTS {
        return Err(ScannerError::Validation(
            "Too many catalog reviews. Cancel an existing review or wait for it to expire."
                .to_string(),
        ));
    }
    if archive.len() > MAX_ARCHIVE_BYTES {
        return Err(ScannerError::Validation(
            "Catalog ZIP exceeds the size limit".to_string(),
        ));
    }
    let staging_path = app_data_dir.join(format!(".catalog-import-staging-{}", Uuid::new_v4()));
    let worker_app_data_dir = app_data_dir.to_path_buf();
    let worker_staging_path = staging_path.clone();
    let (review, archive_digest, replaces_active_pack) = tokio::task::spawn_blocking(
        move || -> Result<(crate::modules::workspace::application::scanner::master_db::asset_pack::CatalogPackReview, String, bool), ScannerError> {
            let result = (|| {
                std::fs::create_dir_all(&worker_staging_path)?;
                extract_archive(&archive, &worker_staging_path)?;
                let pack = CatalogPack::load_from_root(worker_staging_path.clone())?;
                let review = pack.review()?;
                if review.entries == 0 {
                    return Err(ScannerError::Validation(
                        "Catalog pack does not contain supported catalog entries".to_string(),
                    ));
                }
                Ok(review)
            })();
            match result {
                Ok(review) => {
                    let archive_digest = format!("{:x}", Sha256::digest(&archive));
                    let replaces_active_pack = CatalogPack::root(&worker_app_data_dir).exists();
                    Ok((review, archive_digest, replaces_active_pack))
                }
                Err(error) => {
                    if let Err(cleanup_error) =
                        cleanup::remove_staging(&worker_app_data_dir, &worker_staging_path)
                    {
                        log::warn!("Failed to clean rejected catalog staging: {cleanup_error}");
                    }
                    Err(error)
                }
            }
        },
    )
    .await
    .map_err(|error| ScannerError::Io(format!("Catalog archive stage worker failed: {error}")))??;
    let staging_token = Uuid::new_v4().to_string();
    let source_label = source
        .repository
        .clone()
        .unwrap_or_else(|| "Local ZIP".to_string());
    let release_tag = source.release_tag.clone();
    state.pending.lock().await.insert(
        staging_token.clone(),
        PendingImport {
            staging_path,
            source_kind: source.source_kind.clone(),
            source_url: source.source_url.clone(),
            repository: source.repository,
            release_tag: source.release_tag,
            archive_digest,
            expires_at: Instant::now() + STAGING_TTL,
        },
    );
    Ok(CatalogImportPreview {
        staging_token,
        source_kind: source.source_kind,
        source_label,
        source_url: source.source_url,
        release_tag,
        review,
        replaces_active_pack,
    })
}

fn validate_local_archive_path(path: &Path) -> Result<(), ScannerError> {
    if !path.is_file() {
        return Err(ScannerError::Validation(
            "Choose a local catalog ZIP file".to_string(),
        ));
    }
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
    {
        return Err(ScannerError::Validation(
            "Choose a catalog file with the .zip extension".to_string(),
        ));
    }
    Ok(())
}

pub(super) struct GithubReleaseSource {
    pub(super) repository: String,
    release_api: String,
    pub(super) original: String,
}

impl GithubReleaseSource {
    pub(super) fn parse(value: &str) -> Result<Self, ScannerError> {
        let url = reqwest::Url::parse(value.trim()).map_err(|_| {
            ScannerError::Validation("Enter a public GitHub repository or release URL".to_string())
        })?;
        let host = url
            .host_str()
            .map(|h| crate::platform::net::normalize_host(h).to_ascii_lowercase());
        if url.scheme() != "https"
            || !matches!(url.port(), None | Some(443))
            || !url.username().is_empty()
            || url.password().is_some()
            || !matches!(host.as_deref(), Some("github.com") | Some("www.github.com"))
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ScannerError::Validation(
                "Enter a public HTTPS GitHub repository or release URL".to_string(),
            ));
        }
        let parts = url
            .path_segments()
            .map(|segments| segments.filter(|part| !part.is_empty()).collect::<Vec<_>>())
            .unwrap_or_default();
        let (owner, repository, suffix) = match parts.as_slice() {
            [owner, repository] => (*owner, *repository, None),
            [owner, repository, "releases", "latest"] => (*owner, *repository, None),
            [owner, repository, "releases", "tag", tag] if !tag.is_empty() => {
                (*owner, *repository, Some(*tag))
            }
            _ => return Err(ScannerError::Validation("Use https://github.com/owner/repository, /releases/latest, or /releases/tag/version".to_string())),
        };
        if !is_repo_part(owner) || !is_repo_part(repository) {
            return Err(ScannerError::Validation(
                "GitHub repository URL contains an invalid owner or repository name".to_string(),
            ));
        }
        let repo = format!("{owner}/{repository}");
        let release_api = suffix.map_or_else(
            || format!("https://api.github.com/repos/{repo}/releases/latest"),
            |tag| {
                format!(
                    "https://api.github.com/repos/{repo}/releases/tags/{}",
                    urlencoding::encode(tag)
                )
            },
        );
        Ok(Self {
            repository: repo,
            release_api,
            original: url.into(),
        })
    }
}

fn is_repo_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

async fn fetch_release(source: &GithubReleaseSource) -> Result<GithubRelease, ScannerError> {
    let client = github_import_client()?;
    let response = client
        .get(&source.release_api)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(network_error)?
        .error_for_status()
        .map_err(network_error)?;
    let bytes = read_response_limited(response, MAX_RELEASE_METADATA_BYTES).await?;
    let release: GithubRelease =
        serde_json::from_slice(&bytes).map_err(|error| ScannerError::Parse {
            what: "GitHub release metadata".to_string(),
            detail: error.to_string(),
        })?;
    if release.draft || release.prerelease {
        return Err(ScannerError::Validation(
            "Catalog release must be a published stable release".to_string(),
        ));
    }
    Ok(release)
}

fn find_asset(assets: &[GithubAsset], expected: &str) -> Result<u64, ScannerError> {
    let matches = assets
        .iter()
        .filter(|asset| asset.name == expected)
        .map(|asset| asset.id)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [id] => Ok(*id),
        [] => Err(ScannerError::Validation(format!(
            "Release does not include required asset '{expected}'"
        ))),
        _ => Err(ScannerError::Validation(format!(
            "Release has multiple '{expected}' assets"
        ))),
    }
}

async fn download_asset(
    client: &reqwest::Client,
    repository: &str,
    asset_id: u64,
    limit: usize,
) -> Result<Vec<u8>, ScannerError> {
    let url = format!("https://api.github.com/repos/{repository}/releases/assets/{asset_id}");
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/octet-stream")
        .send()
        .await
        .map_err(network_error)?
        .error_for_status()
        .map_err(network_error)?;
    if !is_allowed_delivery_url(response.url()) {
        return Err(ScannerError::Security(
            "Catalog asset redirect left an approved GitHub delivery host".to_string(),
        ));
    }
    read_response_limited(response, limit).await
}

pub(crate) fn github_import_client() -> Result<reqwest::Client, ScannerError> {
    build_github_client("EMMM catalog importer")
}

pub(crate) fn build_github_client(user_agent: &str) -> Result<reqwest::Client, ScannerError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("Too many redirects while fetching GitHub catalog");
            }
            if is_allowed_delivery_url(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .user_agent(user_agent)
        .build()
        .map_err(|error| {
            ScannerError::Network(format!(
                "Could not initialize GitHub catalog client: {error}"
            ))
        })
}

pub(crate) fn is_allowed_delivery_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && matches!(url.port(), None | Some(443))
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(is_allowed_delivery_host)
}

pub(crate) fn is_allowed_delivery_host(host: &str) -> bool {
    let lower = crate::platform::net::normalize_host(host).to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "api.github.com"
            | "github-releases.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "objects.githubusercontent.com"
    )
}

pub(crate) async fn read_response_limited(
    response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, ScannerError> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(ScannerError::Validation(
            "Catalog release response exceeds the size limit".to_string(),
        ));
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(network_error)?;
        if body
            .len()
            .checked_add(chunk.len())
            .is_none_or(|size| size > limit)
        {
            return Err(ScannerError::Validation(
                "Catalog release response exceeds the size limit".to_string(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(crate) fn network_error(error: reqwest::Error) -> ScannerError {
    if error.is_timeout() {
        ScannerError::Network("Catalog request timed out".to_string())
    } else {
        ScannerError::Network("Could not reach GitHub's public release API".to_string())
    }
}

pub(crate) fn extract_archive(bytes: &[u8], destination: &Path) -> Result<(), ScannerError> {
    extract_catalog_archive(bytes, destination, "Catalog archive")
}

struct CatalogOpenEntry {
    is_dir: bool,
    file: Option<std::fs::File>,
}

pub(super) fn extract_catalog_archive(
    bytes: &[u8],
    destination: &Path,
    label: &str,
) -> Result<(), ScannerError> {
    let parse_error = |detail: String| ScannerError::Parse {
        what: label.to_ascii_lowercase(),
        detail,
    };
    let mut iterator = ArchiveIteratorBuilder::new(Cursor::new(bytes))
        .mtree_format(false)
        .build()
        .map_err(|error| parse_error(error.to_string()))?;

    let mut entry_count = 0_usize;
    let mut written = HashSet::new();
    let mut total_uncompressed = 0_u64;
    let mut current: Option<CatalogOpenEntry> = None;

    for content in iterator.by_ref() {
        match content {
            ArchiveContents::StartOfEntry(name, stat) => {
                if current.is_some() {
                    return Err(parse_error(
                        "archive started an entry before ending the previous entry".to_string(),
                    ));
                }
                entry_count += 1;
                if entry_count > MAX_ARCHIVE_ENTRIES {
                    return Err(ScannerError::Validation(format!(
                        "{label} contains too many entries"
                    )));
                }
                if stat.st_nlink > 1 {
                    return Err(ScannerError::Security(format!(
                        "{label} contains a hard link"
                    )));
                }
                let is_dir = match stat.st_mode as u32 & 0o170000 {
                    0o120000 => {
                        return Err(ScannerError::Security(format!(
                            "{label} contains a symbolic link"
                        )));
                    }
                    0o040000 => true,
                    0o100000 => false,
                    0 => name.ends_with('/') || name.ends_with('\\'),
                    _ => {
                        return Err(ScannerError::Security(format!(
                            "{label} contains an unsupported entry type"
                        )));
                    }
                };
                let path = sanitize_catalog_entry_path(&name, is_dir, label)?;
                if is_dir {
                    if !is_allowed_directory(&path) {
                        return Err(ScannerError::Validation(format!(
                            "{label} contains an unsupported directory"
                        )));
                    }
                    std::fs::create_dir_all(destination.join(&path))?;
                    current = Some(CatalogOpenEntry {
                        is_dir: true,
                        file: None,
                    });
                    continue;
                }
                if !is_allowed_file(&path) {
                    return Err(ScannerError::Validation(format!(
                        "{label} contains an unsupported file"
                    )));
                }
                let announced = stat.st_size.max(0) as u64;
                if total_uncompressed
                    .checked_add(announced)
                    .is_none_or(|total| total > MAX_UNCOMPRESSED_BYTES)
                {
                    return Err(ScannerError::Validation(format!("{label} is too large")));
                }
                if !written.insert(path.clone()) {
                    return Err(ScannerError::Validation(format!(
                        "{label} contains duplicate files"
                    )));
                }
                let target = destination.join(&path);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(target)?;
                current = Some(CatalogOpenEntry {
                    is_dir: false,
                    file: Some(file),
                });
            }
            ArchiveContents::DataChunk(chunk) => {
                let entry = current.as_mut().ok_or_else(|| {
                    parse_error("archive produced data outside an entry".to_string())
                })?;
                if entry.is_dir {
                    return Err(ScannerError::Security(format!(
                        "{label} directory entry contained file data"
                    )));
                }
                total_uncompressed = total_uncompressed
                    .checked_add(chunk.len() as u64)
                    .ok_or_else(|| ScannerError::Validation(format!("{label} is too large")))?;
                if total_uncompressed > MAX_UNCOMPRESSED_BYTES {
                    return Err(ScannerError::Validation(format!("{label} is too large")));
                }
                entry
                    .file
                    .as_mut()
                    .ok_or_else(|| parse_error("archive output file was not open".to_string()))?
                    .write_all(&chunk)?;
            }
            ArchiveContents::EndOfEntry => {
                if let Some(mut entry) = current.take() {
                    if let Some(file) = entry.file.as_mut() {
                        file.flush()?;
                    }
                }
            }
            ArchiveContents::Err(error) => {
                return Err(parse_error(error.to_string()));
            }
        }
    }
    iterator
        .close()
        .map_err(|error| parse_error(error.to_string()))?;
    if current.is_some() {
        return Err(parse_error(
            "archive ended before the current entry completed".to_string(),
        ));
    }
    Ok(())
}

fn sanitize_catalog_entry_path(
    entry_name: &str,
    is_dir: bool,
    label: &str,
) -> Result<PathBuf, ScannerError> {
    let unsafe_err = || ScannerError::Security(format!("{label} contains an unsafe path"));
    if entry_name.is_empty()
        || entry_name.contains('\0')
        || entry_name.starts_with('/')
        || entry_name.starts_with('\\')
    {
        return Err(unsafe_err());
    }
    let trimmed = if is_dir {
        entry_name.strip_suffix(['/', '\\']).unwrap_or(entry_name)
    } else {
        entry_name
    };
    if trimmed.is_empty() {
        return Err(unsafe_err());
    }
    let mut path = PathBuf::new();
    for component in trimmed.split(['/', '\\']) {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.contains(':')
            || component
                .chars()
                .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err(unsafe_err());
        }
        path.push(component);
    }
    Ok(path)
}

fn is_allowed_directory(path: &Path) -> bool {
    let components = path.components().collect::<Vec<_>>();
    matches!(components.as_slice(), [Component::Normal(root)] if *root == "catalog" || *root == "assets")
        || matches!(components.as_slice(), [Component::Normal(root), Component::Normal(_)] if *root == "assets")
        || matches!(components.as_slice(), [Component::Normal(root), Component::Normal(_), Component::Normal(category)] if *root == "assets" && matches!(category.to_str(), Some("characters" | "weapons")))
}

pub(super) fn is_allowed_file(path: &Path) -> bool {
    let components = path.components().collect::<Vec<_>>();
    if path == Path::new("manifest.json") {
        return true;
    }
    match components.as_slice() {
        [Component::Normal(root), Component::Normal(name)] if *root == "catalog" => {
            name.to_str().is_some_and(|name| name.ends_with(".json"))
        }
        [Component::Normal(root), Component::Normal(_), Component::Normal(category), Component::Normal(name)]
            if *root == "assets" && matches!(category.to_str(), Some("characters" | "weapons")) =>
        {
            name.to_str().is_some_and(|name| {
                name.rsplit_once('.').is_some_and(|(stem, extension)| {
                    !stem.is_empty()
                        && matches!(
                            extension.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "webp" | "gif"
                        )
                })
            })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{is_allowed_file, validate_local_archive_path, GithubReleaseSource};
    use crate::modules::workspace::application::scanner::master_db::test_support::{
        catalog_archive, catalog_pool, write_catalog,
    };
    use std::path::Path;

    async fn preview_fixture(
        state: &super::CatalogImportState,
        root: &Path,
    ) -> super::CatalogImportPreview {
        super::stage_archive(
            state,
            root,
            catalog_archive("new-pack"),
            super::PendingSource {
                source_kind: "local".to_string(),
                source_url: None,
                repository: None,
                release_tag: None,
            },
        )
        .await
        .unwrap()
    }

    #[test]
    fn github_release_source_accepts_only_public_repository_release_urls() {
        let repository = GithubReleaseSource::parse("https://github.com/example/catalog-pack")
            .expect("repository URL should be accepted");
        assert_eq!(repository.repository, "example/catalog-pack");
        assert!(repository.release_api.ends_with("/releases/latest"));

        let tagged = GithubReleaseSource::parse(
            "https://github.com/example/catalog-pack/releases/tag/v1.2.3",
        )
        .expect("tag URL should be accepted");
        assert!(tagged.release_api.ends_with("/releases/tags/v1.2.3"));
    }

    #[test]
    fn github_release_source_rejects_raw_and_ambiguous_urls() {
        for url in [
            "http://github.com/example/catalog-pack",
            "https://raw.githubusercontent.com/example/catalog-pack/main/manifest.json",
            "https://github.com/example/catalog-pack/archive/refs/heads/main.zip",
            "https://github.com/example/catalog-pack?download=1",
        ] {
            assert!(GithubReleaseSource::parse(url).is_err(), "{url}");
        }
    }

    #[test]
    fn archive_file_allowlist_rejects_executables_and_nested_catalogs() {
        assert!(is_allowed_file(Path::new("manifest.json")));
        assert!(is_allowed_file(Path::new("catalog/gimi.json")));
        assert!(is_allowed_file(Path::new(
            "assets/gimi/characters/amber.webp"
        )));
        assert!(!is_allowed_file(Path::new(
            "assets/gimi/characters/amber.svg"
        )));
        assert!(!is_allowed_file(Path::new("assets/gimi/amber.webp")));
        assert!(!is_allowed_file(Path::new(
            "images/gimi/characters/amber.webp"
        )));
        assert!(!is_allowed_file(Path::new("catalog/nested/gimi.json")));
        assert!(!is_allowed_file(Path::new("catalog/installer.exe")));
        assert!(!is_allowed_file(Path::new("script.js")));
    }

    #[test]
    fn local_import_requires_a_zip_file() {
        assert!(validate_local_archive_path(Path::new("missing-catalog.zip")).is_err());
        assert!(validate_local_archive_path(Path::new("catalog.json")).is_err());
    }

    #[tokio::test]
    async fn failed_staged_validation_preserves_the_review_token() {
        let root = tempfile::tempdir().unwrap();
        let staging = root
            .path()
            .join(format!(".catalog-import-staging-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&staging).unwrap();
        let state = super::CatalogImportState::default();
        state.pending.lock().await.insert(
            "review".to_string(),
            super::PendingImport {
                staging_path: staging.clone(),
                source_kind: "local".to_string(),
                source_url: None,
                repository: None,
                release_tag: None,
                archive_digest: "fixture".to_string(),
                expires_at: std::time::Instant::now() + super::STAGING_TTL,
            },
        );
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        assert!(super::install(&state, root.path(), "review", &pool)
            .await
            .is_err());
        assert!(state.pending.lock().await.contains_key("review"));
        assert!(staging.is_dir());
    }

    #[tokio::test]
    async fn failed_database_commit_restores_pack_and_allows_retry() {
        let root = tempfile::tempdir().unwrap();
        let active = super::CatalogPack::root(root.path());
        write_catalog(&active, "old-pack");
        let pool = catalog_pool().await;
        sqlx::raw_sql("PRAGMA foreign_keys = ON;
            CREATE TABLE guard_parent (id TEXT PRIMARY KEY);
            CREATE TABLE guard_child (id TEXT REFERENCES guard_parent(id) DEFERRABLE INITIALLY DEFERRED);
            CREATE TRIGGER fail_commit AFTER INSERT ON catalog_pack_provenance
            BEGIN INSERT INTO guard_child VALUES ('missing'); END;")
            .execute(&pool).await.unwrap();
        let state = super::CatalogImportState::default();
        let preview = preview_fixture(&state, root.path()).await;
        let staging = state.pending.lock().await[&preview.staging_token]
            .staging_path
            .clone();
        assert!(
            super::install(&state, root.path(), &preview.staging_token, &pool)
                .await
                .is_err()
        );
        assert_eq!(
            super::CatalogPack::load(root.path())
                .unwrap()
                .review()
                .unwrap()
                .pack_id,
            "old-pack"
        );
        assert!(state
            .pending
            .lock()
            .await
            .contains_key(&preview.staging_token));
        assert!(staging.exists());
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM catalog_pack_provenance")
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
        sqlx::query("DROP TRIGGER fail_commit")
            .execute(&pool)
            .await
            .unwrap();
        let result = super::install(&state, root.path(), &preview.staging_token, &pool)
            .await
            .unwrap();
        assert_eq!(result.entries, 1);
        assert_eq!(
            super::CatalogPack::load(root.path())
                .unwrap()
                .review()
                .unwrap()
                .pack_id,
            "new-pack"
        );
        assert!(!staging.exists());
        assert!(state.pending.lock().await.is_empty());
        let thumbnails: Vec<String> =
            sqlx::query_scalar("SELECT thumbnail_path FROM objects ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(thumbnails, ["old-catalog.png", "user.png"]);
        assert!(
            super::install(&state, root.path(), &preview.staging_token, &pool)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn previews_are_bounded_and_discard_releases_storage_idempotently() {
        let root = tempfile::tempdir().unwrap();
        let state = super::CatalogImportState::default();
        for _ in 0..super::MAX_PENDING_IMPORTS {
            preview_fixture(&state, root.path()).await;
        }
        let rejected = super::stage_archive(
            &state,
            root.path(),
            catalog_archive("extra"),
            super::PendingSource {
                source_kind: "local".to_string(),
                source_url: None,
                repository: None,
                release_tag: None,
            },
        )
        .await;
        assert!(rejected.is_err());
        assert_eq!(
            std::fs::read_dir(root.path()).unwrap().count(),
            super::MAX_PENDING_IMPORTS
        );
        let (token, path) = {
            let pending = state.pending.lock().await;
            let (token, item) = pending.iter().next().unwrap();
            (token.clone(), item.staging_path.clone())
        };
        super::discard(&state, root.path(), &token).await.unwrap();
        super::discard(&state, root.path(), &token).await.unwrap();
        assert!(!path.exists());
        preview_fixture(&state, root.path()).await;
        assert_eq!(state.pending.lock().await.len(), super::MAX_PENDING_IMPORTS);
    }

    #[tokio::test]
    async fn expired_preview_removes_token_and_directory() {
        let root = tempfile::tempdir().unwrap();
        let state = super::CatalogImportState::default();
        let preview = preview_fixture(&state, root.path()).await;
        let path = {
            let mut pending = state.pending.lock().await;
            let item = pending.get_mut(&preview.staging_token).unwrap();
            item.expires_at = std::time::Instant::now() - std::time::Duration::from_secs(1);
            item.staging_path.clone()
        };
        super::cleanup::prune(&state, root.path()).await.unwrap();
        assert!(state.pending.lock().await.is_empty());
        assert!(!path.exists());
    }
}
