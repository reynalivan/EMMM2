use std::time::{Duration, Instant};
use tauri::{Manager, State};

use crate::modules::library::api::{
    bulk_delete_mods_from_snapshot, bulk_pin_mods_from_snapshot, bulk_set_mod_safety_from_snapshot,
    bulk_toggle_favorite_from_snapshot, bulk_toggle_mods_from_snapshot,
    bulk_update_info_from_snapshot, move_mods_to_object_from_snapshot, BulkCancelState,
    MoveModsToObjectInput,
};
use crate::modules::mutation::api::StepSettlement;
use crate::modules::mutation::coordinator::{IntentTarget, MutationCoordinator};
use crate::modules::reconciliation::api::{
    ensure_projection_epoch, projection_source_epoch, queue_toggle_projection,
};
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::modules::workspace::application::workspace::switch::PreparedWorkspaceExecutionError;
use crate::modules::workspace::domain::workspace::{
    WorkspaceExplorerBulkAction, WorkspaceExplorerBulkInput, WorkspaceExplorerPage,
    WorkspaceExplorerPageInput, WorkspacePreviewInput, WorkspacePreviewResult,
    WorkspaceStructureInput, WorkspaceStructureViewModel, WorkspaceSwitchInput,
    WorkspaceSwitchResult,
};
use crate::shared::errors::AppError;

const SLOW_WORKSPACE_SWITCH_THRESHOLD: Duration = Duration::from_millis(500);
const MAX_OBJECT_SWITCH_TARGETS: usize = 10_000;

struct ObjectSwitchOwnership {
    mods_root: std::path::PathBuf,
    root_proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
    roots: std::collections::HashMap<
        String,
        (
            std::path::PathBuf,
            crate::platform::fs::file_utils::FilesystemIdentityProof,
        ),
    >,
}

impl ObjectSwitchOwnership {
    fn validate_request(
        &self,
        request: &WorkspaceSwitchRequest,
        config: &ConfigService,
    ) -> Result<(), AppError> {
        self.root_proof.validate(&self.mods_root)?;
        let configured_root = config
            .mods_root_for(request.game_id())
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
        self.root_proof.validate(&configured_root)?;
        for id in request.object_ids().unwrap_or_default() {
            let (path, proof) = self
                .roots
                .get(&id)
                .ok_or(AppError::ExplorerSnapshotExpired)?;
            crate::modules::workspace::application::workspace::switch::resolve_expected_switch_path(
                &self.mods_root, path, Some(proof.identity()),
            )?;
        }
        Ok(())
    }

