use crate::modules::mutation::application::workspace_mutation::import_commit::{
    rollback_move_journal, MoveJournalEntry,
};
use crate::shared::errors::AppError;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};

#[derive(Debug, Default)]
pub struct ObjectDisableResult {
    pub disabled_objects: u32,
    pub warning: Option<String>,
}

pub async fn disable_object_roots(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_ids: &[String],
) -> Result<ObjectDisableResult, AppError> {
    if object_ids.is_empty() {
        return Ok(ObjectDisableResult::default());
    }
    let mods_root_raw = crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}'")))?;
    let mods_root = Path::new(&mods_root_raw).canonicalize()?;
    let mut plans = Vec::new();
    let mut seen_ids = BTreeSet::new();
    for object_id in object_ids {
        if !seen_ids.insert(object_id.as_str()) {
            return Err(AppError::Validation(
                "Object IDs to disable must be unique".to_string(),
            ));
        }
        let object =
            crate::modules::catalog::api::sqlite::object::get_game_object_by_id(pool, object_id)
                .await?
                .filter(|object| object.game_id == game_id)
                .ok_or_else(|| AppError::NotFound(format!("Object '{object_id}'")))?;
        let stored = PathBuf::from(&object.folder_path);
        let raw_path = if stored.is_absolute() {
            stored
        } else {
            mods_root.join(stored)
        };
        let source =
            crate::modules::library::api::mods::core_ops::resolve_existing_runtime_variant(
                &mods_root, &raw_path, false,
            )
            .unwrap_or(raw_path);
        let source = source.canonicalize().map_err(|error| {
            AppError::Validation(format!("Object folder is unavailable: {error}"))
        })?;
        validate_disable_object_source(&mods_root, &source)?;
        let name = source
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| AppError::Validation("Object folder name is invalid".to_string()))?;
        let target = source.with_file_name(
            crate::modules::library::api::mods::core_ops::standardize_prefix(name, false),
        );
        if source == target {
            continue;
        }
        if target.exists() {
            return Err(AppError::Validation(format!(
                "Cannot disable '{}': destination already exists",
                object.name
            )));
        }
        plans.push((object_id.clone(), source, target));
    }
    if plans.is_empty() {
        return Ok(ObjectDisableResult::default());
    }
    let source_proofs = plans
        .iter()
        .map(|(_, source, _)| {
            crate::platform::fs::file_utils::FilesystemIdentityProof::capture(source)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let namespace_proof = crate::platform::fs::file_utils::FilesystemNamespaceProof::capture(
        &mods_root,
        &plans
            .iter()
            .flat_map(|(_, source, target)| [source.clone(), target.clone()])
            .collect::<Vec<_>>(),
    )?;

    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight(
        app, pool, game_id,
    )
    .await?;
    let operation_lock = app
        .try_state::<crate::modules::mutation::coordinator::MutationCoordinator>()
        .ok_or_else(|| {
            AppError::Internal("MutationCoordinator state is unavailable".to_string())
        })?;
    let disk_state = app
        .try_state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
        .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
    let lease = disk_state
        .acquire_ready_mutation_lease(game_id, operation_lock.inner_lock())
        .await?;
    let watcher = app
        .try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>()
        .ok_or_else(|| AppError::Internal("WatcherState is unavailable".to_string()))?;
    let suppression = watcher.suppressor.suppress_paths(
        plans
            .iter()
            .flat_map(|(_, source, target)| [source.as_path(), target.as_path()]),
    );
    let mut journal = Vec::new();
    let mut retry_budget = crate::platform::fs::retry::RetryBudget::default();
    for ((_, source, target), source_proof) in plans.iter().zip(&source_proofs) {
        let outcome = retry_budget
            .run(|| {
                let source = source.clone();
                let target = target.clone();
                let source_proof = source_proof.clone();
                let namespace_proof = namespace_proof.clone();
                async move {
                    tokio::task::spawn_blocking(move || {
                        source_proof
                            .validate(&source)
                            .map_err(|error| std::io::Error::other(error.to_string()))?;
                        namespace_proof
                            .validate_paths(&[source.clone(), target.clone()])
                            .map_err(|error| std::io::Error::other(error.to_string()))?;
                        let parent = source.parent().ok_or_else(|| {
                            std::io::Error::other("Object folder has no parent directory")
                        })?;
                        let _pinned_parent =
                            crate::platform::fs::rename::PinnedDirectory::open(parent)
                                .map_err(|error| std::io::Error::other(error.to_string()))?;
                        let _pinned_source =
                            crate::platform::fs::rename::PinnedDirectory::open(&source)
                                .map_err(|error| std::io::Error::other(error.to_string()))?;
                        crate::platform::fs::rename::rename_no_replace(&source, &target)?;
                        Ok(source_proof)
                    })
                    .await
                    .map_err(crate::platform::fs::retry::blocking_error)?
                }
            })
            .await
            .map_err(|error| {
                crate::platform::fs::retry::map_file_error_with_identity(
                    source,
                    source_proof.identity(),
                    "disable object folder",
                    error,
                )
            });
        let target_proof = match outcome {
            Ok(proof) => proof,
            Err(error) => {
                let journal_owned = journal;
                let rollback =
                    tokio::task::spawn_blocking(move || rollback_move_journal(&journal_owned))
                        .await
                        .unwrap_or_else(|join_err| {
                            Err(AppError::Io(format!(
                                "Object rollback worker failed: {join_err}"
                            )))
                        });
                drop(suppression);
                let recovery =
                crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                    app, pool, game_id, &lease,
                )
                .await;
                drop(lease);
                if rollback.is_ok() && recovery.is_ok() {
                    return Err(error);
                }
                return Err(AppError::Io(format!(
                    "Could not disable object folder: {error}; rollback: {}; recovery reconcile: {}",
                    result_label(rollback),
                    result_label(recovery)
                )));
            }
        };
        journal.push(MoveJournalEntry::from_owned_move(
            source.clone(),
            target.clone(),
            source_proof,
            &target_proof,
        ));
    }
    drop(suppression);

    let changed_paths = plans
        .iter()
        .flat_map(|(_, source, target)| {
            [
                source.to_string_lossy().into_owned(),
                target.to_string_lossy().into_owned(),
            ]
        })
        .collect::<Vec<_>>();
    let hints = plans
        .iter()
        .map(|(object_id, source, target)| {
            crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint {
                old_path: source.to_string_lossy().into_owned(),
                new_path: target.to_string_lossy().into_owned(),
                target_object_id: object_id.clone(),
            }
        })
        .collect();
    let reconcile =
        crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            app,
            pool,
            game_id,
            changed_paths,
            hints,
            &lease,
        )
        .await;
    drop(lease);
    let warning = match reconcile {
        Ok(result) => {
            let applied = result.status.applied();
            let warning = (!applied)
                .then(|| format!("Disk reconcile requires attention: {:?}", result.status));
            let _ = app.emit("disk_reconcile:result", result);
            warning
        }
        Err(error) => Some(format!(
            "Object folders were disabled, but Disk Reconcile failed: {error}"
        )),
    };
    Ok(ObjectDisableResult {
        disabled_objects: plans.len() as u32,
        warning,
    })
}

fn validate_disable_object_source(mods_root: &Path, source: &Path) -> Result<(), AppError> {
    if source == mods_root || !source.starts_with(mods_root) {
        return Err(AppError::Security(format!(
            "Object folder escapes or equals the configured Mods root: {}",
            source.display()
        )));
    }
    Ok(())
}

fn result_label<T, E: std::fmt::Display>(result: Result<T, E>) -> String {
    match result {
        Ok(_) => "ok".to_string(),
        Err(error) => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_disable_object_source_rejects_mods_root_and_escapes() {
        let root = Path::new("E:/Games/Mods");
        assert!(matches!(
            validate_disable_object_source(root, root),
            Err(AppError::Security(_))
        ));
        assert!(matches!(
            validate_disable_object_source(root, Path::new("E:/Games/Other")),
            Err(AppError::Security(_))
        ));
        assert!(validate_disable_object_source(root, &root.join("Char")).is_ok());
    }
}
