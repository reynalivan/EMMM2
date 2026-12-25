//! Managed HTTPS installer/updater for curated `leotorrez/LeoTools` (MPL-2.0)
//! global 3DMigoto helper libraries (`ORFix`, `Region`, `Offset`, `TextureDebugger`).
//!
//! Only downloads allowlisted plain-text `.ini` / `.hlsl` files from
//! `raw.githubusercontent.com/leotorrez/LeoTools/main/releases/`, checks UTF-8
//! sanity and size bounds, backs up differing local copies as `.emmm-backup`,
//! and writes atomically into `<mods_root>/BufferValues/`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use reqwest::{redirect, Url};
use serde::{Deserialize, Serialize};

use crate::modules::library::api::mod_health::framework_version::{
    compare_framework_versions, parse_stated_versions_from_ini, InsideCheck, StatedVersion,
};
use crate::modules::system::application::app::post_apply::invalidate_runtime_preflight_cache;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::{AppError, ScannerError};

const ALLOWED_HOST: &str = "raw.githubusercontent.com";
const LEOTOOLS_BASE_URL: &str =
    "https://raw.githubusercontent.com/leotorrez/LeoTools/main/releases";
const MAX_HELPER_BYTES: usize = 256 * 1024;
const HTTP_TIMEOUT_SECS: u64 = 15;
const USER_AGENT: &str = "EMMM2-ManagedHelperLibraries/1.0";
const INSTALL_SUBDIR: &str = "BufferValues";

#[derive(Debug, Clone, Copy)]
struct ManagedHelperFile {
    file_name: &'static str,
    require_namespace: bool,
}

#[derive(Debug, Clone, Copy)]
struct ManagedHelperSpec {
    id: &'static str,
    files: &'static [ManagedHelperFile],
}

const MANAGED_SPECS: &[ManagedHelperSpec] = &[
    ManagedHelperSpec {
        id: "orfix",
        files: &[
            ManagedHelperFile {
                file_name: "ORFix.ini",
                require_namespace: true,
            },
            ManagedHelperFile {
                file_name: "ORFixAPI.ini",
                require_namespace: true,
            },
        ],
    },
    ManagedHelperSpec {
        id: "region",
        files: &[ManagedHelperFile {
            file_name: "Region.ini",
            require_namespace: true,
        }],
    },
    ManagedHelperSpec {
        id: "offset",
        files: &[ManagedHelperFile {
            file_name: "Offset.ini",
            require_namespace: true,
        }],
    },
    ManagedHelperSpec {
        id: "texdebugger",
        files: &[
            ManagedHelperFile {
                file_name: "TextureDebugger.ini",
                require_namespace: true,
            },
            ManagedHelperFile {
                file_name: "draw_2d.hlsl",
                require_namespace: false,
            },
        ],
    },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ManagedLibraryInstallResultDto {
    pub library_id: String,
    pub target_dir: String,
    pub installed_files: Vec<String>,
    pub backup_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ManagedLibraryUpdateDto {
    pub library_id: String,
    pub installed_version: Option<String>,
    pub upstream_version: Option<String>,
    pub update_available: bool,
}

fn format_stated_version(ver: &StatedVersion) -> String {
    match ver {
        StatedVersion::Setting(n) => format!("{n}"),
        StatedVersion::Line { numbers, .. } => numbers
            .first()
            .map(|parts| {
                parts
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .unwrap_or_default(),
    }
}

fn is_meaningful_version_label(label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed
        .split('.')
        .any(|part| part.parse::<u64>().is_ok_and(|n| n > 0))
}

pub(super) fn extract_primary_version_label(text: &str) -> Option<String> {
    parse_stated_versions_from_ini(text)
        .values()
        .map(format_stated_version)
        .find(|s| is_meaningful_version_label(s))
}

fn extract_declared_ns_set(text: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            break;
        }
        if trimmed.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case("namespace") {
                let ns = v
                    .trim()
                    .replace('/', "\\")
                    .trim_matches('\\')
                    .to_ascii_lowercase();
                if !ns.is_empty() {
                    set.insert(ns);
                }
            }
        }
    }
    set
}

fn build_http_client() -> Result<reqwest::blocking::Client, AppError> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .user_agent(USER_AGENT)
        .redirect(redirect::Policy::none())
        .build()
        .map_err(|err| AppError::Internal(format!("HTTP client error: {err}")))
}

