//! Workspace switch orchestration.
//! Moved out of `commands::app::workspace_cmds` so the command layer stays a
//! thin State-extraction wrapper over this service.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::modules::workspace::domain::workspace::{
    WorkspacePathRewrite, WorkspaceSwitchDuplicate, WorkspaceSwitchInput,
    WorkspaceSwitchResolution, WorkspaceSwitchResult, WorkspaceSwitchStatus,
    WorkspaceSwitchTargetKind,
};
use crate::shared::errors::AppError;

mod execution;
mod parent_enable;
#[cfg(test)]
use crate::modules::workspace::domain::workspace::WorkspaceRefreshScope;
#[cfg(test)]
use execution::default_switch_refresh_scopes;
use execution::{base_switch_result, build_switch_impact};
use parent_enable::{
    build_parent_enable_requirement, prepare_target_activation_batches, resolve_mod_target_path,
};

#[cfg(test)]
#[path = "../tests/prepared_switch_tests.rs"]
mod prepared_switch_tests;

/// Carry listing ownership across prefix renames without accepting a replacement at that path.
pub(crate) fn resolve_expected_switch_path(
    root: &Path,
    requested: &Path,
    expected_identity: Option<&str>,
) -> Result<PathBuf, AppError> {
    let Some(expected) = expected_identity else {
        return Ok(requested.to_path_buf());
    };
    if let Some(actual) = crate::platform::fs::file_utils::filesystem_identity(requested) {
        return if actual == expected {
            Ok(requested.to_path_buf())
        } else {
            Err(AppError::ExplorerSnapshotExpired)
        };
    }
    for enabled in [true, false] {
        if let Some(resolved) =
            crate::modules::library::api::mods::core_ops::resolve_existing_runtime_variant(
                root, requested, enabled,
            )
        {
            if crate::platform::fs::file_utils::filesystem_identity(&resolved).as_deref()
                == Some(expected)
            {
                return Ok(resolved);
            }
        }
    }
    Err(AppError::ExplorerSnapshotExpired)
}

#[derive(Debug, Clone)]
pub struct PreparedModSwitch {
    pub(super) target_path: String,
    pub(super) final_target_path: String,
    pub(super) changed_object_ids: Vec<String>,
    pub(super) duplicates: Vec<WorkspaceSwitchDuplicate>,
    pub(super) batches: Vec<crate::modules::library::api::mods::bulk::PreparedBulkToggle>,
    pub(super) logical_rewrites: Vec<WorkspacePathRewrite>,
}

#[derive(Debug, Clone)]
pub enum PreparedWorkspaceSwitch {
    Immediate(Box<WorkspaceSwitchResult>),
    Object(crate::modules::library::api::mods::object_switch::PreparedObjectSwitch),
    Objects(Vec<crate::modules::library::api::mods::object_switch::PreparedObjectSwitch>),
    Mod(PreparedModSwitch),
}

#[derive(Debug, Clone)]
pub struct WorkspaceMutationRename {
    pub sequence: u32,
    pub old_path: PathBuf,
    pub new_path: PathBuf,
    pub identity_path: PathBuf,
    pub expected_identity: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceMutationScope {
    pub renames: Vec<WorkspaceMutationRename>,
    pub changed_paths: Vec<String>,
    pub owning_roots: Vec<String>,
    pub touched_object_ids: Vec<String>,
}

impl WorkspaceMutationScope {
    pub fn has_trusted_identities(&self) -> bool {
        !self.renames.is_empty()
            && self
                .renames
                .iter()
                .all(|rename| rename.expected_identity.is_some())
    }

    pub fn validate_identities(&self) -> Result<(), AppError> {
        for rename in &self.renames {
            let Some(expected) = rename.expected_identity.as_deref() else {
                continue;
            };
            let actual = crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                &rename.identity_path,
            );
            if actual.as_deref() != Some(expected) {
                return Err(AppError::Io(format!(
                    "Folder changed while preparing the switch: {}",
                    rename.identity_path.display()
                )));
            }
        }
        Ok(())
    }
}

pub(super) struct ResolvedModTarget {
    pub(super) path: String,
    pub(super) mod_id: Option<String>,
    pub(super) changed_object_ids: Vec<String>,
}

/// Distinguishes a failed mutation whose compensation completed from a failed
/// compensation. Callers with durable journals may only close a rollback after
/// the latter has been ruled out.
#[derive(Debug)]
pub(crate) enum PreparedWorkspaceExecutionError {
    Apply(AppError),
    Compensation(AppError),
}