    fn validate_prepared(
        &self,
        prepared: &crate::modules::workspace::application::workspace::switch::PreparedWorkspaceSwitch,
    ) -> Result<(), AppError> {
        use crate::modules::workspace::application::workspace::switch::PreparedWorkspaceSwitch;
        let validate_object =
            |object: &crate::modules::library::api::mods::object_switch::PreparedObjectSwitch| {
                let (_, proof) = self
                    .roots
                    .get(object.object_id())
                    .ok_or(AppError::ExplorerSnapshotExpired)?;
                proof.validate(object.current_path())
            };
        match prepared {
            PreparedWorkspaceSwitch::Object(object) => validate_object(object),
            PreparedWorkspaceSwitch::Objects(objects) => {
                objects.iter().try_for_each(validate_object)
            }
            _ => Err(AppError::Internal(
                "Object admission produced a non-object switch plan".into(),
            )),
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn get_workspace_structure(
    app: tauri::AppHandle,
    input: WorkspaceStructureInput,
    pool: State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
) -> Result<WorkspaceStructureViewModel, AppError> {
    let game_id = input.filter.game_id.clone();
    let recovery_readiness = crate::modules::reconciliation::application::disk_reconcile::emit::start_initial_disk_recovery(
        &app,
        pool.inner(),
        disk_reconcile_state.inner(),
        &game_id,
    );

    let mut workspace = crate::modules::workspace::application::workspace::get_workspace_structure_with_listing_mode(
        pool.inner(),
        input,
        matches!(
            recovery_readiness,
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness::Syncing { .. }
                | crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness::Unstarted { .. }
        ),
    )
    .await?;
    workspace.runtime.recovery_status = workspace_recovery_status(
        recovery_readiness,
        disk_reconcile_state
            .ensure_core_recovery_allows_preflight(&game_id)
            .is_ok(),
    );
    Ok(workspace)
}

#[tauri::command]
#[specta::specta]
pub async fn get_workspace_explorer_page(
    input: WorkspaceExplorerPageInput,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<WorkspaceExplorerPage, AppError> {
    let mods_path = crate::modules::workspace::application::workspace::load_game_mods_path(
        pool.inner(),
        &input.query.game_id,
    )
    .await?;
    crate::modules::workspace::application::explorer::listing::list_workspace_explorer_page(
        pool.inner(),
        mods_path,
        input,
    )
    .await
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn execute_workspace_explorer_bulk(
    app: tauri::AppHandle,
    input: WorkspaceExplorerBulkInput,
    intent_revision: Option<u64>,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    cancel_state: State<'_, BulkCancelState>,
) -> Result<crate::modules::library::application::mods::bulk::BulkResult, AppError> {
    let game_id = input.selection.query.game_id.clone();
    let mods_path = crate::modules::workspace::application::workspace::load_game_mods_path(
        pool.inner(),
        &game_id,
    )
    .await?;
    let resolved = crate::modules::workspace::application::explorer::listing::resolve_workspace_explorer_selection(
        mods_path,
        input.selection,
    )
    .await?;
    if !matches!(input.action, WorkspaceExplorerBulkAction::Toggle { .. }) {
        let expected_identities = resolved.expected_identities.clone();
        tokio::task::spawn_blocking(move || {
            crate::modules::workspace::application::explorer::listing::validate_workspace_explorer_selection_identities(
                &expected_identities,
            )
        })
        .await
        .map_err(|error| AppError::Io(error.to_string()))??;
    }
    let paths = resolved.paths;
    let expected_identities = resolved.expected_identities;

    match input.action {
        WorkspaceExplorerBulkAction::Toggle {
            enable,
            operation_id,
        } => {
            bulk_toggle_mods_from_snapshot(
                app,
                config,
                pool,
                watcher,
                disk_reconcile,
                op_lock,
                game_id,
                paths,
                enable,
                operation_id,
                expected_identities,
                intent_revision,
            )
            .await
        }
        WorkspaceExplorerBulkAction::Delete { operation_id } => {
            bulk_delete_mods_from_snapshot(
                app,
                config,
                pool,
                watcher,
                disk_reconcile,
                op_lock,
                cancel_state,
                game_id,
                paths,
                operation_id,
                expected_identities,
            )
            .await
        }
        WorkspaceExplorerBulkAction::UpdateInfo { update } => {
            bulk_update_info_from_snapshot(
                app,
                config,
                pool,
                watcher,
                disk_reconcile,
                op_lock,
                game_id,
                paths,
                update,
                expected_identities,
            )
            .await
        }
        WorkspaceExplorerBulkAction::SetSafety { safe } => {
            bulk_set_mod_safety_from_snapshot(
                app,
                config,
                pool,
                watcher,
                disk_reconcile,
                op_lock,
                game_id,
                paths,
                safe,
                expected_identities,
            )
            .await
        }
        WorkspaceExplorerBulkAction::SetFavorite { favorite } => {
            bulk_toggle_favorite_from_snapshot(
                app,
                config,
                pool,
                watcher,
                disk_reconcile,
                op_lock,
                game_id,
                paths,
                favorite,
                expected_identities,
            )
            .await
        }
        WorkspaceExplorerBulkAction::SetPin { pin } => {
            bulk_pin_mods_from_snapshot(
                app,
                config,
                pool,
                watcher,
                disk_reconcile,
                op_lock,
                game_id,
                paths,
                pin,
                expected_identities,
            )
            .await
        }
        WorkspaceExplorerBulkAction::MoveToObject {
            target_object_id,
            target_subpath,
            status,
        } => {
            move_mods_to_object_from_snapshot(
                app,
                config,
                pool,
                op_lock,
                disk_reconcile,
                watcher,
                MoveModsToObjectInput {
                    game_id,
                    folder_paths: paths,
                    target_object_id,
                    target_subpath,
                    status,
                },
                expected_identities,
            )
            .await
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn get_workspace_preview(
    input: WorkspacePreviewInput,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<WorkspacePreviewResult, AppError> {
    crate::modules::workspace::application::workspace::get_workspace_preview(pool.inner(), input)
        .await
}

fn workspace_recovery_status(
    readiness: crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness,
    has_applied_core: bool,
) -> crate::modules::workspace::domain::workspace::WorkspaceRecoveryStatus {
    use crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness;
    use crate::modules::workspace::domain::workspace::WorkspaceRecoveryStatus;

    match readiness {
        InitialRecoveryReadiness::Ready { .. } => WorkspaceRecoveryStatus::Ready,
        InitialRecoveryReadiness::Failed { .. } if has_applied_core => {
            WorkspaceRecoveryStatus::Ready
        }
        InitialRecoveryReadiness::Failed { .. } => WorkspaceRecoveryStatus::Failed,
        InitialRecoveryReadiness::Unstarted { .. } | InitialRecoveryReadiness::Syncing { .. } => {
            WorkspaceRecoveryStatus::Syncing
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn execute_workspace_switch(
    app: tauri::AppHandle,
    input: WorkspaceSwitchInput,
    intent_revision: Option<u64>,
    recovery_id: Option<String>,
) -> Result<WorkspaceSwitchResult, AppError> {
    execute_workspace_switch_request(
        app,
        WorkspaceSwitchRequest::Single(input),
        intent_revision,
        recovery_id,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn execute_workspace_object_bulk_switch(
    app: tauri::AppHandle,
    game_id: String,
    object_ids: Vec<String>,
    desired_enabled: bool,
    intent_revision: Option<u64>,
    recovery_id: Option<String>,
) -> Result<WorkspaceSwitchResult, AppError> {
    execute_workspace_switch_request(
        app,
        WorkspaceSwitchRequest::ObjectBatch {
            game_id,
            object_ids,
            desired_enabled,
        },
        intent_revision,
        recovery_id,
    )
    .await
}

#[derive(Clone)]
enum WorkspaceSwitchRequest {
    Single(WorkspaceSwitchInput),
    ObjectBatch {
        game_id: String,
        object_ids: Vec<String>,
        desired_enabled: bool,
    },
}

impl WorkspaceSwitchRequest {
    fn object_ids(&self) -> Option<Vec<String>> {
        match self {
            Self::Single(input) if input.target.kind == crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ObjectId => Some(vec![input.target.value.clone()]),
            Self::ObjectBatch { object_ids, .. } => Some(object_ids.clone()),
            _ => None,
        }
    }

    async fn capture_object_ownership(
        &self,
        config: &ConfigService,
        pool: &sqlx::SqlitePool,
    ) -> Result<Option<ObjectSwitchOwnership>, AppError> {
        let Some(mut object_ids) = self.object_ids() else {
            return Ok(None);
        };
        let mut seen = std::collections::HashSet::new();
        object_ids.retain(|id| seen.insert(id.clone()));
        if object_ids.is_empty() || object_ids.len() > MAX_OBJECT_SWITCH_TARGETS {
            return Err(AppError::Validation(format!(
                "Object switch requires 1 to {MAX_OBJECT_SWITCH_TARGETS} targets"
            )));
        }
        let mods_root = config
            .mods_root_for(self.game_id())
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
        let root_proof =
            crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&mods_root)?;
        let resolved =
            crate::modules::library::api::mods::object_switch::resolve_object_root_paths(
                pool,
                self.game_id(),
                &object_ids,
            )
            .await?;
        if let Some((_, database_root, _)) = resolved.first() {
            root_proof.validate(std::path::Path::new(database_root))?;
        }
        let expected_single_identity = if let Self::Single(input) = self {
            input.target.expected_identity.clone()
        } else {
            None
        };
        let roots = tokio::task::spawn_blocking(move || -> Result<_, AppError> {
            use rayon::prelude::*;
            let entries: Vec<(
                String,
                std::path::PathBuf,
                crate::platform::fs::file_utils::FilesystemIdentityProof,
            )> = resolved
                .into_par_iter()
                .map(|(object, _, path)| {
                    let path_buf = std::path::PathBuf::from(path);
                    let proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(
                        &path_buf,
                    )?;
                    if expected_single_identity
                        .as_deref()
                        .is_some_and(|expected| expected != proof.identity())
                    {
                        return Err(AppError::ExplorerSnapshotExpired);
                    }
                    Ok((object.id, path_buf, proof))
                })
                .collect::<Result<Vec<_>, AppError>>()?;
            let mut map = std::collections::HashMap::with_capacity(entries.len());
            for (id, path_buf, proof) in entries {
                map.insert(id, (path_buf, proof));
            }
            Ok(map)
        })
        .await
        .map_err(|error| AppError::Io(error.to_string()))??;
        let ownership = ObjectSwitchOwnership {
            mods_root,
            root_proof,
            roots,
        };
        ownership.validate_request(self, config)?;
        Ok(Some(ownership))
    }
    fn retain_current_objects(
        &mut self,
        admission: &crate::modules::mutation::coordinator::IntentAdmission,
    ) -> bool {
        if let Self::ObjectBatch {
            game_id,
            object_ids,
            ..
        } = self
        {
            let before = object_ids.len();
            object_ids.retain(|id| admission.is_current_object(game_id, id));
            return before != object_ids.len();
        }
        false
    }
    fn validate_admitted_target(
        &self,
        admission: &crate::modules::mutation::coordinator::IntentAdmission,
        prepared: &crate::modules::workspace::application::workspace::switch::PreparedWorkspaceSwitch,
    ) -> Result<(), AppError> {
        if let Self::Single(input) = self {
            if input.target.kind
                == crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ObjectId
            {
                if let crate::modules::workspace::application::workspace::switch::PreparedWorkspaceSwitch::Object(object) = prepared {
                    if input.target.expected_identity.as_deref().is_some_and(|expected| crate::platform::fs::file_utils::filesystem_identity(object.current_path()).as_deref() != Some(expected)) {
                        return Err(AppError::ExplorerSnapshotExpired);
                    }
                }
            }
            if input.target.kind
                == crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ModPath
            {
                if let Some(resolved) = prepared.resolved_mod_path() {
                    if input
                        .target
                        .expected_identity
                        .as_deref()
                        .is_some_and(|expected| {
                            crate::platform::fs::file_utils::filesystem_identity(
                                std::path::Path::new(resolved),
                            )
                            .as_deref()
                                != Some(expected)
                        })
                    {
                        return Err(AppError::ExplorerSnapshotExpired);
                    }
                    admission.validate_resolved_path(
                        std::path::Path::new(&input.target.value),
                        std::path::Path::new(resolved),
                    )?;
                }
            }
        }
        Ok(())
    }
    fn intent_targets(&self) -> Vec<IntentTarget> {
        match self {
            Self::Single(input) => match input.target.kind {
                crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ModPath => {
                    vec![IntentTarget::ModPath(input.target.value.clone())]
                }
                crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ObjectId => {
                    vec![IntentTarget::ObjectId(input.target.value.clone())]
                }
            },
            Self::ObjectBatch { object_ids, .. } => object_ids
                .iter()
                .cloned()
                .map(IntentTarget::ObjectId)
                .collect(),
        }
    }

    fn is_direct_prefix_toggle(&self) -> bool {
        matches!(self, Self::Single(input)
            if input.target.kind == crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ModPath
                && input.resolution == crate::modules::workspace::domain::workspace::WorkspaceSwitchResolution::Normal
                && !input.enable_disabled_ancestors
                && input.parent_enable_confirmation.is_none())
    }

    fn game_id(&self) -> &str {
        match self {
            Self::Single(input) => &input.game_id,
            Self::ObjectBatch { game_id, .. } => game_id,
        }
    }

    async fn prepare(
        &self,
        config: &ConfigService,
        pool: &sqlx::SqlitePool,
    ) -> Result<
        crate::modules::workspace::application::workspace::switch::PreparedWorkspaceSwitch,
        AppError,
    > {
        match self {
            Self::Single(input) => {
                crate::modules::workspace::application::workspace::switch::prepare_switch(
                    input, config, pool,
                )
                .await
            }
            Self::ObjectBatch {
                game_id,
                object_ids,
                desired_enabled,
            } => {
                crate::modules::workspace::application::workspace::switch::prepare_object_batch_switch(
                    pool,
                    game_id,
                    object_ids,
                    *desired_enabled,
                )
                .await
            }
        }
    }
}

async fn execute_workspace_switch_request(
    app: tauri::AppHandle,
    mut request: WorkspaceSwitchRequest,
    intent_revision: Option<u64>,
    recovery_id: Option<String>,
) -> Result<WorkspaceSwitchResult, AppError> {
    let command_started_at = Instant::now();
    let source_epoch = projection_source_epoch(&app.state::<ConfigService>(), request.game_id())?;
    let object_ownership = request
        .capture_object_ownership(
            &app.state::<ConfigService>(),
            &app.state::<sqlx::SqlitePool>(),
        )
        .await?;
    loop {
        let result = execute_workspace_switch_request_once(
            app.clone(),
            request.clone(),
            intent_revision,
            &source_epoch,
            object_ownership.as_ref(),
            command_started_at,
            recovery_id.as_deref(),
        )
        .await?;
        if result.status
            != crate::modules::workspace::domain::workspace::WorkspaceSwitchStatus::Noop
        {
            return Ok(result);
        }
        let WorkspaceSwitchRequest::ObjectBatch { game_id, .. } = &request else {
            return Ok(result);
        };
        ensure_projection_epoch(&app.state::<ConfigService>(), game_id, &source_epoch)?;
        let admission = app.state::<MutationCoordinator>().admit_intents_in_epoch(
            game_id,
            Some(&source_epoch),
            intent_revision,
            request.intent_targets(),
        );
        if !request.retain_current_objects(&admission) {
            return Ok(result);
        }
        if matches!(&request, WorkspaceSwitchRequest::ObjectBatch { object_ids, .. } if object_ids.is_empty())
        {
            return Ok(result);
        }
        // Only rebuild a not-started plan. A disk-committed batch never returns
        // this superseded outcome and must finish before its successors.
    }
}

#[tauri::command]
#[specta::specta]
pub async fn admit_workspace_switch_intent(
    game_id: String,
    targets: Vec<crate::modules::workspace::domain::workspace::WorkspaceSwitchTarget>,
    intent_revision: u64,
    config: State<'_, ConfigService>,
    coordinator: State<'_, MutationCoordinator>,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<bool, AppError> {
    let source_epoch = projection_source_epoch(config.inner(), &game_id)?;
    let root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    if targets.is_empty() || targets.len() > 10_000 {
        return Err(AppError::Validation(
            "Switch admission requires 1 to 10000 targets".to_string(),
        ));
    }
    if targets
        .iter()
        .any(|target| target.value.is_empty() || target.value.len() > 32_768)
    {
        return Err(AppError::Validation("Invalid switch target".to_string()));
    }
    let expected_objects = targets.iter().filter_map(|target| {
        (target.kind == crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ObjectId)
            .then_some(target).and_then(|target| target.expected_identity.as_deref().map(|identity| (&target.value, identity)))
    }).collect::<Vec<_>>();
    if !expected_objects.is_empty() {
        let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
        let ids = expected_objects
            .iter()
            .map(|(id, _)| (*id).clone())
            .collect::<Vec<_>>();
        let resolved =
            crate::modules::library::api::mods::object_switch::resolve_object_root_paths(
                pool.inner(),
                &game_id,
                &ids,
            )
            .await?;
        if let Some((_, database_root, _)) = resolved.first() {
            root_proof.validate(std::path::Path::new(database_root))?;
        }
        let actual = resolved
            .into_iter()
            .map(|(object, _, path)| {
                (
                    object.id,
                    crate::platform::fs::file_utils::filesystem_identity(std::path::Path::new(
                        &path,
                    )),
                )
            })
            .collect::<std::collections::HashMap<_, _>>();
        if expected_objects
            .iter()
            .any(|(id, expected)| actual.get(*id).and_then(Option::as_deref) != Some(*expected))
        {
            return Err(AppError::ExplorerSnapshotExpired);
        }
        root_proof.validate(&root)?;
        ensure_projection_epoch(config.inner(), &game_id, &source_epoch)?;
    }
    let targets = targets.into_iter().map(|target| -> Result<IntentTarget, AppError> { Ok(match target.kind {
        crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ModPath => {
            let path = crate::modules::workspace::application::workspace::switch::resolve_expected_switch_path(
                &root, &root.join(target.value), target.expected_identity.as_deref(),
            )?;
            IntentTarget::ModPath(path.to_string_lossy().into_owned())
        }
        crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ObjectId => {
            IntentTarget::ObjectId(target.value)
        }
    }) }).collect::<Result<Vec<_>, AppError>>()?;
    Ok(coordinator
        .admit_intents_in_epoch(
            &game_id,
            Some(&source_epoch),
            Some(intent_revision),
            targets,
        )
        .is_current())
}

fn same_mutation_paths(left: &[String], right: &[String]) -> bool {
    let normalized = |paths: &[String]| {
        paths
            .iter()
            .map(|path| {
                crate::shared::path_key::exact_location_key_for_path(std::path::Path::new(path))
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    normalized(left) == normalized(right)
}

mod switch_exec;
use switch_exec::execute_workspace_switch_request_once;
#[cfg(test)]
use switch_exec::{
    direct_prefix_storage_fast_path, trusted_toggle_scope, verify_switch_storage_outcome,
};

#[cfg(test)]
mod tests;
