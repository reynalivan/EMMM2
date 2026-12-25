//! Parent-enable requirement calculation, confirmation token hashing, and mod target lookup.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::modules::workspace::domain::workspace::{
    WorkspaceParentEnableImpact, WorkspaceParentEnableParent, WorkspaceParentEnableRequirement,
    WorkspacePathRewrite,
};
use crate::shared::errors::AppError;
use crate::shared::path_key::rebase_path;

use super::ResolvedModTarget;

fn has_disabled_component(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(component, std::path::Component::Normal(name) if crate::modules::workspace::domain::normalizer::is_disabled_folder(&name.to_string_lossy()))
    })
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| {
            crate::modules::workspace::domain::normalizer::normalize_display_name(
                &name.to_string_lossy(),
            )
            .into_owned()
        })
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn proposed_parent_activation_rewrites(
    target_path: &Path,
    disabled_parents: &[PathBuf],
) -> Vec<(PathBuf, PathBuf)> {
    let mut rewrites = Vec::with_capacity(disabled_parents.len() + 1);
    for parent_path in disabled_parents {
        let current_path = rebase_path(parent_path.clone(), &rewrites);
        let next_path = current_path.with_file_name(
            current_path
                .file_name()
                .map(|name| {
                    crate::modules::library::api::mods::core_ops::standardize_prefix(
                        &name.to_string_lossy(),
                        true,
                    )
                })
                .unwrap_or_default(),
        );
        rewrites.push((current_path, next_path));
    }

    let current_target = rebase_path(target_path.to_path_buf(), &rewrites);
    let next_target = current_target.with_file_name(
        current_target
            .file_name()
            .map(|name| {
                crate::modules::library::api::mods::core_ops::standardize_prefix(
                    &name.to_string_lossy(),
                    true,
                )
            })
            .unwrap_or_default(),
    );
    if current_target != next_target {
        rewrites.push((current_target, next_target));
    }
    rewrites
}

pub(super) async fn build_parent_enable_requirement(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_root: &Path,
    target_path: &Path,
    disabled_parents: &[PathBuf],
) -> Result<WorkspaceParentEnableRequirement, AppError> {
    let rewrites = proposed_parent_activation_rewrites(target_path, disabled_parents);
    let Some(outer_parent) = disabled_parents.first() else {
        return Err(AppError::Internal(
            "Parent-enable requirement must contain a disabled parent".to_string(),
        ));
    };
    let root_string = mods_root.to_string_lossy();
    let parent_key = crate::shared::path_key::folder_path_key(
        &outer_parent.to_string_lossy(),
        Some(&root_string),
    );
    let subtree = crate::modules::library::api::sqlite::mods::get_mods_for_folder_subtree(
        pool,
        game_id,
        &parent_key,
    )
    .await
    .map_err(|error| AppError::Db(format!("Could not load parent-enable impact: {error}")))?;

    let mut will_activate = Vec::new();
    let mut stay_disabled = Vec::new();
    for entry in subtree {
        let current_path = mods_root.join(&entry.folder_path);
        let next_path = rebase_path(current_path.clone(), &rewrites);
        if current_path == next_path {
            continue;
        }
        let impact = WorkspaceParentEnableImpact {
            path: next_path.to_string_lossy().into_owned(),
            name: entry.actual_name,
        };
        if has_disabled_component(&next_path) {
            stay_disabled.push(impact);
        } else {
            will_activate.push(impact);
        }
    }

    let parents = disabled_parents
        .iter()
        .map(|path| WorkspaceParentEnableParent {
            path: path.to_string_lossy().into_owned(),
            name: display_name(path),
        })
        .collect::<Vec<_>>();
    let confirmation_token = parent_enable_confirmation_token(
        game_id,
        mods_root,
        target_path,
        disabled_parents,
        &will_activate,
        &stay_disabled,
    )?;
    Ok(WorkspaceParentEnableRequirement {
        confirmation_token,
        requested_target: WorkspaceParentEnableImpact {
            path: target_path.to_string_lossy().into_owned(),
            name: display_name(target_path),
        },
        parents,
        will_activate,
        stay_disabled,
    })
}

