//! Verified one-click portable XXMI Launcher installer.
//!
//! Only runs on explicit user action, enforces HTTPS GitHub host allowlisting on
//! every redirect hop, verifies SHA-256 (from `digest` or companion `.sha256`
//! asset) when published by upstream, validates every archive entry for zip-slip
//! and reserved Windows names, extracts into a staging temp directory with
//! symlink/size-bomb checks, and defaults to a writable folder outside
//! `Program Files`.

use crate::platform::fs::file_utils::{
    is_reparse_or_symlink as is_symlink_or_reparse, is_reserved_windows_name, is_unc_or_device_path,
};
use crate::shared::errors::AppError;
use futures_util::StreamExt;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

const XXMI_RELEASE_API: &str =
    "https://api.github.com/repos/SpectrumQT/XXMI-Launcher/releases/latest";
const ALLOWED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MAX_DOWNLOAD_BYTES: u64 = 500 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 1_500 * 1024 * 1024;
const MAX_CHECKSUM_BYTES: usize = 4 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct XxmiInstallResultDto {
    pub install_root: String,
    pub launcher_exe: String,
    pub version: Option<String>,
    pub sha256_verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XxmiInstallProgressPayload {
    pub stage: String,
    pub percent: u8,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub version: Option<String>,
    pub expected_sha256: Option<String>,
    pub sha256_asset_url: Option<String>,
}

#[derive(Default)]
pub struct XxmiInstallerState {
    pub cancel_flag: Arc<AtomicBool>,
}

impl XxmiInstallerState {
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn reset(&self) -> Arc<AtomicBool> {
        self.cancel_flag.store(false, Ordering::Relaxed);
        Arc::clone(&self.cancel_flag)
    }
}

pub fn validate_github_https_url(raw: &str) -> Result<Url, AppError> {
    let parsed = Url::parse(raw.trim())
        .map_err(|err| AppError::Validation(format!("Invalid XXMI URL: {err}")))?;
    if parsed.scheme() != "https" {
        return Err(AppError::Validation(
            "XXMI installer only allows HTTPS URLs".into(),
        ));
    }
    if !matches!(parsed.port(), None | Some(443)) {
        return Err(AppError::Validation(
            "XXMI installer only allows HTTPS port 443".into(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::Validation(
            "XXMI installer forbids embedded URL credentials".into(),
        ));
    }
    let host = crate::platform::net::normalize_host(
        parsed
            .host_str()
            .ok_or_else(|| AppError::Validation("XXMI URL missing host".into()))?,
    )
    .to_ascii_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(AppError::Validation(format!(
            "Blocked unexpected XXMI download host: {host}"
        )));
    }
    Ok(parsed)
}

pub fn parse_sha256_file_text(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?.trim();
    let hex = token.strip_prefix("sha256:").unwrap_or(token);
    (hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

pub fn select_portable_zip_asset(release: &serde_json::Value) -> Option<SelectedReleaseAsset> {
    let version = release
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let assets = release.get("assets")?.as_array()?;
    let mut selected: Option<SelectedReleaseAsset> = None;

    for asset in assets {
        let Some(name) = asset.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.contains("portable") || !lower.ends_with(".zip") {
            continue;
        }
        let Some(url) = asset.get("browser_download_url").and_then(|v| v.as_str()) else {
            continue;
        };
        let expected_sha256 = asset
            .get("digest")
            .and_then(|d| d.as_str())
            .and_then(parse_sha256_file_text);
        selected = Some(SelectedReleaseAsset {
            name: name.to_string(),
            download_url: url.to_string(),
            version,
            expected_sha256,
            sha256_asset_url: None,
        });
        break;
    }

    if let Some(ref mut found) = selected {
        if found.expected_sha256.is_none() {
            let expected_name = format!("{}.sha256", found.name.to_ascii_lowercase());
            found.sha256_asset_url = assets.iter().find_map(|asset| {
                let name = asset.get("name")?.as_str()?;
                if name.to_ascii_lowercase() != expected_name {
                    return None;
                }
                asset
                    .get("browser_download_url")?
                    .as_str()
                    .map(ToOwned::to_owned)
            });
        }
    }

    selected
}

pub fn validate_archive_entry_path(raw: &str) -> Result<(), AppError> {
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return Err(AppError::Validation(
            "Archive contains an invalid entry path".into(),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(AppError::Validation(format!(
            "Archive contains rooted path: {raw}"
        )));
    }
    if raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':' {
        return Err(AppError::Validation(format!(
            "Archive contains drive-prefixed path: {raw}"
        )));
    }
    for segment in raw.split(['/', '\\']) {
        if segment == ".." {
            return Err(AppError::Validation(format!(
                "Archive contains unsafe path traversal entry: {raw}"
            )));
        }
        if segment.contains(':')
            || segment.ends_with('.') && segment != "."
            || segment.ends_with(' ')
            || segment
                .chars()
                .any(|ch| matches!(ch, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err(AppError::Validation(format!(
                "Archive contains invalid Windows path characters: {raw}"
            )));
        }
        if !segment.is_empty() && segment != "." && is_reserved_windows_name(segment) {
            return Err(AppError::Validation(format!(
                "Archive contains reserved Windows filename: {raw}"
            )));
        }
    }
    for comp in Path::new(raw).components() {
        match comp {
            Component::ParentDir | Component::Prefix(_) | Component::RootDir => {
                return Err(AppError::Validation(format!(
                    "Archive contains unsafe path traversal entry: {raw}"
                )));
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    Ok(())
}

pub fn compute_file_sha256_hex(path: &Path) -> Result<String, AppError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), AppError> {
    let actual = compute_file_sha256_hex(path)?;
    if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        return Err(AppError::Validation(format!(
            "XXMI SHA-256 checksum mismatch (expected {expected_hex}, got {actual})"
        )));
    }
    Ok(())
}

pub fn default_xxmi_install_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(local).join("XXMI Launcher"))
}

fn ensure_writable_target_dir(dir: &Path) -> Result<(), AppError> {
    if !dir.is_absolute() || is_unc_or_device_path(dir) {
        return Err(AppError::Validation(
            "Choose a local absolute folder (not a UNC or device path) for portable XXMI Launcher."
                .into(),
        ));
    }
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    if lower.contains("\\program files") || lower.contains("/program files") {
        return Err(AppError::Validation(
            "Choose a writable folder outside Program Files for portable XXMI Launcher.".into(),
        ));
    }
    for ancestor in dir.ancestors() {
        if let Ok(meta) = fs::symlink_metadata(ancestor) {
            if is_symlink_or_reparse(&meta) {
                return Err(AppError::Security(
                    "XXMI install directory and its ancestors must not be symlinks or reparse points."
                        .into(),
                ));
            }
        }
    }
    fs::create_dir_all(dir)
        .map_err(|err| AppError::Io(format!("Cannot create XXMI install directory: {err}")))?;
    let probe = dir.join(format!(".emmm-write-probe-{}", uuid::Uuid::new_v4()));
    let _ = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&probe)
        .map_err(|err| AppError::Io(format!("XXMI install directory is not writable: {err}")))?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

fn verify_extracted_tree(root: &Path, max_bytes: u64) -> Result<(), AppError> {
    let mut total_bytes = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if is_symlink_or_reparse(&meta) {
                return Err(AppError::Validation(
                    "Extracted archive contains disallowed symlink or reparse point".into(),
                ));
            }
            if meta.is_dir() {
                stack.push(path);
            } else {
                total_bytes = total_bytes.saturating_add(meta.len());
                if total_bytes > max_bytes {
                    return Err(AppError::Validation(
                        "Extracted XXMI archive exceeds safety size limit".into(),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn move_dir_contents(src: &Path, dst: &Path) -> Result<(), AppError> {
    if let Ok(dst_meta) = fs::symlink_metadata(dst) {
        if is_symlink_or_reparse(&dst_meta) {
            return Err(AppError::Security(
                "Refusing to write into symlink or reparse target directory".into(),
            ));
        }
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let from_meta = fs::symlink_metadata(&from)?;
        if is_symlink_or_reparse(&from_meta) {
            return Err(AppError::Security(
                "Refusing to move symlink or reparse entry from extracted archive".into(),
            ));
        }
        let to = dst.join(entry.file_name());
        if let Ok(to_meta) = fs::symlink_metadata(&to) {
            if is_symlink_or_reparse(&to_meta) {
                return Err(AppError::Security(
                    "Refusing to overwrite symlink or reparse point in XXMI install directory"
                        .into(),
                ));
            }
        }
        if from_meta.is_dir() {
            move_dir_contents(&from, &to)?;
            let _ = fs::remove_dir(&from);
        } else {
            if to.exists() {
                let _ = fs::remove_file(&to);
            }
            if fs::rename(&from, &to).is_err() {
                fs::copy(&from, &to)?;
                let _ = fs::remove_file(&from);
            }
        }
    }
    Ok(())
}

fn find_extracted_launcher_exe(root: &Path) -> Option<PathBuf> {
    let direct = [
        root.join("Resources").join("Bin").join("XXMI Launcher.exe"),
        root.join("XXMI Launcher.exe"),
    ];
    for candidate in direct {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        for rel in ["Resources/Bin/XXMI Launcher.exe", "XXMI Launcher.exe"] {
            let nested = p.join(rel);
            if nested.is_file() {
                return Some(nested);
            }
        }
    }
    None
}

fn emit_progress(app: &AppHandle, stage: &str, percent: u8, message: &str) {
    let _ = app.emit(
        "xxmi:install-progress",
        XxmiInstallProgressPayload {
            stage: stage.to_string(),
            percent,
            message: message.to_string(),
        },
    );
}

async fn send_pinned_github_get(
    raw_url: &str,
    accept: Option<&str>,
    timeout: std::time::Duration,
) -> Result<reqwest::Response, AppError> {
    let mut current = validate_github_https_url(raw_url)?;
    for hop in 0..=5 {
        let host = current
            .host_str()
            .ok_or_else(|| AppError::Validation("XXMI URL missing host".into()))?;
        let port = current.port_or_known_default().unwrap_or(443);
        let addrs = crate::platform::net::resolve_public_socket_addrs(host, port).await?;
        let client = crate::platform::net::build_pinned_http_client(
            host,
            &addrs,
            timeout,
            concat!("EMMM/", env!("CARGO_PKG_VERSION")),
        )?;
        let mut req = client.get(current.clone());
        if let Some(value) = accept {
            req = req.header("Accept", value);
        }
        let res = req
            .send()
            .await
            .map_err(|err| AppError::Io(format!("XXMI HTTP request failed: {err}")))?;
        if res.status().is_redirection() {
            if hop == 5 {
                return Err(AppError::Security(
                    "Too many redirects while downloading XXMI".into(),
                ));
            }
            let location = res
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    AppError::Security("XXMI redirect missing Location header".into())
                })?;
            let next = current
                .join(location)
                .map_err(|err| AppError::Validation(format!("Invalid XXMI redirect URL: {err}")))?;
            current = validate_github_https_url(next.as_str())?;
            continue;
        }
        return Ok(res);
    }
    Err(AppError::Security(
        "Too many redirects while downloading XXMI".into(),
    ))
}

async fn fetch_companion_sha256(url_raw: &str) -> Option<String> {
    let res = send_pinned_github_get(url_raw, None, std::time::Duration::from_secs(30))
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let bytes = res.bytes().await.ok()?;
    if bytes.len() > MAX_CHECKSUM_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    parse_sha256_file_text(&text)
}

pub async fn install_portable_xxmi(
    app: &AppHandle,
    destination: Option<&str>,
    cancel_flag: Arc<AtomicBool>,
) -> Result<XxmiInstallResultDto, AppError> {
    let install_root = match destination.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => PathBuf::from(custom),
        None => default_xxmi_install_dir().ok_or_else(|| {
            AppError::Validation("Could not determine default XXMI folder".into())
        })?,
    };
    ensure_writable_target_dir(&install_root)?;

    emit_progress(
        app,
        "resolving",
        5,
        "Checking latest XXMI Launcher release...",
    );
    let release_json: serde_json::Value = send_pinned_github_get(
        XXMI_RELEASE_API,
        Some("application/vnd.github+json"),
        std::time::Duration::from_secs(30),
    )
    .await?
    .error_for_status()
    .map_err(|err| AppError::Io(format!("GitHub release request rejected: {err}")))?
    .json()
    .await
    .map_err(|err| AppError::Io(format!("Failed to parse GitHub release metadata: {err}")))?;

    let asset = select_portable_zip_asset(&release_json).ok_or_else(|| {
        AppError::NotFound(
            "No portable .zip asset found in the latest XXMI Launcher release".into(),
        )
    })?;
    let download_url = validate_github_https_url(&asset.download_url)?;

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(AppError::Cancelled);
    }

    let expected_sha256 = match asset.expected_sha256 {
        Some(digest) => digest,
        None => match asset.sha256_asset_url.as_deref() {
            Some(url) => fetch_companion_sha256(url).await.ok_or_else(|| {
                AppError::Security(
                    "XXMI release did not provide a valid SHA-256 checksum; aborting installation."
                        .into(),
                )
            })?,
            None => {
                return Err(AppError::Security(
                    "XXMI release is missing a SHA-256 digest and companion .sha256 file; aborting installation."
                        .into(),
                ));
            }
        },
    };

    let temp_dir = tempfile::tempdir()
        .map_err(|err| AppError::Io(format!("Failed to create temporary directory: {err}")))?;
    let archive_path = temp_dir.path().join("xxmi_portable.zip");

    emit_progress(
        app,
        "downloading",
        10,
        &format!("Downloading {}...", asset.name),
    );
    let res = send_pinned_github_get(
        download_url.as_str(),
        None,
        std::time::Duration::from_secs(300),
    )
    .await?
    .error_for_status()
    .map_err(|err| AppError::Io(format!("XXMI download failed: {err}")))?;
    validate_github_https_url(res.url().as_str())?;

    let total = res.content_length().unwrap_or(0);
    if total > MAX_DOWNLOAD_BYTES {
        return Err(AppError::Validation(
            "XXMI archive exceeds safety size limit".into(),
        ));
    }

    let mut file = File::create(&archive_path)?;
    let mut stream = res.bytes_stream();
    let mut downloaded = 0u64;
    while let Some(chunk_res) = stream.next().await {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }
        let chunk =
            chunk_res.map_err(|err| AppError::Io(format!("XXMI download stream error: {err}")))?;
        downloaded += chunk.len() as u64;
        if downloaded > MAX_DOWNLOAD_BYTES {
            return Err(AppError::Validation(
                "XXMI archive exceeds safety size limit".into(),
            ));
        }
        file.write_all(&chunk)?;
        if let Some(pct_u64) = (downloaded * 60).checked_div(total) {
            let pct = 10 + pct_u64 as u8;
            emit_progress(
                app,
                "downloading",
                pct.min(70),
                &format!(
                    "Downloading {:.1} / {:.1} MB",
                    downloaded as f64 / 1_048_576.0,
                    total as f64 / 1_048_576.0
                ),
            );
        }
    }
    file.flush()?;
    drop(file);

    emit_progress(app, "verifying", 75, "Verifying SHA-256 checksum...");
    verify_file_sha256(&archive_path, &expected_sha256)?;
    let sha256_verified = true;

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(AppError::Cancelled);
    }

    emit_progress(
        app,
        "extracting",
        80,
        "Validating and extracting archive...",
    );
    let archive_for_extract = archive_path.clone();
    let dest_for_extract = install_root.clone();
    let launcher_exe = tokio::task::spawn_blocking(move || -> Result<PathBuf, AppError> {
        let staging_dir = dest_for_extract.join(format!(".emmm-xxmi-tmp-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&staging_dir)?;

        let stage_res = (|| -> Result<PathBuf, AppError> {
            extract_xxmi_archive_safely(&archive_for_extract, &staging_dir)?;
            verify_extracted_tree(&staging_dir, MAX_EXTRACTED_BYTES)?;
            if find_extracted_launcher_exe(&staging_dir).is_none() {
                return Err(AppError::NotFound(
                    "Extracted archive did not contain 'XXMI Launcher.exe'".into(),
                ));
            }
            move_dir_contents(&staging_dir, &dest_for_extract)?;
            find_extracted_launcher_exe(&dest_for_extract).ok_or_else(|| {
                AppError::NotFound("Installed folder did not contain 'XXMI Launcher.exe'".into())
            })
        })();

        let _ = fs::remove_dir_all(&staging_dir);
        stage_res
    })
    .await
    .map_err(|err| AppError::Internal(format!("Extraction task failed: {err}")))??;

    emit_progress(app, "done", 100, "XXMI Launcher installed");
    Ok(XxmiInstallResultDto {
        install_root: install_root.to_string_lossy().to_string(),
        launcher_exe: launcher_exe.to_string_lossy().to_string(),
        version: asset.version,
        sha256_verified,
    })
}

fn extract_xxmi_archive_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), AppError> {
    use compress_tools::{ArchiveContents, ArchiveIteratorBuilder};

    const FILE_TYPE_MASK: u32 = 0o170000;
    const REGULAR_FILE: u32 = 0o100000;
    const DIRECTORY: u32 = 0o040000;

    let root = dest_dir.canonicalize()?;
    let file = File::open(archive_path)?;
    let mut iterator = ArchiveIteratorBuilder::new(file)
        .mtree_format(false)
        .build()
        .map_err(|err| AppError::Io(format!("Failed to open XXMI archive: {err}")))?;

    let mut entry_count = 0_usize;
    let mut total_bytes = 0_u64;
    let mut current_file: Option<File> = None;

    for content in iterator.by_ref() {
        match content {
            ArchiveContents::StartOfEntry(name, stat) => {
                if current_file.is_some() {
                    return Err(AppError::Io(
                        "XXMI archive started an entry before ending the previous one".into(),
                    ));
                }
                entry_count += 1;
                if entry_count > MAX_ARCHIVE_ENTRIES {
                    return Err(AppError::Validation(
                        "XXMI archive contains too many entries".into(),
                    ));
                }
                if stat.st_nlink > 1 {
                    return Err(AppError::Security(
                        "XXMI archive hard-link entries are not allowed".into(),
                    ));
                }
                let is_dir_name = name.ends_with('/') || name.ends_with('\\');
                let raw_mode = stat.st_mode as u32;
                let effective_mode = if (raw_mode & FILE_TYPE_MASK) == 0 {
                    if is_dir_name {
                        DIRECTORY | 0o755
                    } else {
                        REGULAR_FILE | 0o644
                    }
                } else {
                    raw_mode
                };
                let is_dir = match effective_mode & FILE_TYPE_MASK {
                    REGULAR_FILE => false,
                    DIRECTORY => true,
                    _ => {
                        return Err(AppError::Security(
                            "XXMI archive links and special-file entries are not allowed".into(),
                        ));
                    }
                };
                let trimmed = if is_dir {
                    name.trim_end_matches(['/', '\\'])
                } else {
                    name.as_str()
                };
                if is_dir && trimmed.is_empty() {
                    continue;
                }
                validate_archive_entry_path(trimmed)?;
                let output_path = root.join(trimmed);
                if is_dir {
                    fs::create_dir_all(&output_path)?;
                    current_file = None;
                } else {
                    let announced = stat.st_size.max(0) as u64;
                    if total_bytes.saturating_add(announced) > MAX_EXTRACTED_BYTES {
                        return Err(AppError::Validation(
                            "XXMI archive exceeds maximum allowed extracted size".into(),
                        ));
                    }
                    let parent = output_path.parent().ok_or_else(|| {
                        AppError::Security("XXMI archive output has no parent".into())
                    })?;
                    fs::create_dir_all(parent)?;
                    let canonical_parent = parent.canonicalize()?;
                    if !canonical_parent.starts_with(&root) {
                        return Err(AppError::Security(
                            "XXMI archive output escaped the staging root".into(),
                        ));
                    }
                    let out = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&output_path)?;
                    current_file = Some(out);
                }
            }
            ArchiveContents::DataChunk(chunk) => {
                total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                if total_bytes > MAX_EXTRACTED_BYTES {
                    return Err(AppError::Validation(
                        "XXMI archive exceeds maximum allowed extracted size".into(),
                    ));
                }
                let file = current_file.as_mut().ok_or_else(|| {
                    AppError::Io("XXMI archive produced data outside a regular file entry".into())
                })?;
                file.write_all(&chunk)?;
            }
            ArchiveContents::EndOfEntry => {
                if let Some(mut file) = current_file.take() {
                    file.flush()?;
                }
            }
            ArchiveContents::Err(err) => {
                return Err(AppError::Io(format!("Failed to read XXMI archive: {err}")));
            }
        }
    }

    iterator
        .close()
        .map_err(|err| AppError::Io(format!("Failed to finalize XXMI archive: {err}")))?;
    if current_file.is_some() {
        return Err(AppError::Io(
            "XXMI archive ended before the current entry completed".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlists_only_https_github_hosts() {
        assert!(validate_github_https_url(
            "https://github.com/SpectrumQT/XXMI-Launcher/releases/download/v1/p.zip"
        )
        .is_ok());
        assert!(validate_github_https_url("https://objects.githubusercontent.com/abc").is_ok());
        assert!(validate_github_https_url("http://github.com/x").is_err());
        assert!(validate_github_https_url("https://user:pass@github.com/x").is_err());
        assert!(validate_github_https_url("https://github.com:8443/x").is_err());
        assert!(validate_github_https_url("https://evil.example.com/xxmi.zip").is_err());
    }

    #[test]
    fn selects_portable_zip_and_parses_sha256_digest_or_companion_asset() {
        let digest = "a".repeat(64);
        let release_with_digest = serde_json::json!({
            "tag_name": "v1.2.3",
            "assets": [
                { "name": "XXMI-Installer.msi", "browser_download_url": "https://github.com/a.msi" },
                {
                    "name": "XXMI-Launcher-Portable-v1.2.3.zip",
                    "browser_download_url": "https://github.com/p.zip",
                    "digest": format!("sha256:{digest}")
                }
            ]
        });
        let selected = select_portable_zip_asset(&release_with_digest).unwrap();
        assert_eq!(selected.version.as_deref(), Some("v1.2.3"));
        assert_eq!(selected.expected_sha256.as_deref(), Some(digest.as_str()));
        assert!(selected.sha256_asset_url.is_none());

        let release_with_sidecar = serde_json::json!({
            "tag_name": "v1.2.4",
            "assets": [
                { "name": "XXMI-Portable.zip", "browser_download_url": "https://github.com/p.zip" },
                { "name": "XXMI-Portable.zip.sha256", "browser_download_url": "https://github.com/p.zip.sha256" }
            ]
        });
        let sidecar = select_portable_zip_asset(&release_with_sidecar).unwrap();
        assert!(sidecar.expected_sha256.is_none());
        assert_eq!(
            sidecar.sha256_asset_url.as_deref(),
            Some("https://github.com/p.zip.sha256")
        );
    }

    #[test]
    fn parses_sha256_file_text_formats() {
        let hex = "f".repeat(64);
        assert_eq!(
            parse_sha256_file_text(&format!("{hex}  XXMI-Portable.zip\n")),
            Some(hex.clone())
        );
        assert_eq!(parse_sha256_file_text(&format!("sha256:{hex}")), Some(hex));
        assert_eq!(parse_sha256_file_text("not-a-hash"), None);
    }

    #[test]
    fn rejects_zip_slip_and_reserved_windows_names() {
        assert!(validate_archive_entry_path("Resources/Bin/XXMI Launcher.exe").is_ok());
        assert!(validate_archive_entry_path("../evil.exe").is_err());
        assert!(validate_archive_entry_path(r"a\..\..\b.exe").is_err());
        assert!(validate_archive_entry_path("/etc/passwd").is_err());
        assert!(validate_archive_entry_path(r"C:\Windows\System32\x.dll").is_err());
        assert!(validate_archive_entry_path("CON.txt").is_err());
        assert!(validate_archive_entry_path("sub/nul").is_err());
        assert!(validate_archive_entry_path("file:ads.txt").is_err());
        assert!(validate_archive_entry_path("trailing.").is_err());
        assert!(validate_archive_entry_path("trailing ").is_err());
        assert!(validate_archive_entry_path("bad<name>.txt").is_err());
    }

    #[test]
    fn verifies_sha256_and_rejects_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.bin");
        fs::write(&file, b"emmm-xxmi").unwrap();
        let actual = compute_file_sha256_hex(&file).unwrap();
        assert!(verify_file_sha256(&file, &actual).is_ok());
        assert!(verify_file_sha256(&file, &"0".repeat(64)).is_err());
    }
}
