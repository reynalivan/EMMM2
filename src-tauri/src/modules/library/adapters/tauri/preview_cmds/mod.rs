use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{ModFolderIdentityProof, ValidatedPath};
use crate::shared::errors::AppError;
use std::path::{Path, PathBuf};

mod gallery;
pub(crate) mod ini_editor;
mod media_tools;
mod preferences;
mod quick_meta;

pub use gallery::*;
pub use ini_editor::*;
pub use media_tools::*;
pub use preferences::*;
pub use quick_meta::*;

pub(crate) struct FolderMutationOutput<T> {
    pub value: T,
    pub echo_paths: Vec<PathBuf>,
}

pub(crate) use crate::shared::sync::join_blocking_io;

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_exempt_suppressed_folder_mutation<T, C, W>(
    app: &tauri::AppHandle,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    op_lock: &MutationCoordinator,
    watcher: &WatcherState,
    game_id: &str,
    mod_root: &ValidatedPath,
    exemption: MutationExemption,
    pre_lock_check: C,
    work: W,
) -> Result<T, AppError>
where
    T: Send + 'static,
    C: FnOnce() -> Result<(), AppError>,
    W: FnOnce(&Path) -> Result<FolderMutationOutput<T>, AppError> + Send + 'static,
{
    let folder_proof = ModFolderIdentityProof::capture(config, mod_root)?;
    let preflight_paths = [mod_root.to_string_lossy().to_string()];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        app,
        pool,
        game_id,
        Some(&preflight_paths),
    )
    .await?;
    let lock = op_lock.acquire_exempt(exemption).await?;
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(
        app, game_id,
    )?;
    folder_proof.validate(config)?;
    pre_lock_check()?;

    let session = config
        .mods_root_for(game_id)
        .and_then(|root| watcher.current_session_for_root(&root));
    let guard = watcher.suppressor.suppress_paths([mod_root.as_ref()]);
    let work_root = mod_root.as_ref().to_path_buf();
    let output = join_blocking_io(tokio::task::spawn_blocking(move || work(&work_root)).await)?;
    if let Some(session) = session.as_ref() {
        if !output.echo_paths.is_empty() {
            watcher
                .suppressor
                .commit_scoped_echoes(session, &output.echo_paths);
        }
    }
    drop(guard);
    drop(lock);
    Ok(output.value)
}
