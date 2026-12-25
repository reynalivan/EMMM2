//! Startup bootstrap steps extracted from the Tauri `.setup()` closure.
//!
//! Ordering is load-bearing: window recovery -> thumbnail cache -> database pool
//! (with corrupt-db recovery) -> config -> hotkeys -> task GC + boot reconcile.
//! `lib.rs` keeps the `.manage()` / plugin / command registration and calls these
//! in the same order.

use crate::shared::errors::AppError;
use tauri::Manager;

const MUTATION_JOURNAL_HISTORY_LIMIT: usize = 256;

pub(super) async fn initialize_mutation_coordinator(
    app: &tauri::AppHandle,
) -> Result<Vec<String>, crate::shared::errors::AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    let journal_path = app_data_dir.join("mutation-journal.json");
    let journal = std::sync::Arc::new(crate::modules::mutation::journal::OperationJournal::open(
        journal_path,
        MUTATION_JOURNAL_HISTORY_LIMIT,
    )?);
    if super::readonly_audit::is_active() {
        super::readonly_audit::ensure_empty_journal(journal.entries().len())?;
    }
    let game_roots = app
        .state::<crate::modules::settings::api::config::ConfigService>()
        .with_settings(|settings| {
            settings
                .games
                .iter()
                .map(|game| (game.id.clone(), game.mod_path.clone()))
                .collect::<std::collections::HashMap<_, _>>()
        });
    let pool = app.state::<sqlx::SqlitePool>();
    let mut ready_to_move_roots = std::collections::HashMap::new();
    let mut inbox_tasks = tokio::task::JoinSet::new();
    for game_id in game_roots.keys().cloned() {
        let task_app = app.clone();
        let task_pool = pool.inner().clone();
        inbox_tasks.spawn(async move {
            let result = crate::modules::ingestion::api::import_batch::ready_to_move::resolve_mod_inbox_root(
                &task_app,
                &task_pool,
                &game_id,
                None,
            )
            .await;
            (game_id, result)
        });
    }
    while let Some(joined) = inbox_tasks.join_next().await {
        match joined {
            Ok((game_id, Ok(root))) => {
                ready_to_move_roots.insert(game_id, root);
            }
            Ok((game_id, Err(error))) => {
                log::warn!(
                    "startup: ReadyToMove recovery root for game {game_id} is unavailable: {error}"
                );
            }
            Err(error) => {
                log::warn!("startup: ReadyToMove recovery root task failed: {error}");
            }
        }
    }
    let roots = crate::modules::mutation::recovery::RecoveryRoots::new(
        game_roots.clone(),
        app_data_dir.join("import-staging"),
    )
    .with_ready_to_move_roots(ready_to_move_roots);
    let recovered = crate::modules::mutation::recovery::RecoveryRunner::new(journal.clone(), roots)
        .with_projection_pool(pool.inner().clone())
        .run_recovery()
        .await?;
    let recorded_quarantines = journal
        .entries()
        .into_iter()
        .filter(|operation| {
            matches!(
                operation.kind.as_str(),
                "delete-mod" | "bulk-delete" | "trash-folder-conflict-candidate"
            ) && operation.status == crate::modules::mutation::journal::OperationStatus::Completed
                && operation.database_projection_status
                    == crate::modules::mutation::journal::DatabaseProjectionStatus::Committed
        })
        .flat_map(|operation| {
            let game_root = game_roots.get(&operation.game_id).cloned();
            let expected_root_identity = operation.source_epoch;
            operation.steps.into_iter().filter_map(move |step| {
                let path = (step.status == crate::modules::mutation::journal::StepStatus::Applied)
                    .then_some(step.new_path)
                    .flatten()?;
                Some(
                    crate::modules::library::api::mods::trash::RecordedQuarantine {
                        path,
                        source_path: step.old_path,
                        game_root: game_root.as_ref()?.clone(),
                        expected_root_identity: expected_root_identity.clone(),
                        expected_identity: step.expected_identity,
                    },
                )
            })
        })
        .collect::<Vec<_>>();
    app.state::<crate::modules::mutation::coordinator::MutationCoordinator>()
        .configure(journal)?;
    if !recorded_quarantines.is_empty() {
        tokio::task::spawn_blocking(move || {
            for warning in crate::modules::library::api::mods::trash::finalize_recorded_quarantines(
                recorded_quarantines,
            ) {
                log::warn!("Pending trash quarantine cleanup failed: {warning}");
            }
        });
    }
    Ok(recovered)
}

