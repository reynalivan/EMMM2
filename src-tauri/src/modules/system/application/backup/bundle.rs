use super::snapshot::{
    apply_snapshot_payload_tx, collect_snapshot_payload, compress_json, decompress_json,
    ApplySnapshotOptions, GamePathRemapDto, ProfileSnapshotPayload, BACKUP_FORMAT_VERSION,
};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const MAX_BUNDLE_FILE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize, specta::Type)]
pub struct ProfileBundleSelectionDto {
    pub include_settings: bool,
    pub include_games: bool,
    pub include_collections: bool,
    pub include_gb_links: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProfileBundleEnvelope {
    format_version: u32,
    created_at_utc: String,
    app_version: String,
    payload_blake3: String,
    payload: ProfileSnapshotPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct UnmappedBackupGameDto {
    pub game_id: String,
    pub name: String,
    pub exported_path: String,
    pub exported_mod_path: Option<String>,
    pub path_exists: bool,
    pub mod_path_exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ProfileBackupPreviewDto {
    pub format_version: u32,
    pub created_at_utc: String,
    pub app_version: String,
    pub has_settings: bool,
    pub games_count: u32,
    pub collections_count: u32,
    pub gb_links_count: u32,
    pub unmapped_games: Vec<UnmappedBackupGameDto>,
}

#[derive(Debug, Clone, Deserialize, Serialize, specta::Type)]
pub struct ApplyProfileBackupRequestDto {
    pub source_path: String,
    pub apply_settings: bool,
    pub apply_games: bool,
    pub apply_collections: bool,
    pub replace_existing_collections: bool,
    pub apply_gb_links: bool,
    pub remaps: Vec<GamePathRemapDto>,
}

fn compute_payload_digest(payload: &ProfileSnapshotPayload) -> Result<String, AppError> {
    let raw = serde_json::to_vec(payload)?;
    Ok(blake3::hash(&raw).to_hex().to_string())
}

fn read_verified_envelope(source_path: &Path) -> Result<ProfileBundleEnvelope, AppError> {
    let meta = fs::symlink_metadata(source_path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(AppError::Security(
            "Profile backup import requires a regular non-symlink file".to_string(),
        ));
    }
    if meta.len() > MAX_BUNDLE_FILE_BYTES {
        return Err(AppError::Validation(
            "Profile backup file exceeds 50 MB size limit".to_string(),
        ));
    }
    let bytes = fs::read(source_path)?;
    let envelope: ProfileBundleEnvelope = decompress_json(&bytes)?;
    if envelope.format_version != BACKUP_FORMAT_VERSION {
        return Err(AppError::Validation(format!(
            "Unsupported profile bundle version: {}",
            envelope.format_version
        )));
    }
    let expected = compute_payload_digest(&envelope.payload)?;
    if expected != envelope.payload_blake3 {
        return Err(AppError::Validation(
            "Profile backup checksum mismatch — file may be corrupt or modified".to_string(),
        ));
    }
    Ok(envelope)
}

pub async fn export_profile_backup(
    pool: &SqlitePool,
    dest_path: &Path,
    selection: &ProfileBundleSelectionDto,
) -> Result<String, AppError> {
    let payload = collect_snapshot_payload(
        pool,
        selection.include_settings,
        selection.include_games,
        selection.include_collections,
        selection.include_gb_links,
    )
    .await?;
    let payload_blake3 = compute_payload_digest(&payload)?;
    let envelope = ProfileBundleEnvelope {
        format_version: BACKUP_FORMAT_VERSION,
        created_at_utc: payload.created_at_utc.clone(),
        app_version: payload.app_version.clone(),
        payload_blake3,
        payload,
    };
    let gz = compress_json(&envelope)?;
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic_write(dest_path, &gz)?;
    Ok(dest_path.to_string_lossy().to_string())
}

pub fn preview_profile_backup(source_path: &Path) -> Result<ProfileBackupPreviewDto, AppError> {
    let envelope = read_verified_envelope(source_path)?;
    let payload = &envelope.payload;

    let mut unmapped_games = Vec::new();
    let games_count = payload.games.as_ref().map_or(0, |g| g.len() as u32);
    if let Some(ref games) = payload.games {
        for g in games {
            let path_exists = !g.path.trim().is_empty() && Path::new(&g.path).exists();
            let mod_path_exists = g
                .mods_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none_or(|p| Path::new(p).exists());
            if !path_exists || !mod_path_exists {
                unmapped_games.push(UnmappedBackupGameDto {
                    game_id: g.id.clone(),
                    name: g.name.clone(),
                    exported_path: g.path.clone(),
                    exported_mod_path: g.mods_path.clone(),
                    path_exists,
                    mod_path_exists,
                });
            }
        }
    }

    Ok(ProfileBackupPreviewDto {
        format_version: envelope.format_version,
        created_at_utc: envelope.created_at_utc,
        app_version: envelope.app_version,
        has_settings: payload.app_settings.is_some(),
        games_count,
        collections_count: payload.collections.as_ref().map_or(0, |c| c.len() as u32),
        gb_links_count: payload.gb_links.as_ref().map_or(0, |l| l.len() as u32),
        unmapped_games,
    })
}

pub async fn apply_profile_backup(
    pool: &SqlitePool,
    config: &ConfigService,
    request: &ApplyProfileBackupRequestDto,
) -> Result<(), AppError> {
    let envelope = read_verified_envelope(Path::new(&request.source_path))?;
    let mut remaps = BTreeMap::new();
    for remap in &request.remaps {
        remaps.insert(remap.game_id.clone(), remap.clone());
    }

    apply_snapshot_payload_tx(
        pool,
        &envelope.payload,
        ApplySnapshotOptions {
            apply_settings: request.apply_settings,
            apply_games: request.apply_games,
            apply_collections: request.apply_collections,
            replace_collections: request.replace_existing_collections,
            apply_gb_links: request.apply_gb_links,
            remaps: &remaps,
        },
    )
    .await?;

    config.reload_from_db(pool).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{export_profile_backup, preview_profile_backup, ProfileBundleSelectionDto};
    use crate::modules::system::application::backup::snapshot::{
        compress_json, ProfileSnapshotPayload, BACKUP_FORMAT_VERSION,
    };
    use std::collections::BTreeMap;
    use std::fs;

    #[test]
    fn rejects_tampered_profile_bundle_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tampered.emmm-profile.json.gz");
        let payload = ProfileSnapshotPayload {
            format_version: BACKUP_FORMAT_VERSION,
            created_at_utc: "2026-12-19T00:00:00Z".to_string(),
            app_version: "2.0.2".to_string(),
            app_settings: Some(BTreeMap::from([("theme".to_string(), "onyx".to_string())])),
            games: None,
            collections: None,
            gb_links: None,
        };
        let env = serde_json::json!({
            "format_version": BACKUP_FORMAT_VERSION,
            "created_at_utc": payload.created_at_utc,
            "app_version": payload.app_version,
            "payload_blake3": "0000000000000000",
            "payload": payload,
        });
        fs::write(&file, compress_json(&env).unwrap()).unwrap();

        let err = preview_profile_backup(&file).unwrap_err();
        assert!(err.to_string().contains("checksum mismatch"));
    }

    #[tokio::test]
    async fn export_and_preview_bundle_roundtrip_excludes_credentials() {
        let ctx = crate::test_utils::init_test_db().await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("my-backup.emmm-profile.json.gz");

        let path = export_profile_backup(
            &ctx.pool,
            &dest,
            &ProfileBundleSelectionDto {
                include_settings: true,
                include_games: true,
                include_collections: true,
                include_gb_links: true,
            },
        )
        .await
        .unwrap();

        let preview = preview_profile_backup(std::path::Path::new(&path)).unwrap();
        assert_eq!(preview.format_version, 1);
        assert!(preview.has_settings);
    }
}
