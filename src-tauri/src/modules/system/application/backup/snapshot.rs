use crate::modules::games::api::sqlite::game::{self, GameRow};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;
use chrono::Utc;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const BACKUP_FORMAT_VERSION: u32 = 1;
pub const MAX_DAILY_SNAPSHOTS: usize = 30;
const MAX_DECOMPRESSED_BYTES: u64 = 50 * 1024 * 1024;
const SNAPSHOT_PREFIX: &str = "emmm-snapshot-";
const SNAPSHOT_SUFFIX: &str = ".json.gz";

const SAFE_APP_SETTINGS_KEYS: &[&str] = &[
    "theme",
    "language",
    "active_game_id",
    "auto_close_launcher",
    "safety_classification",
    "ai",
    "hotkeys",
    "keyviewer",
    "external_tools",
    "diagnostics",
    "cold_storage",
    "display_comfort",
    "hotkey_defaults_version",
    "history",
];

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct DailySnapshotSummaryDto {
    pub filename: String,
    pub created_at_utc: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub game_count: u32,
    pub collection_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotCollectionMod {
    pub mod_path: String,
    pub mod_path_key: Option<String>,
    pub object_ref_key: String,
    pub preview_path: Option<String>,
    pub node_type: Option<String>,
    pub warnings_json: String,
    pub is_safe: bool,
    pub safety_source: Option<String>,
    #[serde(default)]
    pub ini_preferences_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotCollectionObject {
    pub object_ref_key: String,
    pub object_display_name: Option<String>,
    pub is_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotCollection {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub name_key: Option<String>,
    pub is_safe: bool,
    #[serde(default = "default_true")]
    pub sync_ini_preferences: bool,
    #[serde(default)]
    pub swaplock_mode: Option<String>,
    #[serde(default)]
    pub is_locked: bool,
    pub signature: Option<String>,
    pub display_mod_count: i32,
    pub snapshot_json: Option<String>,
    pub mods: Vec<SnapshotCollectionMod>,
    pub objects: Vec<SnapshotCollectionObject>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotGbLink {
    pub game_id: String,
    pub mod_path_key: String,
    pub gb_item_id: Option<i64>,
    pub gb_file_id: Option<i64>,
    pub profile_url: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSnapshotPayload {
    pub format_version: u32,
    pub created_at_utc: String,
    pub app_version: String,
    #[serde(default)]
    pub app_settings: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub games: Option<Vec<GameRow>>,
    #[serde(default)]
    pub collections: Option<Vec<SnapshotCollection>>,
    #[serde(default)]
    pub gb_links: Option<Vec<SnapshotGbLink>>,
}

pub fn daily_backup_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("backups").join("daily")
}

pub fn sanitize_snapshot_filename(name: &str) -> Result<&str, AppError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with(SNAPSHOT_PREFIX)
        || !trimmed.ends_with(SNAPSHOT_SUFFIX)
        || trimmed.contains(['/', '\\'])
        || trimmed.contains("..")
    {
        return Err(AppError::Validation(
            "Invalid snapshot filename".to_string(),
        ));
    }
    Ok(trimmed)
}

pub async fn collect_snapshot_payload(
    pool: &SqlitePool,
    include_settings: bool,
    include_games: bool,
    include_collections: bool,
    include_gb_links: bool,
) -> Result<ProfileSnapshotPayload, AppError> {
    let allowed_keys: HashSet<&str> = SAFE_APP_SETTINGS_KEYS.iter().copied().collect();

    let app_settings = if include_settings {
        let rows = sqlx::query("SELECT key, value FROM app_settings")
            .fetch_all(pool)
            .await?;
        let mut map = BTreeMap::new();
        for row in rows {
            let key: String = row.try_get("key")?;
            let value: String = row.try_get("value")?;
            if allowed_keys.contains(key.as_str()) {
                map.insert(key, value);
            }
        }
        Some(map)
    } else {
        None
    };

    let games = if include_games {
        let rows = sqlx::query(
            r#"SELECT id, name, game_type, path, mods_path, ready_to_move_path,
                      game_exe, launcher_path, loader_exe, launch_mode,
                      xxmi_launcher_exe, launch_args, pre_launch_json,
                      standalone_launch_target, official_launcher_exe
               FROM games ORDER BY name ASC"#,
        )
        .fetch_all(pool)
        .await?;
        let mut list = Vec::with_capacity(rows.len());
        for row in rows {
            let game_type_raw: i64 = row.try_get("game_type")?;
            let Some(game_type) = crate::modules::games::api::domain::models::GameType::from_repr(
                game_type_raw as i32,
            ) else {
                continue;
            };
            list.push(GameRow {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                game_type,
                path: row.try_get("path")?,
                mods_path: row.try_get("mods_path")?,
                ready_to_move_path: row.try_get("ready_to_move_path")?,
                game_exe: row.try_get("game_exe")?,
                launcher_path: row.try_get("launcher_path")?,
                loader_exe: row.try_get("loader_exe")?,
                launch_mode: row.try_get("launch_mode")?,
                xxmi_launcher_exe: row.try_get("xxmi_launcher_exe")?,
                launch_args: row.try_get("launch_args")?,
                pre_launch_json: row.try_get("pre_launch_json").ok().flatten(),
                standalone_launch_target: row
                    .try_get("standalone_launch_target")
                    .unwrap_or_else(|_| "direct_exe".to_string()),
                official_launcher_exe: row.try_get("official_launcher_exe").ok().flatten(),
            });
        }
        Some(list)
    } else {
        None
    };

    let collections = if include_collections {
        let c_rows = sqlx::query(
            r#"SELECT c.id, c.game_id, c.name, c.name_key, c.is_safe,
                      c.sync_ini_preferences, c.swaplock_mode, c.is_locked, c.signature, c.display_mod_count, c.snapshot_json
               FROM collections c
               LEFT JOIN collection_runtime_state r ON r.game_id = c.game_id
               WHERE r.draft_collection_id IS NULL OR r.draft_collection_id != c.id
               ORDER BY c.game_id, c.name"#,
        )
        .fetch_all(pool)
        .await?;

        let mut mods_by_collection: HashMap<String, Vec<SnapshotCollectionMod>> = HashMap::new();
        let mut objects_by_collection: HashMap<String, Vec<SnapshotCollectionObject>> =
            HashMap::new();
        if !c_rows.is_empty() {
            let mod_rows = sqlx::query(
                r#"SELECT cm.collection_id, cm.mod_path, cm.mod_path_key, cm.object_ref_key,
                          cm.preview_path, cm.node_type, cm.warnings_json, cm.is_safe,
                          cm.safety_source, cm.ini_preferences_json
                   FROM collection_mods cm
                   INNER JOIN collections c ON c.id = cm.collection_id
                   LEFT JOIN collection_runtime_state r ON r.game_id = c.game_id
                   WHERE r.draft_collection_id IS NULL OR r.draft_collection_id != c.id"#,
            )
            .fetch_all(pool)
            .await?;
            for mr in mod_rows {
                let cid: String = mr.try_get("collection_id")?;
                mods_by_collection
                    .entry(cid)
                    .or_default()
                    .push(SnapshotCollectionMod {
                        mod_path: mr.try_get("mod_path")?,
                        mod_path_key: mr.try_get("mod_path_key")?,
                        object_ref_key: mr.try_get("object_ref_key")?,
                        preview_path: mr.try_get("preview_path")?,
                        node_type: mr.try_get("node_type")?,
                        warnings_json: mr.try_get("warnings_json")?,
                        is_safe: mr.try_get::<i64, _>("is_safe")? != 0,
                        safety_source: mr.try_get("safety_source")?,
                        ini_preferences_json: mr.try_get("ini_preferences_json").ok().flatten(),
                    });
            }

            let obj_rows = sqlx::query(
                r#"SELECT co.collection_id, co.object_ref_key, co.object_display_name, co.is_enabled
                   FROM collection_objects co
                   INNER JOIN collections c ON c.id = co.collection_id
                   LEFT JOIN collection_runtime_state r ON r.game_id = c.game_id
                   WHERE r.draft_collection_id IS NULL OR r.draft_collection_id != c.id"#,
            )
            .fetch_all(pool)
            .await?;
            for or in obj_rows {
                let cid: String = or.try_get("collection_id")?;
                objects_by_collection
                    .entry(cid)
                    .or_default()
                    .push(SnapshotCollectionObject {
                        object_ref_key: or.try_get("object_ref_key")?,
                        object_display_name: or.try_get("object_display_name")?,
                        is_enabled: or.try_get::<i64, _>("is_enabled")? != 0,
                    });
            }
        }

        let mut col_list = Vec::with_capacity(c_rows.len());
        for row in c_rows {
            let cid: String = row.try_get("id")?;
            let mods = mods_by_collection.remove(&cid).unwrap_or_default();
            let objects = objects_by_collection.remove(&cid).unwrap_or_default();

            col_list.push(SnapshotCollection {
                id: cid,
                game_id: row.try_get("game_id")?,
                name: row.try_get("name")?,
                name_key: row.try_get("name_key")?,
                is_safe: row.try_get::<i64, _>("is_safe")? != 0,
                sync_ini_preferences: row.try_get::<i64, _>("sync_ini_preferences").unwrap_or(1)
                    != 0,
                swaplock_mode: row
                    .try_get::<Option<String>, _>("swaplock_mode")
                    .ok()
                    .flatten(),
                is_locked: row.try_get::<i64, _>("is_locked").unwrap_or(0) != 0,
                signature: row.try_get("signature")?,
                display_mod_count: row.try_get("display_mod_count")?,
                snapshot_json: row.try_get("snapshot_json")?,
                mods,
                objects,
            });
        }
        Some(col_list)
    } else {
        None
    };

    let gb_links = if include_gb_links {
        let rows = sqlx::query(
            r#"SELECT game_id, mod_path_key, gb_item_id, gb_file_id, profile_url, source
               FROM mod_gb_links ORDER BY game_id, mod_path_key"#,
        )
        .fetch_all(pool)
        .await?;
        let mut links = Vec::with_capacity(rows.len());
        for row in rows {
            links.push(SnapshotGbLink {
                game_id: row.try_get("game_id")?,
                mod_path_key: row.try_get("mod_path_key")?,
                gb_item_id: row.try_get("gb_item_id")?,
                gb_file_id: row.try_get("gb_file_id")?,
                profile_url: row.try_get("profile_url")?,
                source: row.try_get("source")?,
            });
        }
        Some(links)
    } else {
        None
    };

    Ok(ProfileSnapshotPayload {
        format_version: BACKUP_FORMAT_VERSION,
        created_at_utc: Utc::now().to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        app_settings,
        games,
        collections,
        gb_links,
    })
}

pub fn compress_json<T: Serialize>(value: &T) -> Result<Vec<u8>, AppError> {
    let raw = serde_json::to_vec(value)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    Ok(encoder.finish()?)
}

pub fn decompress_json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, AppError> {
    let mut decoder = GzDecoder::new(bytes).take(MAX_DECOMPRESSED_BYTES + 1);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out)?;
    if out.len() as u64 > MAX_DECOMPRESSED_BYTES {
        return Err(AppError::Validation(
            "Backup archive exceeds maximum decompressed size limit (50 MB)".to_string(),
        ));
    }
    serde_json::from_slice(&out)
        .map_err(|err| AppError::Validation(format!("Invalid backup archive JSON: {err}")))
}

/// Write today's UTC snapshot (`emmm-snapshot-YYYYMMDD.json.gz`) if missing, then prune > 30 files.
pub async fn ensure_daily_snapshot(
    app_data_dir: &Path,
    pool: &SqlitePool,
) -> Result<Option<PathBuf>, AppError> {
    let dir = daily_backup_dir(app_data_dir);
    let date_tag = Utc::now().format("%Y%m%d").to_string();
    let dest = dir.join(format!("{SNAPSHOT_PREFIX}{date_tag}{SNAPSHOT_SUFFIX}"));
    if dest.exists() {
        prune_old_daily_snapshots(&dir, MAX_DAILY_SNAPSHOTS);
        return Ok(None);
    }

    fs::create_dir_all(&dir)?;
    let payload = collect_snapshot_payload(pool, true, true, true, true).await?;
    let gz = compress_json(&payload)?;
    atomic_write(&dest, &gz)?;
    prune_old_daily_snapshots(&dir, MAX_DAILY_SNAPSHOTS);
    Ok(Some(dest))
}

/// Immediately write a fresh UTC snapshot (`emmm-snapshot-YYYYMMDD-HHMMSS.json.gz`).
pub async fn capture_daily_snapshot_now(
    app_data_dir: &Path,
    pool: &SqlitePool,
) -> Result<DailySnapshotSummaryDto, AppError> {
    let dir = daily_backup_dir(app_data_dir);
    fs::create_dir_all(&dir)?;
    let ts_tag = Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let filename = format!("{SNAPSHOT_PREFIX}{ts_tag}{SNAPSHOT_SUFFIX}");
    let dest = dir.join(&filename);
    let payload = collect_snapshot_payload(pool, true, true, true, true).await?;
    let gz = compress_json(&payload)?;
    let size_bytes = gz.len() as u64;
    atomic_write(&dest, &gz)?;
    prune_old_daily_snapshots(&dir, MAX_DAILY_SNAPSHOTS);
    Ok(DailySnapshotSummaryDto {
        filename,
        created_at_utc: payload.created_at_utc,
        size_bytes,
        game_count: payload.games.as_ref().map_or(0, |g| g.len() as u32),
        collection_count: payload.collections.as_ref().map_or(0, |c| c.len() as u32),
    })
}

pub fn prune_old_daily_snapshots(dir: &Path, max_keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(SNAPSHOT_PREFIX) && n.ends_with(SNAPSHOT_SUFFIX))
        })
        .collect();
    files.sort();
    while files.len() > max_keep {
        let oldest = files.remove(0);
        let _ = fs::remove_file(oldest);
    }
}