impl PreparedWorkspaceExecutionError {
    pub(crate) fn into_app_error(self) -> AppError {
        match self {
            Self::Apply(error) | Self::Compensation(error) => error,
        }
    }
}

impl From<AppError> for PreparedWorkspaceExecutionError {
    fn from(error: AppError) -> Self {
        Self::Apply(error)
    }
}

impl PreparedWorkspaceSwitch {
    pub(crate) fn set_mod_namespace_proof(
        &mut self,
        proof: std::sync::Arc<crate::platform::fs::file_utils::FilesystemNamespaceProof>,
    ) {
        if let Self::Mod(prepared) = self {
            for batch in &mut prepared.batches {
                batch.set_namespace_proof(std::sync::Arc::clone(&proof));
            }
        }
    }
    pub(crate) fn resolved_mod_path(&self) -> Option<&str> {
        match self {
            Self::Mod(prepared) => Some(&prepared.target_path),
            Self::Immediate(result) => result.primary_path.as_deref(),
            Self::Object(_) | Self::Objects(_) => None,
        }
    }
    pub fn journal_steps(&self) -> Vec<(u32, PathBuf, PathBuf)> {
        match self {
            Self::Immediate(_) => Vec::new(),
            Self::Object(prepared) => prepared.journal_steps(),
            Self::Objects(prepared) => {
                let mut sequence = 0_u32;
                prepared
                    .iter()
                    .filter_map(|object| {
                        let step = object.journal_step(sequence);
                        if step.is_some() {
                            sequence += 1;
                        }
                        step
                    })
                    .collect()
            }
            Self::Mod(prepared) => prepared
                .batches
                .iter()
                .flat_map(|batch| batch.planned_steps())
                .collect(),
        }
    }

    pub fn immediate_result(&self) -> Option<WorkspaceSwitchResult> {
        match self {
            Self::Immediate(result) => Some(result.as_ref().clone()),
            Self::Object(_) | Self::Objects(_) | Self::Mod(_) => None,
        }
    }

    pub fn mutation_scope(&self, mods_root: &Path) -> Result<WorkspaceMutationScope, AppError> {
        let steps = self.journal_steps();
        let mut prior_rewrites = Vec::<(PathBuf, PathBuf)>::new();
        let mut renames = Vec::with_capacity(steps.len());
        let mut changed_paths = Vec::with_capacity(steps.len() * 2);
        let mut owning_roots = BTreeSet::new();

        for (sequence, old_path, new_path) in steps {
            let physical_source = reverse_rebase_path(old_path.clone(), &prior_rewrites);
            let expected_identity = crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                &physical_source,
            )
            .ok_or_else(|| {
                AppError::Io(format!(
                    "Could not establish filesystem identity for {}",
                    physical_source.display()
                ))
            })?;
            for path in [&old_path, &new_path] {
                changed_paths.push(path.to_string_lossy().into_owned());
                if let Ok(relative) = path.strip_prefix(mods_root) {
                    if let Some(root) = relative.components().next() {
                        owning_roots.insert(root.as_os_str().to_string_lossy().into_owned());
                    }
                }
            }
            prior_rewrites.push((old_path.clone(), new_path.clone()));
            renames.push(WorkspaceMutationRename {
                sequence,
                old_path,
                new_path,
                identity_path: physical_source,
                expected_identity: Some(expected_identity),
            });
        }

