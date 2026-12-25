//! Application-level status and lifecycle service.
//!
//! Provides `check_config_status` (DB check for fresh install vs configured)
//! and `reset_database_service` (backup + full table clear).

use crate::modules::games::api::domain::models::ConfigStatus;
use crate::shared::errors::AppError;
use std::path::Path;

fn sqlite_artifact_path(database_path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut path = database_path.as_os_str().to_os_string();
    path.push(suffix);
    path.into()
}

pub(super) fn unique_quarantine_backup_path(
    app_data_dir: &Path,
    timestamp: u64,
) -> std::path::PathBuf {
    let base = app_data_dir.join(format!("app_corrupt_{timestamp}.db"));
    let artifacts_free = |candidate: &Path| {
        ["", "-wal", "-shm"]
            .iter()
            .all(|suffix| !sqlite_artifact_path(candidate, suffix).exists())
    };
    if artifacts_free(&base) {
        return base;
    }
    for attempt in 1..=100 {
        let candidate = app_data_dir.join(format!("app_corrupt_{timestamp}_{attempt}.db"));
        if artifacts_free(&candidate) {
            return candidate;
        }
    }
    base
}

pub(super) fn quarantine_database_files(
    database_path: &Path,
    backup_path: &Path,
) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let source = sqlite_artifact_path(database_path, suffix);
        if source.exists() {
            std::fs::rename(source, sqlite_artifact_path(backup_path, suffix))?;
        }
    }
    Ok(())
}

pub(super) fn is_sqlite_corruption_error(error: &sqlx::Error) -> bool {
    let message = error.to_string().to_ascii_lowercase();
    if let sqlx::Error::Database(db_error) = error {
        if let Some(code) = db_error.code() {
            let primary = code.split('.').next().unwrap_or(code.as_ref());
            // SQLITE_CORRUPT (11) and SQLITE_NOTADB (26), including extended codes.
            if matches!(primary, "11" | "26" | "267" | "523" | "779") {
                return true;
            }
        }
    }
    message.contains("file is not a database")
        || message.contains("database disk image is malformed")
        || message.contains("malformed")
        || message.contains("corrupt")
}

pub(super) async fn database_is_corrupt(database_path: &Path) -> bool {
    use sqlx::{Connection, SqliteConnection};

    if !database_path.is_file() {
        return false;
    }
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(database_path)
        .read_only(true);
    let mut connection = match SqliteConnection::connect_with(&options).await {
        Ok(connection) => connection,
        Err(error) => return is_sqlite_corruption_error(&error),
    };
    let is_corrupt = match sqlx::query_scalar::<_, String>("PRAGMA quick_check")
        .fetch_one(&mut connection)
        .await
    {
        Ok(result) => result != "ok",
        Err(_) => true,
    };
    let _ = connection.close().await;
    is_corrupt
}

const ASSET_MEDIA_SUBDIRS: &[&str] = &[
    "thumbnails",
    "discover-thumbnails",
    "themes",
    "custom-themes",
    "asset-pack",
    "catalog",
    "import-staging",
    "mod3d-textures",
    "mod3d-snapshots",
];
const ASSET_FORBIDDEN_SUBDIRS: &[&str] = &["discover", "trash", "logs"];

fn app_thumbnail_cache_dir(app_data_dir: &Path) -> std::path::PathBuf {
    crate::platform::images::thumbnail_cache::THUMBNAIL_CACHE_REL_PATH
        .iter()
        .fold(app_data_dir.to_path_buf(), |path, segment| {
            path.join(segment)
        })
}

pub(crate) fn asset_media_dirs(app_data_dir: &Path) -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = ASSET_MEDIA_SUBDIRS
        .iter()
        .map(|subdir| app_data_dir.join(subdir))
        .collect();
    dirs.push(app_thumbnail_cache_dir(app_data_dir));
    dirs
}

static ALLOWED_MOD_ROOTS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashSet<std::path::PathBuf>>,
> = std::sync::OnceLock::new();
static ALLOWED_BASE_ASSETS_DIR: std::sync::OnceLock<std::sync::Mutex<Option<std::path::PathBuf>>> =
    std::sync::OnceLock::new();
static ALLOWED_MOD3D_TEXTURE_FILES: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashSet<std::path::PathBuf>>,
> = std::sync::OnceLock::new();

/// Track a per-file `asset://` texture grant issued by `resolve_mod_3d_texture_preview_cmd`
/// so it can be revoked when game roots or `mod_3d_base_assets_dir` change.
pub(crate) fn track_allowed_mod3d_texture_file(path: std::path::PathBuf) {
    let tracked = ALLOWED_MOD3D_TEXTURE_FILES
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    let mut guard = crate::shared::sync::lock(tracked);
    guard.insert(path);
}

fn revoke_tracked_mod3d_texture_files(scope: &tauri::scope::fs::Scope) {
    if let Some(tracked) = ALLOWED_MOD3D_TEXTURE_FILES.get() {
        let mut guard = crate::shared::sync::lock(tracked);
        for file in guard.drain() {
            let _ = scope.forbid_file(&file);
        }
    }
}