pub fn list_daily_snapshots(app_data_dir: &Path) -> Result<Vec<DailySnapshotSummaryDto>, AppError> {
    let dir = daily_backup_dir(app_data_dir);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
        else {
            continue;
        };
        if sanitize_snapshot_filename(&name).is_err() || !path.is_file() {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let size_bytes = bytes.len() as u64;
        if let Ok(payload) = decompress_json::<ProfileSnapshotPayload>(&bytes) {
            out.push(DailySnapshotSummaryDto {
                filename: name,
                created_at_utc: payload.created_at_utc,
                size_bytes,
                game_count: payload.games.as_ref().map_or(0, |g| g.len() as u32),
                collection_count: payload.collections.as_ref().map_or(0, |c| c.len() as u32),
            });
        }
    }
    out.sort_by(|a, b| b.filename.cmp(&a.filename));
    Ok(out)
}

pub async fn restore_daily_snapshot(
    app_data_dir: &Path,
    pool: &SqlitePool,
    config: &ConfigService,
    filename: &str,
) -> Result<(), AppError> {
    let clean_name = sanitize_snapshot_filename(filename)?;
    let backup_dir = daily_backup_dir(app_data_dir);
    let dir_meta = fs::symlink_metadata(&backup_dir)
        .map_err(|_| AppError::NotFound(format!("Snapshot '{clean_name}'")))?;
    if !dir_meta.is_dir() || crate::platform::fs::file_utils::is_reparse_or_symlink(&dir_meta) {
        return Err(AppError::Security(
            "Daily snapshot directory must not be a symlink or reparse point".into(),
        ));
    }
    let path = backup_dir.join(clean_name);
    let canonical_path =
        crate::platform::fs::file_utils::ensure_non_symlink_within(&backup_dir, &path)?;
    if !canonical_path.is_file() {
        return Err(AppError::NotFound(format!("Snapshot '{clean_name}'")));
    }
    let bytes = fs::read(&canonical_path)?;
    let payload: ProfileSnapshotPayload = decompress_json(&bytes)?;
    let empty_remaps = BTreeMap::new();
    apply_snapshot_payload_tx(
        pool,
        &payload,
        ApplySnapshotOptions {
            apply_settings: true,
            apply_games: true,
            apply_collections: true,
            replace_collections: true,
            apply_gb_links: true,
            remaps: &empty_remaps,
        },
    )
    .await?;
    config.reload_from_db(pool).await?;
    Ok(())
}