        let touched_object_ids = match self {
            Self::Immediate(result) => result.changed_object_ids.clone(),
            Self::Object(prepared) => vec![prepared.object_id().to_string()],
            Self::Objects(prepared) => prepared
                .iter()
                .map(|object| object.object_id().to_string())
                .collect(),
            Self::Mod(prepared) => prepared.changed_object_ids.clone(),
        };
        Ok(WorkspaceMutationScope {
            renames,
            changed_paths,
            owning_roots: owning_roots.into_iter().collect(),
            touched_object_ids,
        })
    }

    pub async fn execute(
        &self,
        app: &tauri::AppHandle,
        watcher: &WatcherState,
    ) -> Result<WorkspaceSwitchResult, AppError> {
        self.execute_with_outcome(app, watcher)
            .await
            .map_err(PreparedWorkspaceExecutionError::into_app_error)
    }

    pub(crate) async fn execute_with_outcome(
        &self,
        app: &tauri::AppHandle,
        watcher: &WatcherState,
    ) -> Result<WorkspaceSwitchResult, PreparedWorkspaceExecutionError> {
        match self {
            Self::Immediate(result) => Ok(result.as_ref().clone()),
            Self::Object(prepared) => {
                let outcome = prepared.execute_with_retry(watcher).await?;
                let changed_folder_paths = if outcome.original_path == outcome.next_path {
                    vec![outcome.next_path.clone()]
                } else {
                    vec![outcome.original_path.clone(), outcome.next_path.clone()]
                };
                let status = if outcome.original_path == outcome.next_path {
                    WorkspaceSwitchStatus::Noop
                } else {
                    WorkspaceSwitchStatus::Applied
                };
                Ok(base_switch_result(
                    status,
                    Some(outcome.next_path.clone()),
                    changed_folder_paths.clone(),
                    vec![outcome.object_id.clone()],
                    build_switch_impact(
                        Some(&outcome.original_path),
                        Some(&outcome.next_path),
                        &changed_folder_paths,
                        std::slice::from_ref(&outcome.object_id),
                    ),
                ))
            }
            Self::Objects(prepared_objects) => {
                let mut applied = Vec::new();
                let mut outcomes = Vec::new();
                let mut budget = crate::platform::fs::retry::RetryBudget::default();
                let mut rollback_budget = crate::platform::fs::retry::RetryBudget::default();
                for prepared in prepared_objects {
                    match prepared.execute_with_budget(watcher, &mut budget).await {
                        Ok(outcome) => {
                            applied.push(prepared);
                            outcomes.push(outcome);
                        }
                        Err(error) => {
                            for completed in applied.into_iter().rev() {
                                if let Err(rollback_error) = completed
                                    .rollback_with_budget(watcher, &mut rollback_budget)
                                    .await
                                {
                                    return Err(PreparedWorkspaceExecutionError::Compensation(
                                        rollback_error,
                                    ));
                                }
                            }
                            return Err(PreparedWorkspaceExecutionError::Apply(error));
                        }
                    }
                }
                let mut rewrites = Vec::new();
                let mut changed_folder_paths = Vec::new();
                let mut seen_paths = HashSet::new();
                let mut changed_object_ids = Vec::with_capacity(outcomes.len());
                for outcome in outcomes {
                    if outcome.original_path != outcome.next_path {
                        changed_object_ids.push(outcome.object_id);
                        for path in [&outcome.original_path, &outcome.next_path] {
                            if seen_paths.insert(path.clone()) {
                                changed_folder_paths.push(path.clone());
                            }
                        }
                        rewrites.push(WorkspacePathRewrite {
                            old_path: outcome.original_path,
                            new_path: outcome.next_path,
                        });
                    }
                }
                let status = if rewrites.is_empty() {
                    WorkspaceSwitchStatus::Noop
                } else {
                    WorkspaceSwitchStatus::Applied
                };
                let mut impact =
                    build_switch_impact(None, None, &changed_folder_paths, &changed_object_ids);
                impact.rewrites = rewrites;
                Ok(base_switch_result(
                    status,
                    None,
                    changed_folder_paths,
                    changed_object_ids,
                    impact,
                ))
            }
            Self::Mod(prepared) => prepared.execute_batches(Some(app), watcher).await,
        }
    }

    pub async fn rollback(&self, watcher: &WatcherState) -> Result<(), AppError> {
        match self {
            Self::Immediate(_) => Ok(()),
            Self::Object(prepared) => prepared.rollback_with_retry(watcher).await,
            Self::Objects(prepared) => {
                let mut budget = crate::platform::fs::retry::RetryBudget::default();
                for object in prepared.iter().rev() {
                    object.rollback_with_budget(watcher, &mut budget).await?;
                }
                Ok(())
            }
            Self::Mod(prepared) => {
                for batch in prepared.batches.iter().rev() {
                    crate::modules::library::api::mods::bulk::rollback_prepared_bulk_toggle(
                        watcher,
                        batch,
                        &batch.planned_sequences(),
                    )
                    .await?;
                }
                Ok(())
            }
        }
    }
}

pub async fn prepare_object_batch_switch(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_ids: &[String],
    desired_enabled: bool,
) -> Result<PreparedWorkspaceSwitch, AppError> {
    let mut seen_ids = HashSet::new();
    let mut unique_ids = Vec::new();
    for object_id in object_ids {
        if !seen_ids.insert(object_id.clone()) {
            continue;
        }
        unique_ids.push(object_id.clone());
    }
    if unique_ids.is_empty() {
        return Err(AppError::Validation(
            "Object bulk switch requires at least one object".to_string(),
        ));
    }
    const MAX_OBJECT_BATCH_SIZE: usize = 10_000;
    if unique_ids.len() > MAX_OBJECT_BATCH_SIZE {
        return Err(AppError::Validation(format!(
            "Object bulk switch supports at most {MAX_OBJECT_BATCH_SIZE} objects"
        )));
    }
    let prepared = crate::modules::library::api::mods::object_switch::prepare_object_root_switches(
        pool,
        game_id,
        &unique_ids,
        desired_enabled,
    )
    .await?;
    let mut mutation_paths = prepared
        .iter()
        .filter_map(|object| object.journal_step(0).map(|(_, old_path, _)| old_path))
        .collect::<Vec<_>>();
    mutation_paths.sort();
    for (index, path) in mutation_paths.iter().enumerate() {
        if mutation_paths
            .iter()
            .skip(index + 1)
            .any(|candidate| candidate.starts_with(path) || path.starts_with(candidate))
        {
            return Err(AppError::Validation(
                "Object bulk switch cannot include overlapping object roots".to_string(),
            ));
        }
    }
    Ok(PreparedWorkspaceSwitch::Objects(prepared))
}