/// Grant `asset://` protocol access only to explicit media subdirectories under
/// `app_data_dir` and currently configured game mod directories, revoking roots
/// and per-file 3D texture grants removed or invalidated since the last sync.
pub fn sync_asset_protocol_scope(app: &tauri::AppHandle) {
    use tauri::Manager;
    let scope = app.asset_protocol_scope();
    if let Ok(app_data_dir) = app.path().app_data_dir() {
        for dir in asset_media_dirs(&app_data_dir) {
            let _ = std::fs::create_dir_all(&dir);
            if let Err(error) = scope.allow_directory(&dir, true) {
                log::warn!(
                    "asset_protocol_scope: could not allow {}: {error}",
                    dir.display()
                );
            }
        }
        for subdir in ASSET_FORBIDDEN_SUBDIRS {
            let dir = app_data_dir.join(subdir);
            let _ = scope.forbid_directory(&dir, true);
        }
    }
    if let Some(config) = app.try_state::<crate::modules::settings::api::config::ConfigService>() {
        let (next_roots, next_base_assets_dir): (
            std::collections::HashSet<std::path::PathBuf>,
            Option<std::path::PathBuf>,
        ) = config.with_settings(|s| {
            let roots = s
                .games
                .iter()
                .map(|game| game.mod_path.clone())
                .filter(|root| !root.as_os_str().is_empty())
                .collect();
            (roots, s.external_tools.mod_3d_base_assets_dir.clone())
        });
        let tracked = ALLOWED_MOD_ROOTS
            .get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
        let mut guard = crate::shared::sync::lock(tracked);
        let tracked_base = ALLOWED_BASE_ASSETS_DIR.get_or_init(|| std::sync::Mutex::new(None));
        let mut base_guard = crate::shared::sync::lock(tracked_base);

        let roots_changed = *guard != next_roots;
        let base_changed = *base_guard != next_base_assets_dir;
        if roots_changed || base_changed {
            revoke_tracked_mod3d_texture_files(&scope);
        }

        for removed in guard.difference(&next_roots) {
            if let Err(error) = scope.forbid_directory(removed, true) {
                log::warn!("asset_protocol_scope: could not forbid removed mod root: {error}");
            }
        }
        for root in &next_roots {
            if let Err(error) = scope.allow_directory(root, true) {
                log::warn!("asset_protocol_scope: could not allow game mod root: {error}");
            }
        }
        *guard = next_roots;
        *base_guard = next_base_assets_dir;
    }
}

/// Determine whether the app has games configured.
/// Returns `HasConfig` when at least one game row exists; `FreshInstall` otherwise.
pub async fn check_config_status(pool: &sqlx::SqlitePool) -> Result<ConfigStatus, AppError> {
    let count = crate::modules::games::api::sqlite::game::count_games(pool).await?;

    if count > 0 {
        Ok(ConfigStatus::HasConfig)
    } else {
        Ok(ConfigStatus::FreshInstall)
    }
}

/// Back up the current database to the trash folder, then wipe all data from the DB.
/// Does NOT delete any mod files from disk — only clears database records.
pub async fn reset_database_service(
    pool: &sqlx::SqlitePool,
    app_data_dir: &Path,
    settings_revision: Option<u64>,
) -> Result<(), AppError> {
    let db_path = app_data_dir.join("app.db");
    let trash_dir = app_data_dir.join("trash");

    // Ensure trash directory exists
    if !trash_dir.exists() {
        std::fs::create_dir_all(&trash_dir)?;
    }

    // Create a consistent SQLite snapshot, including committed WAL state.
    if db_path.exists() {
        let epoch_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let backup_name = format!("app_backup_{}.db", epoch_secs);
        let backup_path = trash_dir.join(&backup_name);
        sqlx::query("VACUUM INTO ?")
            .bind(backup_path.to_string_lossy().into_owned())
            .execute(pool)
            .await?;
        log::info!("Database backed up to: {}", backup_path.display());
    }

    // Clean up cached image thumbnails (both legacy `thumbnails` and `cache/thumbnails`)
    for thumbnails_dir in [
        app_data_dir.join("thumbnails"),
        app_thumbnail_cache_dir(app_data_dir),
    ] {
        if thumbnails_dir.exists() {
            if let Err(e) = std::fs::remove_dir_all(&thumbnails_dir) {
                log::warn!("Failed to delete thumbnails directory: {e}");
            }
        }
    }
    crate::platform::images::thumbnail_cache::ThumbnailCache::clear_memory();

    // Clear all data from the database (tables only, no file deletion)
    Ok(
        crate::modules::system::adapters::sqlite::settings::reset_all_data_with_revision(
            pool,
            settings_revision,
        )
        .await?,
    )
}

#[cfg(test)]
mod tests {
    use super::asset_media_dirs;
    use std::path::Path;

    #[test]
    fn asset_media_dirs_includes_webp_thumbnail_cache_dir() {
        let app_data_dir = Path::new("app-data");
        let dirs = asset_media_dirs(app_data_dir);

        assert!(dirs.contains(&app_data_dir.join("cache").join("thumbnails")));
        assert!(dirs.contains(&app_data_dir.join("thumbnails")));
        assert!(dirs.contains(&app_data_dir.join("mod3d-textures")));
        assert!(dirs.contains(&app_data_dir.join("mod3d-snapshots")));
        assert!(!dirs.contains(&app_data_dir.join("discover")));
        assert!(!dirs.contains(&app_data_dir.join("logs")));
    }
}