fn compare_installed_vs_upstream(
    library_id: &str,
    installed_text: Option<&str>,
    upstream_text: &str,
) -> ManagedLibraryUpdateDto {
    let upstream_version = extract_primary_version_label(upstream_text);
    let Some(local_text) = installed_text else {
        return ManagedLibraryUpdateDto {
            library_id: library_id.to_string(),
            installed_version: None,
            upstream_version,
            update_available: false,
        };
    };
    let installed_version = extract_primary_version_label(local_text);
    let local_ns = extract_declared_ns_set(local_text);
    let upstream_ns = extract_declared_ns_set(upstream_text);
    let local_vers = parse_stated_versions_from_ini(local_text);
    let upstream_vers = parse_stated_versions_from_ini(upstream_text);
    let update_available =
        compare_framework_versions(&upstream_ns, &upstream_vers, &local_ns, &local_vers)
            == InsideCheck::Newer;
    ManagedLibraryUpdateDto {
        library_id: library_id.to_string(),
        installed_version,
        upstream_version,
        update_available,
    }
}

/// Checks installed managed helper libraries (`orfix`, `region`, `offset`, `texdebugger`)
/// against upstream `leotorrez/LeoTools` version headers on explicit user action.
pub fn check_managed_library_updates(
    importer_root: Option<&Path>,
    mods_root: &Path,
) -> Result<Vec<ManagedLibraryUpdateDto>, AppError> {
    let inventory =
        crate::modules::library::api::mod_health::library_rules::list_active_known_libraries(
            mods_root,
            importer_root,
        )?;
    let client = build_http_client()?;
    let mut results = Vec::new();

    for spec in MANAGED_SPECS {
        let Some(primary_file) = spec.files.first() else {
            continue;
        };
        let entry = inventory.iter().find(|item| item.id == spec.id);
        let local_path = entry.and_then(|item| {
            item.mods_paths
                .first()
                .map(|rel| mods_root.join(rel))
                .or_else(|| {
                    importer_root.and_then(|imp| item.core_paths.first().map(|rel| imp.join(rel)))
                })
        });
        let local_text = local_path
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(|p| fs::read_to_string(p).ok());
        if local_text.is_none() {
            continue;
        }
        let url = validate_helper_url(&format!("{LEOTOOLS_BASE_URL}/{}", primary_file.file_name))?;
        let resp = match client.get(url).send() {
            Ok(r) if r.status().is_success() => r,
            _ => {
                results.push(ManagedLibraryUpdateDto {
                    library_id: spec.id.to_string(),
                    installed_version: local_text
                        .as_deref()
                        .and_then(extract_primary_version_label),
                    upstream_version: None,
                    update_available: false,
                });
                continue;
            }
        };
        let Ok(bytes) = resp.bytes() else {
            continue;
        };
        if validate_helper_payload(*primary_file, &bytes).is_err() {
            continue;
        }
        let upstream_text = String::from_utf8_lossy(&bytes);
        results.push(compare_installed_vs_upstream(
            spec.id,
            local_text.as_deref(),
            &upstream_text,
        ));
    }
    Ok(results)
}

fn find_spec(library_id: &str) -> Result<&'static ManagedHelperSpec, AppError> {
    let key = library_id.trim().to_ascii_lowercase();
    MANAGED_SPECS
        .iter()
        .find(|spec| spec.id == key)
        .ok_or_else(|| {
            AppError::Validation(format!(
                "Unsupported managed helper library '{library_id}'. Supported: orfix, region, offset, texdebugger"
            ))
        })
}