fn reverse_rebase_path(mut path: PathBuf, rewrites: &[(PathBuf, PathBuf)]) -> PathBuf {
    for (old_path, new_path) in rewrites.iter().rev() {
        if let Ok(suffix) = path.strip_prefix(new_path) {
            path = old_path.join(suffix);
        }
    }
    path
}

pub async fn prepare_switch(
    input: &WorkspaceSwitchInput,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
) -> Result<PreparedWorkspaceSwitch, AppError> {
    if matches!(input.target.kind, WorkspaceSwitchTargetKind::ObjectId) {
        return Ok(PreparedWorkspaceSwitch::Object(
            crate::modules::library::api::mods::object_switch::prepare_object_root_switch(
                pool,
                &input.game_id,
                &input.target.value,
                input.desired_enabled,
            )
            .await?,
        ));
    }

    if input.resolution == WorkspaceSwitchResolution::Normal
        && !input.enable_disabled_ancestors
        && input.parent_enable_confirmation.is_none()
    {
        if let Some(prepared) = prepare_normal_leaf_switch(input, config)? {
            return Ok(prepared);
        }
    }

    let resolved_target = resolve_mod_target_path(
        pool,
        &input.game_id,
        &input.target.value,
        input.desired_enabled,
    )
    .await?;
    let validated_target = crate::platform::fs::guard::validate_mod_target_path(
        config,
        &input.game_id,
        &resolved_target.path,
    )?;
    let configured_mods_root = config
        .mods_root_for(&input.game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let mods_root = crate::platform::fs::guard::validate_mods_root(
        config,
        &input.game_id,
        &configured_mods_root.to_string_lossy(),
    )?;
    let disabled_parents = if input.desired_enabled {
        crate::modules::workspace::application::scanner::conflict::disabled_ancestor_paths(
            validated_target.as_ref(),
            &mods_root,
        )
    } else {
        Vec::new()
    };
    if !disabled_parents.is_empty() {
        let requirement = build_parent_enable_requirement(
            pool,
            &input.game_id,
            &mods_root,
            validated_target.as_ref(),
            &disabled_parents,
        )
        .await?;
        let confirmation_matches = input.enable_disabled_ancestors
            && input.parent_enable_confirmation.as_deref()
                == Some(requirement.confirmation_token.as_str());
        if !confirmation_matches {
            return Ok(PreparedWorkspaceSwitch::Immediate(Box::new(
                WorkspaceSwitchResult {
                    status: WorkspaceSwitchStatus::RequiresParentEnable,
                    primary_path: None,
                    changed_folder_paths: Vec::new(),
                    changed_object_ids: resolved_target.changed_object_ids.clone(),
                    duplicates: Vec::new(),
                    parent_enable_requirement: Some(requirement),
                    impact: build_switch_impact(
                        None,
                        None,
                        &[],
                        &resolved_target.changed_object_ids,
                    ),
                    sync_warning: None,
                    runtime_sync_generation: None,
                    source_epoch: None,
                    disk_revision: None,
                },
            )));
        }
    }
    let mut disable_paths = Vec::new();
    if input.desired_enabled && input.resolution == WorkspaceSwitchResolution::EnableOnlyThis {
        let target_skin = match resolved_target.mod_id.as_deref() {
            Some(mod_id) => {
                crate::modules::library::api::sqlite::mods::get_mod_target_skin(
                    pool,
                    &input.game_id,
                    mod_id,
                )
                .await?
            }
            None => None,
        };
        for object_id in &resolved_target.changed_object_ids {
            let siblings = if input.enable_disabled_ancestors {
                crate::modules::library::api::sqlite::mods::get_object_mod_paths_for_skin(
                    pool,
                    &input.game_id,
                    object_id,
                    resolved_target.mod_id.as_deref(),
                    target_skin.as_deref(),
                )
                .await?
            } else {
                crate::modules::library::api::sqlite::mods::get_enabled_siblings_paths_for_skin(
                    pool,
                    object_id,
                    &input.game_id,
                    resolved_target.mod_id.as_deref(),
                    target_skin.as_deref(),
                )
                .await?
            };
            disable_paths.extend(siblings.into_iter().map(|path| mods_root.join(path)));
        }
    }

    let mut batches = Vec::new();
    let mut next_sequence = 0;
    if !disable_paths.is_empty() {
        let mut batch =
            crate::modules::library::api::mods::bulk::prepare_bulk_toggle(&disable_paths, false);
        next_sequence = batch.resequence(next_sequence);
        batches.push(batch);
    }
    let (parent_batches, mut target_batch, final_target_path, logical_rewrites) =
        prepare_target_activation_batches(
            validated_target.as_ref(),
            input.desired_enabled,
            &disabled_parents,
        )?;
    for mut batch in parent_batches {
        next_sequence = batch.resequence(next_sequence);
        batches.push(batch);
    }
    target_batch.resequence(next_sequence);
    batches.push(target_batch);
    Ok(PreparedWorkspaceSwitch::Mod(PreparedModSwitch {
        target_path: validated_target.to_string_lossy().into_owned(),
        final_target_path: final_target_path.to_string_lossy().into_owned(),
        changed_object_ids: resolved_target.changed_object_ids,
        duplicates: Vec::new(),
        batches,
        logical_rewrites,
    }))
}

fn prepare_normal_leaf_switch(
    input: &WorkspaceSwitchInput,
    config: &ConfigService,
) -> Result<Option<PreparedWorkspaceSwitch>, AppError> {
    let mods_root = config
        .mods_root_for(&input.game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let requested = Path::new(&input.target.value);
    let absolute = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        mods_root.join(requested)
    };
    let Some(physical_path) =
        crate::modules::library::api::mods::core_ops::resolve_existing_runtime_variant(
            &mods_root,
            &absolute,
            input.desired_enabled,
        )
    else {
        return Ok(None);
    };
    let validated = crate::platform::fs::guard::validate_mod_target_path(
        config,
        &input.game_id,
        &physical_path.to_string_lossy(),
    )?;
    let mods_root = crate::platform::fs::guard::validate_mods_root(
        config,
        &input.game_id,
        &mods_root.to_string_lossy(),
    )?;
    if input.desired_enabled
        && !crate::modules::workspace::application::scanner::conflict::disabled_ancestor_paths(
            validated.as_ref(),
            &mods_root,
        )
        .is_empty()
    {
        return Ok(None);
    }
    let path = validated.as_ref();
    let (_, mut target_batch, final_target_path, logical_rewrites) =
        prepare_target_activation_batches(path, input.desired_enabled, &[])?;
    target_batch.resequence(0);
    let physical_string = path.to_string_lossy().into_owned();
    let final_string = final_target_path.to_string_lossy().into_owned();
    if target_batch.planned_steps().is_empty() {
        let parent = path
            .parent()
            .ok_or_else(|| AppError::Io("Invalid mod path".to_string()))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(existing) =
            crate::modules::library::api::mods::core_ops::find_sibling_identity_collision(
                parent,
                &name,
                Some(path),
            )
        {
            let base = crate::modules::workspace::domain::normalizer::normalize_display_name(&name);
            return Err(
                crate::modules::library::api::mods::core_ops::rename_conflict_error(
                    path, &existing, &base,
                ),
            );
        }
        return Ok(Some(PreparedWorkspaceSwitch::Immediate(Box::new(
            WorkspaceSwitchResult {
                status: WorkspaceSwitchStatus::Noop,
                primary_path: Some(physical_string.clone()),
                changed_folder_paths: Vec::new(),
                changed_object_ids: Vec::new(),
                duplicates: Vec::new(),
                parent_enable_requirement: None,
                impact: build_switch_impact(
                    Some(&physical_string),
                    Some(&physical_string),
                    &[],
                    &[],
                ),
                sync_warning: None,
                runtime_sync_generation: None,
                source_epoch: None,
                disk_revision: None,
            },
        ))));
    }
    Ok(Some(PreparedWorkspaceSwitch::Mod(PreparedModSwitch {
        target_path: physical_string,
        final_target_path: final_string,
        changed_object_ids: Vec::new(),
        duplicates: Vec::new(),
        batches: vec![target_batch],
        logical_rewrites,
    })))
}

#[cfg(test)]
#[path = "../tests/switch_tests.rs"]
mod tests;

mod randomized;
pub use randomized::prepare_randomized_loadout_switch;
