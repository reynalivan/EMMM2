//! Signed, read-only catalog-release updates.
//!
//! End-user installations never authenticate to GitHub and never ingest
//! upstream importer repositories. The installed pack supplies the release
//! repository; updates still require the pinned signature, a matching pack
//! identity, and a matching source before an atomic replacement.

use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::asset_pack::CatalogPack;
use super::catalog_import::{
    activate_staged_pack, build_github_client, is_allowed_delivery_host, network_error,
    read_response_limited, GithubReleaseSource, InstalledCatalogProvenance,
};
use crate::shared::errors::ScannerError;

const ZIP_ASSET_NAME: &str = "catalog-pack.zip";
const SIGNATURE_ASSET_NAME: &str = "catalog-pack.sig";
pub(crate) const MAX_RELEASE_METADATA_BYTES: usize = 1_024 * 1_024;
pub(crate) const MAX_SIGNATURE_BYTES: usize = 1_024;
const MAX_ARCHIVE_BYTES: usize = 75 * 1024 * 1024;
const CATALOG_UPDATE_PUBLIC_KEY_HEX: &str =
    "a0b5daf572680311fbc5da1ba5d4de57295d3fb00d3ee57ddfb097b4b59039b6";

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct CatalogUpdateCheck {
    pub state: String,
    pub current_version: Option<String>,
    pub available_version: Option<String>,
    pub release_notes: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct CatalogUpdateInstallResult {
    pub version: String,
    pub entries: usize,
}

/// Serializes manual and background update operations. A second updater must
/// never replace the active pack while the first one is validating a staging
/// directory.
#[derive(Default)]
pub struct CatalogUpdateState(pub tokio::sync::RwLock<()>);

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    body: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    id: u64,
    name: String,
}

struct ReleaseAssets {
    version: Version,
    notes: Option<String>,
    zip_asset_id: u64,
    signature_asset_id: u64,
}

pub async fn check(app_data_dir: &Path) -> Result<CatalogUpdateCheck, ScannerError> {
    let (pack, source) = installed_pack_and_source(app_data_dir)?;
    let current_version = parse_version(pack.version())?;
    let release = fetch_release(&source).await?;
    let state = if current_version >= release.version {
        "up_to_date"
    } else {
        "update_available"
    };
    Ok(CatalogUpdateCheck {
        state: state.to_string(),
        current_version: Some(current_version.to_string()),
        available_version: Some(release.version.to_string()),
        release_notes: release.notes,
    })
}