fn validate_helper_url(raw: &str) -> Result<Url, AppError> {
    let parsed = Url::parse(raw)
        .map_err(|err| AppError::Validation(format!("Invalid helper URL: {err}")))?;
    if parsed.scheme() != "https" {
        return Err(AppError::Security(
            "Managed helper downloads require HTTPS".to_string(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Security("Managed helper URL missing host".to_string()))?;
    if !host.eq_ignore_ascii_case(ALLOWED_HOST) {
        return Err(AppError::Security(format!(
            "Blocked unexpected helper host: {host}"
        )));
    }
    Ok(parsed)
}

fn validate_helper_payload(spec: ManagedHelperFile, bytes: &[u8]) -> Result<(), AppError> {
    if bytes.is_empty() || bytes.len() > MAX_HELPER_BYTES {
        return Err(AppError::Validation(format!(
            "Helper file {} size ({} bytes) is out of safe bounds",
            spec.file_name,
            bytes.len()
        )));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        AppError::Validation(format!(
            "Helper file {} is not valid UTF-8 text",
            spec.file_name
        ))
    })?;
    if spec.require_namespace {
        let has_namespace = text.lines().any(|line| {
            let trimmed = line.trim();
            !trimmed.starts_with(';')
                && trimmed.split_once('=').is_some_and(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("namespace") && !v.trim().is_empty()
                })
        });
        if !has_namespace {
            return Err(AppError::Validation(format!(
                "Helper file {} failed namespace sanity check",
                spec.file_name
            )));
        }
    }
    Ok(())
}

fn ensure_not_shipped_in_core(
    importer_root: Option<&Path>,
    mods_root: &Path,
    library_id: &str,
) -> Result<(), AppError> {
    let Some(importer) = importer_root else {
        return Ok(());
    };
    let inventory =
        crate::modules::library::api::mod_health::library_rules::list_active_known_libraries(
            mods_root,
            Some(importer),
        )?;
    if let Some(entry) = inventory
        .iter()
        .find(|item| item.id == library_id && !item.core_paths.is_empty())
    {
        return Err(AppError::Validation(format!(
            "{} is already provided by Core/ ({}). Update your XXMI package instead of installing a shadowing copy into Mods/.",
            entry.display_name,
            entry.core_paths.join(", ")
        )));
    }
    Ok(())
}

/// Returns `true` when `library_id` can be installed/updated from LeoTools.
pub fn is_managed_helper_supported(library_id: &str) -> bool {
    let key = library_id.trim().to_ascii_lowercase();
    MANAGED_SPECS.iter().any(|spec| spec.id == key)
}

/// Downloads and atomically installs one curated LeoTools helper library into
/// `<mods_root>/BufferValues/`, backing up any differing local copy.
/// Refuses to write a `Mods/` copy if the same library is already active under `Core/`
/// to prevent shadowed-library conflicts.
pub fn install_managed_helper_library(
    importer_root: Option<&Path>,
    mods_root: &Path,
    library_id: &str,
) -> Result<ManagedLibraryInstallResultDto, AppError> {
    let spec = find_spec(library_id)?;
    if !mods_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mods folder not found: {}",
            mods_root.display()
        )));
    }
    ensure_not_shipped_in_core(importer_root, mods_root, spec.id)?;
    let client = build_http_client()?;

    let mut payloads = Vec::with_capacity(spec.files.len());
    for file in spec.files {
        let raw_url = format!("{LEOTOOLS_BASE_URL}/{}", file.file_name);
        let url = validate_helper_url(&raw_url)?;
        let resp = client.get(url).send().map_err(|err| {
            AppError::Scanner(ScannerError::Network(format!(
                "Failed downloading {}: {err}",
                file.file_name
            )))
        })?;
        if !resp.status().is_success() {
            return Err(AppError::Scanner(ScannerError::Network(format!(
                "Upstream returned HTTP {} for {}",
                resp.status(),
                file.file_name
            ))));
        }
        let bytes = resp.bytes().map_err(|err| {
            AppError::Scanner(ScannerError::Network(format!(
                "Failed reading {}: {err}",
                file.file_name
            )))
        })?;
        validate_helper_payload(*file, &bytes)?;
        payloads.push((*file, bytes.to_vec()));
    }

    let target_dir = mods_root.join(INSTALL_SUBDIR);
    fs::create_dir_all(&target_dir)?;
    let safe_target_dir = ensure_non_symlink_within(mods_root, &target_dir)?;

    let mut installed_files = Vec::new();
    let mut backup_files = Vec::new();
    for (file, bytes) in payloads {
        let dest = safe_target_dir.join(file.file_name);
        let mut needs_write = true;
        if dest.is_file() {
            if let Ok(existing) = fs::read(&dest) {
                if existing == bytes {
                    needs_write = false;
                } else {
                    let backup = dest.with_extension(format!(
                        "{}.emmm-backup",
                        dest.extension().and_then(|e| e.to_str()).unwrap_or("ini")
                    ));
                    atomic_write(&backup, &existing)?;
                    backup_files.push(format!(
                        "{INSTALL_SUBDIR}/{}",
                        backup.file_name().unwrap_or_default().to_string_lossy()
                    ));
                }
            }
        }
        if needs_write {
            atomic_write(&dest, &bytes)?;
        }
        installed_files.push(format!("{INSTALL_SUBDIR}/{}", file.file_name));
    }

    invalidate_runtime_preflight_cache();
    Ok(ManagedLibraryInstallResultDto {
        library_id: spec.id.to_string(),
        target_dir: INSTALL_SUBDIR.to_string(),
        installed_files,
        backup_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_allowlisted_ids_urls_and_payloads() {
        assert!(is_managed_helper_supported("orfix"));
        assert!(is_managed_helper_supported("region"));
        assert!(is_managed_helper_supported("offset"));
        assert!(is_managed_helper_supported("texdebugger"));
        assert!(!is_managed_helper_supported("arbitrary"));
        assert!(find_spec("../evil").is_err());

        assert!(validate_helper_url(
            "https://raw.githubusercontent.com/leotorrez/LeoTools/main/releases/ORFix.ini"
        )
        .is_ok());
        assert!(validate_helper_url(
            "http://raw.githubusercontent.com/leotorrez/LeoTools/main/releases/ORFix.ini"
        )
        .is_err());
        assert!(validate_helper_url("https://evil.example/ORFix.ini").is_err());

        let ini_spec = ManagedHelperFile {
            file_name: "ORFix.ini",
            require_namespace: true,
        };
        assert!(validate_helper_payload(ini_spec, b"namespace = global\\ORFix\n").is_ok());
        assert!(validate_helper_payload(ini_spec, b"; no namespace here\n").is_err());
        assert!(validate_helper_payload(ini_spec, b"").is_err());
    }

    #[test]
    fn refuses_installing_library_already_present_in_core() {
        let dir = tempfile::TempDir::new().unwrap();
        let importer = dir.path();
        let core_libs = importer.join("Core").join("GIMI").join("Libraries");
        let mods = importer.join("Mods");
        fs::create_dir_all(&core_libs).unwrap();
        fs::create_dir_all(&mods).unwrap();
        fs::write(core_libs.join("ORFix.ini"), "namespace = global\\ORFix\n").unwrap();

        let err = install_managed_helper_library(Some(importer), &mods, "orfix").unwrap_err();
        assert!(
            err.to_string().contains("already provided by Core/"),
            "{err}"
        );
    }

    #[test]
    fn detects_newer_upstream_leotools_version() {
        let local = "namespace = global\\ORFix\n; ORFix.ini Version 0.9.20\n";
        let upstream = "namespace = global\\ORFix\n; ORFix.ini Version 0.9.22\n";
        let dto = compare_installed_vs_upstream("orfix", Some(local), upstream);
        assert_eq!(dto.installed_version.as_deref(), Some("0.9.20"));
        assert_eq!(dto.upstream_version.as_deref(), Some("0.9.22"));
        assert!(dto.update_available);

        let same = compare_installed_vs_upstream("orfix", Some(upstream), upstream);
        assert!(!same.update_available);
    }
}