fn parent_enable_confirmation_token(
    game_id: &str,
    mods_root: &Path,
    target_path: &Path,
    disabled_parents: &[PathBuf],
    will_activate: &[WorkspaceParentEnableImpact],
    stay_disabled: &[WorkspaceParentEnableImpact],
) -> Result<String, AppError> {
    let outer_parent = disabled_parents.first().ok_or_else(|| {
        AppError::Internal("Parent-enable confirmation requires a disabled parent".to_string())
    })?;
    let mut pending = vec![outer_parent.clone()];
    let mut directories = Vec::new();
    while let Some(directory) = pending.pop() {
        let relative = directory.strip_prefix(mods_root).map_err(|_| {
            AppError::Validation(format!(
                "Parent-enable directory is outside the Mods root: {}",
                directory.display()
            ))
        })?;
        let identity = crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(&directory)
            .ok_or_else(|| {
                AppError::Io(format!(
                    "Could not establish filesystem identity for {}",
                    directory.display()
                ))
            })?;
        directories.push((
            crate::shared::path_key::canonical_path_key_for_path(relative),
            identity,
        ));
        let entries = std::fs::read_dir(&directory).map_err(|error| {
            AppError::Io(format!(
                "Could not inspect parent-enable subtree '{}': {error}",
                directory.display()
            ))
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| AppError::Io(error.to_string()))?;
            if entry
                .file_type()
                .map_err(|error| AppError::Io(error.to_string()))?
                .is_dir()
            {
                pending.push(entry.path());
            }
        }
    }
    directories.sort();

    let mut hasher = Sha256::new();
    for value in [game_id, &target_path.to_string_lossy()] {
        hash_confirmation_component(&mut hasher, value.as_bytes());
    }
    for parent in disabled_parents {
        hash_confirmation_component(&mut hasher, parent.to_string_lossy().as_bytes());
    }
    for (path, identity) in directories {
        hash_confirmation_component(&mut hasher, path.as_bytes());
        hash_confirmation_component(&mut hasher, identity.as_bytes());
    }
    for impact in will_activate {
        hash_confirmation_component(&mut hasher, b"active");
        hash_confirmation_component(&mut hasher, impact.path.as_bytes());
    }
    for impact in stay_disabled {
        hash_confirmation_component(&mut hasher, b"disabled");
        hash_confirmation_component(&mut hasher, impact.path.as_bytes());
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn hash_confirmation_component(hasher: &mut Sha256, value: &[u8]) {
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value);
}

pub(super) fn prepare_target_activation_batches(
    target_path: &Path,
    desired_enabled: bool,
    disabled_parents: &[PathBuf],
) -> Result<
    (
        Vec<crate::modules::library::api::mods::bulk::PreparedBulkToggle>,
        crate::modules::library::api::mods::bulk::PreparedBulkToggle,
        PathBuf,
        Vec<WorkspacePathRewrite>,
    ),
    AppError,
> {
    let mut parent_batches = Vec::with_capacity(disabled_parents.len());
    let mut parent_rewrites = Vec::with_capacity(disabled_parents.len());
    for parent_path in disabled_parents {
        let mut parent_batch = crate::modules::library::api::mods::bulk::prepare_bulk_toggle(
            std::slice::from_ref(parent_path),
            true,
        );
        parent_batch.rebase_paths(&parent_rewrites);
        let Some((old_path, new_path)) = parent_batch.single_planned_step()? else {
            return Err(AppError::Internal(format!(
                "Disabled parent unexpectedly had no activation step: {}",
                parent_path.display()
            )));
        };
        parent_rewrites.push((old_path, new_path));
        parent_batches.push(parent_batch);
    }

    let target_path_buf = target_path.to_path_buf();
    let mut target_batch = crate::modules::library::api::mods::bulk::prepare_bulk_toggle(
        std::slice::from_ref(&target_path_buf),
        desired_enabled,
    );
    target_batch.rebase_paths(&parent_rewrites);
    let final_target_path = target_batch
        .single_planned_step()?
        .map(|(_, new_path)| new_path)
        .unwrap_or_else(|| rebase_path(target_path.to_path_buf(), &parent_rewrites));
    let logical_rewrites = if target_path != final_target_path {
        vec![WorkspacePathRewrite {
            old_path: target_path.to_string_lossy().into_owned(),
            new_path: final_target_path.to_string_lossy().into_owned(),
        }]
    } else {
        Vec::new()
    };

    Ok((
        parent_batches,
        target_batch,
        final_target_path,
        logical_rewrites,
    ))
}

/// Prepares one all-or-nothing randomizer loadout. Every selected target is
/// enabled while all currently effective siblings of its Object are disabled
/// first. A disabled Object ancestor is the actual activation target, because
/// renaming only its already-enabled child would otherwise be a no-op.
pub(super) async fn resolve_mod_target_path(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    target_value: &str,
    desired_enabled: bool,
) -> Result<ResolvedModTarget, AppError> {
    let mods_path = crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Game not found".to_string()))?;
    let mods_root = Path::new(&mods_path);
    let target_path = Path::new(target_value);
    let absolute_target = if target_path.is_absolute() {
        target_path.to_path_buf()
    } else {
        mods_root.join(target_path)
    };
    let resolved_target =
        crate::modules::library::api::mods::core_ops::resolve_existing_runtime_variant(
            mods_root,
            &absolute_target,
            desired_enabled,
        )
        .unwrap_or(absolute_target);
    let relative_path = resolved_target
        .strip_prefix(mods_root)
        .ok()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| target_value.to_string());

    let mut mod_id = None;
    let mut changed_object_ids = Vec::new();
    if let Some((id, Some(object_id), _)) =
        crate::modules::library::api::sqlite::mods::get_mod_id_and_status_by_path(
            pool,
            &relative_path,
            game_id,
        )
        .await?
    {
        mod_id = Some(id);
        changed_object_ids.push(object_id);
    }

    Ok(ResolvedModTarget {
        path: resolved_target.to_string_lossy().to_string(),
        mod_id,
        changed_object_ids,
    })
}