pub async fn install(
    app_data_dir: &Path,
    pool: &sqlx::SqlitePool,
) -> Result<CatalogUpdateInstallResult, ScannerError> {
    let (current_pack, source) = installed_pack_and_source(app_data_dir)?;
    let release = fetch_release(&source).await?;
    if parse_version(current_pack.version())? >= release.version {
        return Err(ScannerError::Validation(
            "The published catalog release is not newer than the installed pack".to_string(),
        ));
    }

    let client = update_client()?;
    let archive = download_asset(
        &client,
        &source.repository,
        release.zip_asset_id,
        MAX_ARCHIVE_BYTES,
    )
    .await?;
    let signature = download_asset(
        &client,
        &source.repository,
        release.signature_asset_id,
        MAX_SIGNATURE_BYTES,
    )
    .await?;
    verify_archive_signature(&archive, &signature)?;
    let archive_digest = format!("{:x}", Sha256::digest(&archive));

    let staging = staging_root(app_data_dir);
    let result = async {
        let staging_dir = staging.clone();
        let expected_version = release.version.clone();
        let expected_repo = source.repository.clone();
        let expected_source_url = source.original.clone();
        let (version, entry_count) =
            tokio::task::spawn_blocking(move || -> Result<(Version, usize), ScannerError> {
                std::fs::create_dir_all(&staging_dir)?;
                extract_archive(&archive, &staging_dir)?;
                let pack = CatalogPack::load_from_root(staging_dir)?;
                let parsed_source = GithubReleaseSource::parse(&expected_source_url)?;
                validate_update_identity(&current_pack, &pack, &parsed_source)?;
                let version = parse_version(pack.version())?;
                if version != expected_version {
                    return Err(ScannerError::Validation(
                        "Catalog release tag does not match the pack manifest version".to_string(),
                    ));
                }
                let status = pack.status()?;
                Ok((version, status.entries))
            })
            .await
            .map_err(|error| {
                ScannerError::Io(format!("Catalog update worker failed: {error}"))
            })??;

        let provenance = InstalledCatalogProvenance {
            source_kind: "community".to_string(),
            source_url: Some(source.original.clone()),
            repository: Some(expected_repo),
            release_tag: Some(format!("v{version}")),
            archive_digest,
        };
        activate_staged_pack(app_data_dir, &staging, pool, &provenance).await?;
        Ok(CatalogUpdateInstallResult {
            version: version.to_string(),
            entries: entry_count,
        })
    }
    .await;
    if result.is_err() && staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

async fn fetch_release(source: &GithubReleaseSource) -> Result<ReleaseAssets, ScannerError> {
    let client = update_client()?;
    let release_api = format!(
        "https://api.github.com/repos/{}/releases/latest",
        source.repository
    );
    let response = client
        .get(release_api)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(network_error)?
        .error_for_status()
        .map_err(network_error)?;
    let bytes = read_response_limited(response, MAX_RELEASE_METADATA_BYTES).await?;
    let release: GithubRelease =
        serde_json::from_slice(&bytes).map_err(|error| ScannerError::Parse {
            what: "catalog release metadata".to_string(),
            detail: error.to_string(),
        })?;
    if release.draft || release.prerelease {
        return Err(ScannerError::Validation(
            "Catalog release channel returned a non-production release".to_string(),
        ));
    }
    let version = parse_version(release.tag_name.trim_start_matches('v'))?;
    let zip_asset_id = find_asset(&release.assets, ZIP_ASSET_NAME)?;
    let signature_asset_id = find_asset(&release.assets, SIGNATURE_ASSET_NAME)?;
    let notes = (!release.body.trim().is_empty()).then_some(release.body.trim().to_string());
    Ok(ReleaseAssets {
        version,
        notes,
        zip_asset_id,
        signature_asset_id,
    })
}

fn find_asset(assets: &[GithubAsset], expected_name: &str) -> Result<u64, ScannerError> {
    let matches = assets
        .iter()
        .filter(|asset| asset.name == expected_name)
        .map(|asset| asset.id)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [id] => Ok(*id),
        [] => Err(ScannerError::Validation(format!(
            "Catalog release does not include required asset '{expected_name}'"
        ))),
        _ => Err(ScannerError::Validation(format!(
            "Catalog release includes duplicate asset '{expected_name}'"
        ))),
    }
}

pub(crate) fn update_client() -> Result<reqwest::Client, ScannerError> {
    build_github_client("EMMM catalog updater")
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
    let host = response.url().host_str().unwrap_or_default();
    if !is_allowed_delivery_host(host) {
        return Err(ScannerError::Security(
            "Catalog asset redirect left an approved GitHub delivery host".to_string(),
        ));
    }
    read_response_limited(response, limit).await
}

fn installed_pack_and_source(
    app_data_dir: &Path,
) -> Result<(CatalogPack, GithubReleaseSource), ScannerError> {
    if !CatalogPack::root(app_data_dir).exists() {
        return Err(ScannerError::Validation(
            "Install a catalog pack before checking for updates".to_string(),
        ));
    }
    let pack = CatalogPack::load(app_data_dir)?;
    let source = GithubReleaseSource::parse(pack.source())?;
    Ok((pack, source))
}

fn validate_update_identity(
    current: &CatalogPack,
    candidate: &CatalogPack,
    source: &GithubReleaseSource,
) -> Result<(), ScannerError> {
    if candidate.id() != current.id() {
        return Err(ScannerError::Validation(
            "Catalog release uses an unexpected pack identifier".to_string(),
        ));
    }
    if GithubReleaseSource::parse(candidate.source())?.repository != source.repository {
        return Err(ScannerError::Validation(
            "Catalog release changes the update repository; import it manually to review the new source".to_string(),
        ));
    }
    Ok(())
}

fn parse_version(value: &str) -> Result<Version, ScannerError> {
    Version::parse(value).map_err(|_| {
        ScannerError::Validation("Catalog versions must use semantic versioning".to_string())
    })
}

pub(crate) fn verify_archive_signature(
    archive: &[u8],
    signature: &[u8],
) -> Result<(), ScannerError> {
    verify_signature_with_public_key(archive, signature, CATALOG_UPDATE_PUBLIC_KEY_HEX)
}

fn verify_signature_with_public_key(
    archive: &[u8],
    signature: &[u8],
    public_key_hex: &str,
) -> Result<(), ScannerError> {
    let signature = std::str::from_utf8(signature)
        .map_err(|_| ScannerError::Validation("Catalog signature is not UTF-8 text".to_string()))?
        .trim();
    let signature = decode_hex::<64>(signature, "Catalog signature")?;
    let public_key = decode_hex::<32>(public_key_hex, "Catalog public key")?;
    let key = VerifyingKey::from_bytes(&public_key)
        .map_err(|_| ScannerError::Validation("Catalog public key is invalid".to_string()))?;
    key.verify(archive, &Signature::from_bytes(&signature))
        .map_err(|_| ScannerError::Security("Catalog release signature is invalid".to_string()))
}