pub fn validate_relative_snapshot_path(raw: &str) -> Result<(), AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(AppError::Validation(
            "Empty or null path inside backup".to_string(),
        ));
    }
    let path = Path::new(trimmed);
    for comp in path.components() {
        if matches!(
            comp,
            std::path::Component::ParentDir
                | std::path::Component::Prefix(_)
                | std::path::Component::RootDir
        ) {
            return Err(AppError::Security(format!(
                "Unsafe traversal or absolute path in backup: {trimmed}"
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize, Serialize, specta::Type)]
pub struct GamePathRemapDto {
    pub game_id: String,
    pub path: String,
    pub mod_path: String,
}

pub struct ApplySnapshotOptions<'a> {
    pub apply_settings: bool,
    pub apply_games: bool,
    pub apply_collections: bool,
    pub replace_collections: bool,
    pub apply_gb_links: bool,
    pub remaps: &'a BTreeMap<String, GamePathRemapDto>,
}

pub async fn apply_snapshot_payload_tx(
    pool: &SqlitePool,
    payload: &ProfileSnapshotPayload,
    options: ApplySnapshotOptions<'_>,
) -> Result<(), AppError> {
    let ApplySnapshotOptions {
        apply_settings,
        apply_games,
        apply_collections,
        replace_collections,
        apply_gb_links,
        remaps,
    } = options;
    if payload.format_version != BACKUP_FORMAT_VERSION {
        return Err(AppError::Validation(format!(
            "Unsupported backup format version: {}",
            payload.format_version
        )));
    }

    if apply_collections {
        if let Some(ref collections) = payload.collections {
            for col in collections {
                for m in &col.mods {
                    if !Path::new(&m.mod_path).is_absolute() {
                        validate_relative_snapshot_path(&m.mod_path)?;
                    }
                }
            }
        }
    }

    let allowed_keys: HashSet<&str> = SAFE_APP_SETTINGS_KEYS.iter().copied().collect();
    let mut tx = pool.begin().await?;

    if apply_settings {
        if let Some(ref settings_map) = payload.app_settings {
            for (k, v) in settings_map {
                if !allowed_keys.contains(k.as_str()) {
                    continue;
                }
                sqlx::query(
                    "INSERT INTO app_settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )
                .bind(k)
                .bind(v)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    if apply_games {
        if let Some(ref games) = payload.games {
            for g in games {
                let mut cloned = g.clone();
                if let Some(remap) = remaps.get(&cloned.id) {
                    if !remap.path.trim().is_empty() {
                        cloned.path = remap.path.trim().to_string();
                    }
                    if !remap.mod_path.trim().is_empty() {
                        cloned.mods_path = Some(remap.mod_path.trim().to_string());
                    }
                }
                game::upsert_game(&mut *tx, &cloned).await?;
            }
        }
    }

    if apply_collections {
        if let Some(ref collections) = payload.collections {
            if replace_collections {
                // Keep surviving collection IDs in place so `collection_runtime_state`
                // foreign keys (`ON DELETE SET NULL`) are not wiped by delete-then-reinsert.
                if collections.is_empty() {
                    sqlx::query("DELETE FROM collections WHERE id NOT IN (SELECT draft_collection_id FROM collection_runtime_state WHERE draft_collection_id IS NOT NULL)")
                        .execute(&mut *tx)
                        .await?;
                } else {
                    let mut delete_builder = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
                        "DELETE FROM collections WHERE id NOT IN (SELECT draft_collection_id FROM collection_runtime_state WHERE draft_collection_id IS NOT NULL) AND id NOT IN (",
                    );
                    let mut separated = delete_builder.separated(", ");
                    for col in collections {
                        separated.push_bind(&col.id);
                    }
                    delete_builder.push(")");
                    delete_builder.build().execute(&mut *tx).await?;
                }
            }
            for col in collections {
                let has_swaplock_mode = col.swaplock_mode.is_some();
                let swaplock_mode = col.swaplock_mode.as_deref().unwrap_or("inherit");
                sqlx::query(
                    r#"INSERT INTO collections (id, game_id, name, name_key, is_safe, sync_ini_preferences, swaplock_mode, is_locked, signature, display_mod_count, snapshot_json)
                       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                       ON CONFLICT(id) DO UPDATE SET
                         -- Keep game_id immutable on conflict so an imported backup cannot hijack an existing collection across games.
                         name = excluded.name,
                         name_key = excluded.name_key,
                         is_safe = excluded.is_safe,
                         sync_ini_preferences = excluded.sync_ini_preferences,
                         swaplock_mode = CASE WHEN ? THEN excluded.swaplock_mode ELSE collections.swaplock_mode END,
                         is_locked = excluded.is_locked,
                         signature = excluded.signature,
                         display_mod_count = excluded.display_mod_count,
                         snapshot_json = excluded.snapshot_json"#,
                )
                .bind(&col.id)
                .bind(&col.game_id)
                .bind(&col.name)
                .bind(&col.name_key)
                .bind(if col.is_safe { 1_i64 } else { 0_i64 })
                .bind(if col.sync_ini_preferences { 1_i64 } else { 0_i64 })
                .bind(swaplock_mode)
                .bind(if col.is_locked { 1_i64 } else { 0_i64 })
                .bind(&col.signature)
                .bind(col.display_mod_count)
                .bind(&col.snapshot_json)
                .bind(i64::from(has_swaplock_mode))
                .execute(&mut *tx)
                .await?;

                sqlx::query("DELETE FROM collection_mods WHERE collection_id = ?")
                    .bind(&col.id)
                    .execute(&mut *tx)
                    .await?;
                for m in &col.mods {
                    sqlx::query(
                        r#"INSERT INTO collection_mods (collection_id, mod_path, mod_path_key, object_ref_key, preview_path, node_type, warnings_json, is_safe, safety_source, ini_preferences_json)
                           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
                    )
                    .bind(&col.id)
                    .bind(&m.mod_path)
                    .bind(&m.mod_path_key)
                    .bind(&m.object_ref_key)
                    .bind(&m.preview_path)
                    .bind(&m.node_type)
                    .bind(&m.warnings_json)
                    .bind(if m.is_safe { 1_i64 } else { 0_i64 })
                    .bind(&m.safety_source)
                    .bind(&m.ini_preferences_json)
                    .execute(&mut *tx)
                    .await?;
                }

                sqlx::query("DELETE FROM collection_objects WHERE collection_id = ?")
                    .bind(&col.id)
                    .execute(&mut *tx)
                    .await?;
                for o in &col.objects {
                    sqlx::query(
                        r#"INSERT INTO collection_objects (collection_id, object_ref_key, object_display_name, is_enabled)
                           VALUES (?, ?, ?, ?)"#,
                    )
                    .bind(&col.id)
                    .bind(&o.object_ref_key)
                    .bind(&o.object_display_name)
                    .bind(if o.is_enabled { 1_i64 } else { 0_i64 })
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }
    }

    if apply_gb_links {
        if let Some(ref links) = payload.gb_links {
            for link in links {
                sqlx::query(
                    r#"INSERT INTO mod_gb_links (game_id, mod_path_key, gb_item_id, gb_file_id, profile_url, source)
                       VALUES (?, ?, ?, ?, ?, ?)
                       ON CONFLICT(game_id, mod_path_key) DO UPDATE SET
                         gb_item_id = excluded.gb_item_id,
                         gb_file_id = excluded.gb_file_id,
                         profile_url = excluded.profile_url,
                         source = excluded.source"#,
                )
                .bind(&link.game_id)
                .bind(&link.mod_path_key)
                .bind(link.gb_item_id)
                .bind(link.gb_file_id)
                .bind(&link.profile_url)
                .bind(&link.source)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        daily_backup_dir, list_daily_snapshots, prune_old_daily_snapshots,
        sanitize_snapshot_filename, validate_relative_snapshot_path, MAX_DAILY_SNAPSHOTS,
    };
    use std::fs;

    #[test]
    fn prunes_excess_daily_snapshots_keeping_newest() {
        let dir = tempfile::tempdir().unwrap();
        let daily = daily_backup_dir(dir.path());
        fs::create_dir_all(&daily).unwrap();
        for day in 1..=35 {
            let path = daily.join(format!("emmm-snapshot-202601{:02}.json.gz", day));
            fs::write(path, b"dummy").unwrap();
        }
        prune_old_daily_snapshots(&daily, MAX_DAILY_SNAPSHOTS);
        let remaining: Vec<_> = fs::read_dir(&daily).unwrap().flatten().collect();
        assert_eq!(remaining.len(), 30);
        assert!(!daily.join("emmm-snapshot-20260101.json.gz").exists());
        assert!(daily.join("emmm-snapshot-20260135.json.gz").exists());
    }

    #[test]
    fn rejects_traversal_filenames_and_relative_paths() {
        assert!(sanitize_snapshot_filename("../secret.json.gz").is_err());
        assert!(sanitize_snapshot_filename("emmm-snapshot-20261219.json.gz").is_ok());
        assert!(validate_relative_snapshot_path("Raiden/CustomMod").is_ok());
        assert!(validate_relative_snapshot_path("../outside").is_err());
        assert!(validate_relative_snapshot_path("C:\\Windows\\System32").is_err());
        assert!(list_daily_snapshots(tempfile::tempdir().unwrap().path())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn snapshot_collection_is_locked_defaults_false_and_round_trips() {
        let legacy: super::SnapshotCollection = serde_json::from_str(
            r#"{"id":"c1","game_id":"g1","name":"Old","name_key":"old","is_safe":true,"signature":null,"display_mod_count":0,"snapshot_json":null,"mods":[],"objects":[]}"#,
        )
        .unwrap();
        assert!(!legacy.is_locked);
        assert!(legacy.sync_ini_preferences);
        assert!(legacy.swaplock_mode.is_none());

        let mut locked = legacy;
        locked.is_locked = true;
        locked.swaplock_mode = Some("lock_gameplay".to_string());
        let bytes = super::compress_json(&locked).unwrap();
        let restored: super::SnapshotCollection = super::decompress_json(&bytes).unwrap();
        assert!(restored.is_locked);
        assert_eq!(restored.swaplock_mode.as_deref(), Some("lock_gameplay"));
    }
}
