//! Crash-recoverable "Launch Vanilla (No Mods This Run)" orchestration.
//!
//! Captures enabled non-system mod folders into `vanilla_launch_state`, renames
//! them to `DISABLED <name>` under watcher suppression, launches the game, rolls
//! back immediately on launch failure, and restores (filtered by Safe Mode) on
//! explicit restore, game exit, or next app startup.

use crate::modules::games::adapters::sqlite::vanilla_launch as storage;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherSuppressor;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const VANILLA_STATE_CHANGED_EVENT: &str = "vanilla-launch:state-changed";
const DISABLED_PREFIX: &str = "DISABLED ";

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct VanillaLaunchStateDto {
    pub game_id: String,
    pub status: String,
    pub disabled_mod_count: u32,
    pub started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct RestoreVanillaResultDto {
    pub restored_count: u32,
    pub skipped_unsafe_count: u32,
    pub missing_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VanillaSnapshot {
    entries: Vec<VanillaSnapshotEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VanillaSnapshotEntry {
    enabled_path: String,
    disabled_path: String,
    is_safe: bool,
}

fn is_system_or_disabled_segment(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_none_or(|name| {
            crate::shared::folder_policy::is_system_mod_name(name)
                || crate::shared::folder_policy::is_disabled_name(name)
        })
}

fn disabled_sibling_path(enabled_path: &Path) -> Option<PathBuf> {
    let name = enabled_path.file_name()?.to_str()?;
    let parent = enabled_path.parent()?;
    Some(parent.join(format!("{DISABLED_PREFIX}{name}")))
}

fn build_snapshot_entries(
    mods_root: &Path,
    enabled_rows: Vec<(String, bool)>,
) -> Vec<VanillaSnapshotEntry> {
    let mut selected_roots: Vec<PathBuf> = Vec::new();
    let mut entries = Vec::new();

    for (raw_path, is_safe) in enabled_rows {
        let candidate = PathBuf::from(&raw_path);
        let full_path = if candidate.is_absolute() {
            candidate
        } else {
            mods_root.join(candidate)
        };
        if !full_path.is_dir() || is_system_or_disabled_segment(&full_path) {
            continue;
        }
        // Skip descendants whose ancestor is already scheduled for rename.
        if selected_roots
            .iter()
            .any(|ancestor| full_path.starts_with(ancestor))
        {
            continue;
        }
        let Some(disabled_path) = disabled_sibling_path(&full_path) else {
            continue;
        };
        selected_roots.push(full_path.clone());
        entries.push(VanillaSnapshotEntry {
            enabled_path: full_path.to_string_lossy().into_owned(),
            disabled_path: disabled_path.to_string_lossy().into_owned(),
            is_safe,
        });
    }

    entries
}

pub async fn get_vanilla_state_dto(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<VanillaLaunchStateDto>, AppError> {
    let Some(row) = storage::get_state(pool, game_id).await? else {
        return Ok(None);
    };
    let count = serde_json::from_str::<VanillaSnapshot>(&row.snapshot_json)
        .map(|snap| snap.entries.len() as u32)
        .unwrap_or(0);
    Ok(Some(VanillaLaunchStateDto {
        game_id: row.game_id,
        status: row.status,
        disabled_mod_count: count,
        started_at: row.started_at,
    }))
}

pub async fn prepare_vanilla_run(
    pool: &SqlitePool,
    game_id: &str,
    mods_root: &Path,
    suppressor: Option<&Arc<WatcherSuppressor>>,
) -> Result<VanillaLaunchStateDto, AppError> {
    if storage::get_state(pool, game_id).await?.is_some() {
        return Err(AppError::Validation(
            "A vanilla launch session is already active for this game. Restore mods first."
                .to_string(),
        ));
    }

    let enabled_rows = storage::load_enabled_mod_entries(pool, game_id).await?;
    let entries = build_snapshot_entries(mods_root, enabled_rows);
    let snapshot = VanillaSnapshot { entries };
    let snapshot_json = serde_json::to_string(&snapshot).map_err(|err| {
        AppError::Internal(format!("Failed to serialize vanilla snapshot: {err}"))
    })?;

    storage::upsert_state(pool, game_id, &snapshot_json, None, "preparing").await?;

    let suppressed_paths: Vec<PathBuf> = snapshot
        .entries
        .iter()
        .flat_map(|e| {
            [
                PathBuf::from(&e.enabled_path),
                PathBuf::from(&e.disabled_path),
            ]
        })
        .collect();
    let _guard = suppressor.map(|s| s.suppress_paths(suppressed_paths));

    let snapshot_entries = snapshot.entries.clone();
    let rename_outcome = tokio::task::spawn_blocking(move || {
        let mut renamed: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(snapshot_entries.len());
        for entry in &snapshot_entries {
            let src = PathBuf::from(&entry.enabled_path);
            let dst = PathBuf::from(&entry.disabled_path);
            if !src.exists() {
                continue;
            }
            if dst.exists() {
                rollback_renames(&renamed);
                return Err(AppError::Io(format!(
                    "Cannot disable mod for vanilla run because target already exists: {}",
                    dst.display()
                )));
            }
            if let Err(err) = std::fs::rename(&src, &dst) {
                rollback_renames(&renamed);
                return Err(AppError::Io(format!(
                    "Failed to disable '{}' for vanilla run: {err}",
                    src.display()
                )));
            }
            renamed.push((src, dst));
        }
        Ok::<(), AppError>(())
    })
    .await
    .map_err(|err| AppError::Io(format!("Vanilla launch prepare task failed: {err}")))?;
    if let Err(err) = rename_outcome {
        let _ = storage::delete_state(pool, game_id).await;
        return Err(err);
    }

    storage::set_status(pool, game_id, "active_run").await?;

    get_vanilla_state_dto(pool, game_id)
        .await?
        .ok_or_else(|| AppError::Internal("Vanilla state disappeared after commit".to_string()))
}

fn rollback_renames(renamed: &[(PathBuf, PathBuf)]) {
    for (src, dst) in renamed.iter().rev() {
        if dst.exists() && !src.exists() {
            let _ = std::fs::rename(dst, src);
        }
    }
}

pub async fn restore_vanilla_run(
    pool: &SqlitePool,
    game_id: &str,
    safe_mode_active: bool,
    suppressor: Option<&Arc<WatcherSuppressor>>,
) -> Result<RestoreVanillaResultDto, AppError> {
    let Some(row) = storage::get_state(pool, game_id).await? else {
        return Ok(RestoreVanillaResultDto {
            restored_count: 0,
            skipped_unsafe_count: 0,
            missing_count: 0,
        });
    };

    storage::set_status(pool, game_id, "restoring").await?;

    let snapshot =
        serde_json::from_str::<VanillaSnapshot>(&row.snapshot_json).unwrap_or(VanillaSnapshot {
            entries: Vec::new(),
        });

    let suppressed_paths: Vec<PathBuf> = snapshot
        .entries
        .iter()
        .flat_map(|e| {
            [
                PathBuf::from(&e.enabled_path),
                PathBuf::from(&e.disabled_path),
            ]
        })
        .collect();
    let _guard = suppressor.map(|s| s.suppress_paths(suppressed_paths));

    let mut restored_count = 0u32;
    let mut skipped_unsafe_count = 0u32;
    let mut missing_count = 0u32;

    for entry in &snapshot.entries {
        if safe_mode_active && !entry.is_safe {
            skipped_unsafe_count += 1;
            continue;
        }
        let enabled = PathBuf::from(&entry.enabled_path);
        let disabled = PathBuf::from(&entry.disabled_path);
        if disabled.exists() && !enabled.exists() {
            if let Err(err) = std::fs::rename(&disabled, &enabled) {
                log::warn!(
                    "vanilla_launch: failed to restore '{}' -> '{}': {}",
                    disabled.display(),
                    enabled.display(),
                    err
                );
            } else {
                restored_count += 1;
            }
        } else if enabled.exists() {
            restored_count += 1;
        } else {
            missing_count += 1;
        }
    }

    storage::delete_state(pool, game_id).await?;

    Ok(RestoreVanillaResultDto {
        restored_count,
        skipped_unsafe_count,
        missing_count,
    })
}

pub async fn recover_pending_vanilla_runs(
    pool: &SqlitePool,
    config: &ConfigService,
    suppressor: Option<&Arc<WatcherSuppressor>>,
) -> Vec<String> {
    let Ok(rows) = storage::list_all_states(pool).await else {
        return Vec::new();
    };
    if rows.is_empty() {
        return Vec::new();
    }

    let settings = config.get_settings();
    let mut recovered = Vec::new();

    for row in rows {
        let game = settings.games.iter().find(|g| g.id == row.game_id);
        let resolved_exe = game.and_then(|g| {
            crate::modules::games::application::executable_profiles::resolve_process_executable(
                g.game_type,
                g.game_exe.as_deref(),
            )
        });
        let running = tokio::task::spawn_blocking(move || {
            crate::modules::system::api::game_detector::is_game_running(resolved_exe.as_deref())
        })
        .await
        .unwrap_or(false);

        if running {
            continue;
        }

        let safe_mode = settings.safety.runtime_safe_mode_for(&row.game_id);
        match restore_vanilla_run(pool, &row.game_id, safe_mode, suppressor).await {
            Ok(result) => {
                log::info!(
                    "startup: recovered vanilla launch for '{}' (restored={}, skipped_unsafe={})",
                    row.game_id,
                    result.restored_count,
                    result.skipped_unsafe_count
                );
                recovered.push(row.game_id);
            }
            Err(err) => {
                log::warn!(
                    "startup: failed to recover vanilla launch for '{}': {}",
                    row.game_id,
                    err
                );
            }
        }
    }

    recovered
}

/// Watches the configured game process after a vanilla launch and auto-restores
/// disabled mods once the game is seen running and subsequently exits.
pub fn spawn_vanilla_exit_monitor(
    app: tauri::AppHandle,
    pool: SqlitePool,
    suppressor: Arc<WatcherSuppressor>,
    game: crate::modules::settings::api::config::GameConfig,
) {
    use tauri::{Emitter, Manager};

    let Some(resolved_exe) =
        crate::modules::games::application::executable_profiles::resolve_process_executable(
            game.game_type,
            game.game_exe.as_deref(),
        )
    else {
        return;
    };

    let game_id = game.id.clone();
    tokio::spawn(async move {
        let mut saw_running = false;
        let startup_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(90);

        // Give the launcher/game time to spawn before polling.
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;

        loop {
            if storage::get_state(&pool, &game_id)
                .await
                .ok()
                .flatten()
                .is_none()
            {
                return;
            }

            let exe_probe = resolved_exe.clone();
            let running = tokio::task::spawn_blocking(move || {
                crate::modules::system::api::game_detector::is_game_running(Some(
                    exe_probe.as_path(),
                ))
            })
            .await
            .unwrap_or(false);

            if running {
                saw_running = true;
            } else if saw_running {
                let safe_mode = app
                    .state::<ConfigService>()
                    .get_settings()
                    .safety
                    .runtime_safe_mode_for(&game_id);
                match restore_vanilla_run(&pool, &game_id, safe_mode, Some(&suppressor)).await {
                    Ok(res) => {
                        log::info!(
                            "vanilla_launch: auto-restored after game exit for '{}' (restored={}, skipped_unsafe={})",
                            game_id,
                            res.restored_count,
                            res.skipped_unsafe_count
                        );
                        let _ = app.emit(VANILLA_STATE_CHANGED_EVENT, &game_id);
                    }
                    Err(err) => {
                        log::warn!(
                            "vanilla_launch: auto-restore failed for '{}': {}",
                            game_id,
                            err
                        );
                    }
                }
                return;
            } else if tokio::time::Instant::now() >= startup_deadline {
                return;
            }

            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::games::adapters::sqlite::game::{upsert_game, GameRow};
    use crate::modules::games::domain::models::GameType;
    use tempfile::TempDir;

    async fn setup_test_db() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn vanilla_run_disables_mods_preserves_dot_folders_and_filters_safe_mode_on_restore() {
        let pool = setup_test_db().await;
        let tmp = TempDir::new().unwrap();
        let mods_root = tmp.path().join("Mods");
        let safe_mod = mods_root.join("SafeMod");
        let unsafe_mod = mods_root.join("UnsafeMod");
        let system_dir = mods_root.join(".emmm_data");
        std::fs::create_dir_all(&safe_mod).unwrap();
        std::fs::create_dir_all(&unsafe_mod).unwrap();
        std::fs::create_dir_all(&system_dir).unwrap();

        upsert_game(
            &pool,
            &GameRow {
                id: "g1".into(),
                name: "Genshin".into(),
                game_type: GameType::Gimi,
                path: tmp.path().to_string_lossy().into_owned(),
                mods_path: Some(mods_root.to_string_lossy().into_owned()),
                ready_to_move_path: None,
                game_exe: None,
                launcher_path: None,
                loader_exe: None,
                launch_mode: "standalone".into(),
                xxmi_launcher_exe: None,
                launch_args: None,
                pre_launch_json: None,
                standalone_launch_target: "direct_exe".into(),
                official_launcher_exe: None,
            },
        )
        .await
        .unwrap();

        for (id, path, is_safe) in [
            ("m1", &safe_mod, 1i64),
            ("m2", &unsafe_mod, 0i64),
            ("m3", &system_dir, 1i64),
        ] {
            let path_str = path.to_string_lossy().to_string();
            sqlx::query(
                "INSERT INTO mods (id, game_id, folder_path, folder_path_key, actual_name, status, is_safe)
                 VALUES (?, 'g1', ?, ?, ?, 1, ?)",
            )
            .bind(id)
            .bind(&path_str)
            .bind(path_str.to_ascii_lowercase())
            .bind(path.file_name().unwrap().to_string_lossy().to_string())
            .bind(is_safe)
            .execute(&pool)
            .await
            .unwrap();
        }

        let state = prepare_vanilla_run(&pool, "g1", &mods_root, None)
            .await
            .unwrap();
        assert_eq!(state.status, "active_run");
        assert_eq!(state.disabled_mod_count, 2);
        assert!(!safe_mod.exists());
        assert!(mods_root.join("DISABLED SafeMod").exists());
        assert!(!unsafe_mod.exists());
        assert!(mods_root.join("DISABLED UnsafeMod").exists());
        assert!(system_dir.exists(), ".emmm_data must never be disabled");

        // Duplicate vanilla run must be rejected while active.
        assert!(prepare_vanilla_run(&pool, "g1", &mods_root, None)
            .await
            .is_err());

        // Restore with Safe Mode ON: SafeMod returns, UnsafeMod stays DISABLED.
        let restored = restore_vanilla_run(&pool, "g1", true, None).await.unwrap();
        assert_eq!(restored.restored_count, 1);
        assert_eq!(restored.skipped_unsafe_count, 1);
        assert!(safe_mod.exists());
        assert!(mods_root.join("DISABLED UnsafeMod").exists());
        assert!(get_vanilla_state_dto(&pool, "g1").await.unwrap().is_none());
    }
}