fn decode_hex<const N: usize>(value: &str, label: &str) -> Result<[u8; N], ScannerError> {
    if value.len() != N * 2 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ScannerError::Validation(format!(
            "{label} has an invalid format"
        )));
    }
    let mut bytes = [0_u8; N];
    for (index, output) in bytes.iter_mut().enumerate() {
        *output = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
            .map_err(|_| ScannerError::Validation(format!("{label} has an invalid format")))?;
    }
    Ok(bytes)
}

pub(crate) fn extract_archive(bytes: &[u8], destination: &Path) -> Result<(), ScannerError> {
    super::catalog_import::extract_catalog_archive(bytes, destination, "Catalog release archive")
}

fn staging_root(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(format!(".catalog-pack-staging-{}", Uuid::new_v4()))
}

#[cfg(test)]
mod tests {
    use super::super::catalog_import::{is_allowed_file, GithubReleaseSource};
    use super::{
        decode_hex, installed_pack_and_source, validate_update_identity,
        verify_signature_with_public_key,
    };
    use crate::modules::workspace::application::scanner::master_db::asset_pack::CatalogPack;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;
    use std::path::Path;

    fn write_pack(root: &Path, id: &str, source: &str) -> CatalogPack {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(
            root.join("manifest.json"),
            serde_json::to_vec(&json!({
                "id": id,
                "version": "1.4.0",
                "author": "Test",
                "source": source,
                "catalogs": {}
            }))
            .unwrap(),
        )
        .unwrap();
        CatalogPack::load_from_root(root.to_path_buf()).unwrap()
    }

    #[test]
    fn installed_pack_supplies_validated_update_repository() {
        let app_data = tempfile::tempdir().unwrap();
        write_pack(
            &CatalogPack::root(app_data.path()),
            "catalog-pack",
            "https://github.com/example/catalog-pack",
        );
        let (_, source) = installed_pack_and_source(app_data.path()).unwrap();
        assert_eq!(source.repository, "example/catalog-pack");
    }

    #[test]
    fn updater_rejects_missing_pack_and_unsafe_manifest_source() {
        let app_data = tempfile::tempdir().unwrap();
        assert!(installed_pack_and_source(app_data.path()).is_err());
        write_pack(
            &CatalogPack::root(app_data.path()),
            "catalog-pack",
            "http://localhost/catalog-pack",
        );
        assert!(installed_pack_and_source(app_data.path()).is_err());
    }

    #[test]
    fn signed_update_cannot_switch_pack_or_repository() {
        let root = tempfile::tempdir().unwrap();
        let current = write_pack(
            &root.path().join("current"),
            "catalog-pack",
            "https://github.com/example/catalog-pack",
        );
        let source = GithubReleaseSource::parse(current.source()).unwrap();
        let matching = write_pack(
            &root.path().join("matching"),
            "catalog-pack",
            "https://github.com/example/catalog-pack/releases/latest",
        );
        assert!(validate_update_identity(&current, &matching, &source).is_ok());
        let other_repo = write_pack(
            &root.path().join("other-repo"),
            "catalog-pack",
            "https://github.com/other/catalog-pack",
        );
        assert!(validate_update_identity(&current, &other_repo, &source).is_err());
        let other_pack = write_pack(
            &root.path().join("other-pack"),
            "another-pack",
            current.source(),
        );
        assert!(validate_update_identity(&current, &other_pack, &source).is_err());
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
    fn fixed_size_hex_decoder_rejects_bad_input() {
        assert!(decode_hex::<2>("abcd", "test").is_ok());
        assert!(decode_hex::<2>("abc", "test").is_err());
        assert!(decode_hex::<2>("zzzz", "test").is_err());
    }

    #[test]
    fn signature_verification_accepts_only_the_matching_archive() {
        let signing_key = SigningKey::from_bytes(&[9_u8; 32]);
        let archive = b"signed catalog archive";
        let signature = signing_key.sign(archive);
        let signature_text = signature
            .to_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let public_key_text = signing_key
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();

        assert!(verify_signature_with_public_key(
            archive,
            signature_text.as_bytes(),
            &public_key_text
        )
        .is_ok());
        assert!(verify_signature_with_public_key(
            b"tampered archive",
            signature_text.as_bytes(),
            &public_key_text
        )
        .is_err());
    }
}