/// Re-centers the main window when it was restored onto a monitor that no longer
/// exists (disconnected display).
pub fn center_window_if_offscreen(app_handle: &tauri::AppHandle) {
    if let Some(window) = app_handle.get_webview_window("main") {
        if let Ok(outer_pos) = window.outer_position() {
            let mut is_visible = false;
            if let Ok(monitors) = window.available_monitors() {
                for monitor in monitors {
                    let m_pos = monitor.position();
                    let m_size = monitor.size();
                    if outer_pos.x >= m_pos.x
                        && outer_pos.x < m_pos.x + m_size.width as i32
                        && outer_pos.y >= m_pos.y
                        && outer_pos.y < m_pos.y + m_size.height as i32
                    {
                        is_visible = true;
                        break;
                    }
                }
            }
            if !is_visible {
                log::warn!(
                    "Window spawned off-screen (disconnected monitor). Centering on primary."
                );
                let _ = window.center();
            }
        }
    }
}

/// Opens the SQLite pool and runs migrations. A corrupt database is renamed to
/// `app_corrupt_<unix_ts>.db` and re-created from scratch. Stable-id and
/// unicode-key backfills run afterwards and are best-effort.
#[cfg(desktop)]
pub fn try_init_pool(app_data_dir: &std::path::Path) -> Result<sqlx::SqlitePool, AppError> {
    use tauri::async_runtime::block_on;

    let db_path = app_data_dir.join("app.db");
    if !app_data_dir.exists() {
        std::fs::create_dir_all(app_data_dir).map_err(|error| {
            AppError::Db(format!(
                "Could not create application data directory {}: {error}",
                app_data_dir.display()
            ))
        })?;
    }

    block_on(async {
        use sqlx::sqlite::{
            SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous,
        };
        let try_init = || async {
            // sqlx leaves these unset, so SQLite falls back to `DELETE` + `FULL`
            // — roughly three fsyncs per autocommit statement, paid per row by
            // every bulk toggle, delete and projection refresh.
            //
            // `NORMAL` under WAL can lose the last transactions on power loss,
            // which is the right trade here: the filesystem is the source of
            // truth and a lost index write is repaired by the next reconcile.
            let opts = SqliteConnectOptions::new()
                .filename(&db_path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .synchronous(SqliteSynchronous::Normal)
                .busy_timeout(std::time::Duration::from_secs(5))
                .pragma("cache_size", "-64000")
                .pragma("temp_store", "MEMORY")
                .pragma("mmap_size", "268435456")
                .pragma("wal_autocheckpoint", "4000");

            let pool = SqlitePoolOptions::new()
                .max_connections(8)
                .connect_with(opts)
                .await?;

            if let Err(err) = sqlx::migrate!("./migrations").run(&pool).await {
                pool.close().await;
                return Err(err.into());
            }

            Ok::<sqlx::SqlitePool, sqlx::Error>(pool)
        };

        let p = match try_init().await {
            Ok(pool) => pool,
            Err(error)
                if super::app_service::is_sqlite_corruption_error(&error)
                    || super::app_service::database_is_corrupt(&db_path).await =>
            {
                log::error!(
                    "Database integrity check failed after initialization error: {error}. Attempting recovery..."
                );
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let backup_path =
                    super::app_service::unique_quarantine_backup_path(app_data_dir, timestamp);
                super::app_service::quarantine_database_files(&db_path, &backup_path).map_err(
                    |quarantine_err| {
                        AppError::Db(format!(
                            "Could not move corrupt database to {}: {quarantine_err}. Close other EMMM instances or antivirus locks and retry.",
                            backup_path.display()
                        ))
                    },
                )?;
                try_init().await.map_err(|retry_err| {
                    AppError::Db(format!(
                        "Database initialization failed even after quarantining corrupt files to {}: {retry_err}",
                        backup_path.display()
                    ))
                })?
            }
            Err(error) => {
                return Err(AppError::Db(format!(
                    "Database initialization failed at {}: {error}",
                    db_path.display()
                )));
            }
        };

        if let Err(e) =
            crate::modules::system::adapters::sqlite::utils::unicode_keys::ensure_unicode_keys(&p)
                .await
        {
            log::warn!("Unicode key backfill skipped: {e}");
        }
        Ok(p)
    })
}

#[cfg(desktop)]
pub fn init_pool(app_data_dir: &std::path::Path) -> sqlx::SqlitePool {
    try_init_pool(app_data_dir)
        .unwrap_or_else(|error| panic!("Database initialization failed: {error}"))
}

/// Marks browser downloads that were mid-flight when the process last exited as
/// `failed`. The import-batch recovery below owns resumable import state.
mod startup_reconcile;
pub use startup_reconcile::{run_deferred_staging_cleanup, run_startup_reconcile};

#[cfg(not(test))]
pub mod lifecycle;

#[cfg(test)]
mod tests {
    use super::init_pool;

    #[test]
    fn init_pool_creates_fresh_wal_database_and_applies_migrations() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = init_pool(dir.path());

        tauri::async_runtime::block_on(async {
            let journal_mode: (String,) = sqlx::query_as("PRAGMA journal_mode;")
                .fetch_one(&pool)
                .await
                .expect("journal_mode pragma");
            assert_eq!(journal_mode.0.to_lowercase(), "wal");

            let table_exists: Option<(String,)> = sqlx::query_as(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'mods'",
            )
            .fetch_optional(&pool)
            .await
            .expect("query sqlite_master");
            assert!(
                table_exists.is_some(),
                "migrations should create mods table"
            );

            pool.close().await;
        });
    }

    #[test]
    fn init_pool_applies_large_library_pragmas() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = init_pool(dir.path());

        tauri::async_runtime::block_on(async {
            let cache_size: (i64,) = sqlx::query_as("PRAGMA cache_size;")
                .fetch_one(&pool)
                .await
                .expect("cache_size pragma");
            assert_eq!(cache_size.0, -64000);

            let temp_store: (i64,) = sqlx::query_as("PRAGMA temp_store;")
                .fetch_one(&pool)
                .await
                .expect("temp_store pragma");
            assert_eq!(temp_store.0, 2);

            let busy_timeout: (i64,) = sqlx::query_as("PRAGMA busy_timeout;")
                .fetch_one(&pool)
                .await
                .expect("busy_timeout pragma");
            assert_eq!(busy_timeout.0, 5000);

            pool.close().await;
        });
    }

    #[test]
    fn init_pool_quarantines_corrupt_database_and_rebuilds_cleanly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("app.db");
        std::fs::write(&db_path, b"not a valid sqlite database payload").expect("seed corrupt db");

        let pool = init_pool(dir.path());

        tauri::async_runtime::block_on(async {
            let integrity: (String,) = sqlx::query_as("PRAGMA integrity_check;")
                .fetch_one(&pool)
                .await
                .expect("integrity_check");
            assert_eq!(integrity.0.to_lowercase(), "ok");

            pool.close().await;
        });

        let quarantined = std::fs::read_dir(dir.path())
            .expect("read_dir")
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("app_corrupt_")
            });
        assert!(
            quarantined,
            "corrupt database must be quarantined as app_corrupt_*.db"
        );
    }

    #[test]
    fn migration_files_use_lf_line_endings() {
        let migrations_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let entries = std::fs::read_dir(&migrations_dir).expect("read migrations dir");
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("sql") {
                continue;
            }
            let bytes = std::fs::read(&path).expect("read migration sql");
            assert!(
                !bytes.contains(&b'\r'),
                "migration {} contains CR/CRLF bytes, which breaks sqlx migration checksums across checkouts",
                path.display()
            );
        }
    }
}
