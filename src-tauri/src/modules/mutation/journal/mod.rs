mod persistence;
mod types;

#[cfg(test)]
pub(crate) use types::JournalPersistenceMetrics;
pub use types::{
    DatabaseProjectionStatus, MutationStepKind, Operation, OperationPlan, OperationStatus,
    OperationStep, PlannedStep, StepSettlement, StepStatus, COLLECTION_APPLY_OPERATION_KIND,
    FOLDER_CREATE_OPERATION_KIND, FOLDER_CREATE_STAGE_PREFIX,
    LEGACY_COLLECTION_APPLY_OPERATION_KIND,
};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use uuid::Uuid;

use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;
use persistence::{
    active_state_path, journal_active_state_root, load_active_states, load_journal, next_revision,
    persist_snapshot, serialize_active_state, serialize_snapshot,
};
use types::{refresh_application_status, require_status, validate_plan, JournalState};

pub struct OperationJournal {
    path: Option<PathBuf>,
    active_state_root: Option<PathBuf>,
    max_history: usize,
    state: Mutex<JournalState>,
    #[cfg(test)]
    persistence_metrics: Mutex<JournalPersistenceMetrics>,
}

impl OperationJournal {
    pub fn new() -> Self {
        Self {
            path: None,
            active_state_root: None,
            max_history: 1,
            state: Mutex::new(JournalState {
                revision: 0,
                entries: Vec::new(),
                active_revisions: HashMap::new(),
            }),
            #[cfg(test)]
            persistence_metrics: Mutex::new(JournalPersistenceMetrics::default()),
        }
    }

    pub fn open(path: impl AsRef<Path>, max_history: usize) -> Result<Self, AppError> {
        if max_history == 0 {
            return Err(AppError::Validation(
                "Mutation journal history limit must be greater than zero".to_string(),
            ));
        }

        let path = path.as_ref().to_path_buf();
        let mut loaded = load_journal(&path)?;
        let initial_len = loaded.entries.len();
        Self::trim(&mut loaded.entries, max_history);
        let active_state_root = journal_active_state_root(&path)?;
        let active_revisions = load_active_states(&mut loaded.entries, &active_state_root)?;
        let active_disk_revision = loaded
            .entries
            .iter()
            .filter_map(|operation| operation.disk_revision)
            .max()
            .unwrap_or(0);
        let revision_was_behind_disk = loaded.revision < active_disk_revision;
        loaded.revision = loaded.revision.max(active_disk_revision);
        if loaded.needs_rewrite || loaded.entries.len() != initial_len || revision_was_behind_disk {
            loaded.revision = next_revision(loaded.revision)?;
            persist_snapshot(&path, &loaded.entries, loaded.revision)?;
        }

        Ok(Self {
            path: Some(path),
            active_state_root: Some(active_state_root),
            max_history,
            state: Mutex::new(JournalState {
                revision: loaded.revision,
                entries: loaded.entries,
                active_revisions,
            }),
            #[cfg(test)]
            persistence_metrics: Mutex::new(JournalPersistenceMetrics::default()),
        })
    }

    pub fn plan_operation(&self, plan: OperationPlan) -> Result<String, AppError> {
        validate_plan(&plan)?;
        let id = Uuid::new_v4().to_string();
        let operation = Operation {
            id: id.clone(),
            kind: plan.kind,
            game_id: plan.game_id,
            source_epoch: plan.source_epoch,
            created_at: chrono::Utc::now().to_rfc3339(),
            status: OperationStatus::Planned,
            steps: plan
                .steps
                .into_iter()
                .map(|step| OperationStep {
                    sequence: step.sequence,
                    kind: step.kind,
                    old_path: step.old_path,
                    new_path: step.new_path,
                    stage_path: step.stage_path,
                    expected_identity: step.expected_identity,
                    source_root_identity: step.source_root_identity,
                    status: StepStatus::Planned,
                })
                .collect(),
            database_projection_status: DatabaseProjectionStatus::NotStarted,
            last_error: None,
            disk_revision: None,
        };

        let mut state = self.lock_state()?;
        let mut next = state.entries.clone();
        next.push(operation);
        Self::trim(&mut next, self.max_history);
        let revision = next_revision(state.revision)?;
        self.persist(&next, revision)?;
        state.entries = next;
        state.revision = revision;
        state.active_revisions.insert(id.clone(), 0);
        Ok(id)
    }

    pub fn mark_applying(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(operation, &[OperationStatus::Planned])?;
            operation.status = OperationStatus::Applying;
            Ok(())
        })
    }

    pub fn mark_step_applied(&self, id: &str, sequence: u32) -> Result<(), AppError> {
        self.mark_planned_step(id, sequence, StepStatus::Applied)
    }

    pub fn mark_step_skipped(&self, id: &str, sequence: u32) -> Result<(), AppError> {
        self.mark_planned_step(id, sequence, StepStatus::Skipped)
    }

    fn mark_planned_step(
        &self,
        id: &str,
        sequence: u32,
        next_status: StepStatus,
    ) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(
                operation,
                &[OperationStatus::Applying, OperationStatus::Applied],
            )?;
            let step = operation
                .steps
                .iter_mut()
                .find(|step| step.sequence == sequence)
                .ok_or_else(|| {
                    AppError::NotFound(format!(
                        "Mutation journal step {sequence} for operation {id}"
                    ))
                })?;
            if step.status != StepStatus::Planned {
                return Err(AppError::Validation(format!(
                    "Mutation journal step {sequence} is not planned"
                )));
            }
            step.status = next_status;
            refresh_application_status(operation);
            Ok(())
        })
    }

    /// Validates the complete batch before applying it and persists one
    /// active-state snapshot, so callers never expose partial settlement.
    pub fn settle_steps(
        &self,
        id: &str,
        settlements: &[(u32, StepSettlement)],
    ) -> Result<(), AppError> {
        if settlements.is_empty() {
            return Ok(());
        }

        self.mutate_operation(id, |operation| {
            let operation_status = operation.status;
            require_status(
                operation,
                &[
                    OperationStatus::Applying,
                    OperationStatus::Applied,
                    OperationStatus::RollingBack,
                ],
            )?;

            let mut sequences = HashSet::with_capacity(settlements.len());
            let step_indices = operation
                .steps
                .iter()
                .enumerate()
                .map(|(index, step)| (step.sequence, index))
                .collect::<HashMap<_, _>>();
            let mut updates = Vec::with_capacity(settlements.len());
            for (sequence, settlement) in settlements {
                if !sequences.insert(*sequence) {
                    return Err(AppError::Validation(format!(
                        "Mutation journal step {sequence} is settled more than once"
                    )));
                }

                let step_index = *step_indices.get(sequence).ok_or_else(|| {
                    AppError::NotFound(format!(
                        "Mutation journal step {sequence} for operation {id}"
                    ))
                })?;
                let step = &operation.steps[step_index];
                let valid = matches!(
                    (operation_status, step.status, *settlement),
                    (
                        OperationStatus::Applying | OperationStatus::Applied,
                        StepStatus::Planned,
                        StepSettlement::Applied | StepSettlement::Skipped,
                    ) | (
                        OperationStatus::RollingBack,
                        StepStatus::Planned | StepStatus::Applied,
                        StepSettlement::RolledBack,
                    )
                );
                if !valid {
                    return Err(AppError::Validation(format!(
                        "Mutation journal step {sequence} cannot transition from {:?} to {:?} while operation {id} is {:?}",
                        step.status, settlement, operation_status
                    )));
                }
                updates.push((step_index, settlement.status()));
            }

            for (step_index, status) in updates {
                operation.steps[step_index].status = status;
            }
            refresh_application_status(operation);
            Ok(())
        })
    }

    pub fn mark_db_committed(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(
                operation,
                &[
                    OperationStatus::Applying,
                    OperationStatus::Applied,
                    OperationStatus::DiskCommitted,
                ],
            )?;
            if operation
                .steps
                .iter()
                .any(|step| step.status == StepStatus::Planned)
            {
                return Err(AppError::Validation(format!(
                    "Mutation operation {id} has unsettled filesystem steps"
                )));
            }
            operation.database_projection_status = DatabaseProjectionStatus::Committed;
            operation.status = OperationStatus::DbCommitted;
            operation.last_error = None;
            Ok(())
        })
    }

    /// The storage acknowledgement boundary for rename-only operations. Persist progress first,
    /// then the journal high-water mark. The active record is authoritative if the global
    /// snapshot write fails, so recovery must not roll back an acknowledged rename.
    pub fn mark_disk_committed(&self, id: &str) -> Result<u64, AppError> {
        let mut state = self.lock_state()?;
        let mut next = state.entries.clone();
        let operation = next
            .iter_mut()
            .find(|operation| operation.id == id)
            .ok_or_else(|| AppError::NotFound(format!("Mutation journal operation {id}")))?;
        if operation.status == OperationStatus::DiskCommitted {
            return operation.disk_revision.ok_or_else(|| {
                AppError::Validation(format!(
                    "Mutation operation {id} has no durable disk revision"
                ))
            });
        }
        require_status(operation, &[OperationStatus::Applied])?;
        if operation
            .steps
            .iter()
            .any(|step| step.kind != MutationStepKind::Rename || step.status == StepStatus::Planned)
            || !operation
                .steps
                .iter()
                .any(|step| step.status == StepStatus::Applied)
        {
            return Err(AppError::Validation(format!(
                "Mutation operation {id} cannot commit an unsettled or non-rename disk plan"
            )));
        }

        let revision = next_revision(state.revision)?;
        operation.status = OperationStatus::DiskCommitted;
        operation.disk_revision = Some(revision);
        let active_revision = next_revision(*state.active_revisions.get(id).unwrap_or(&0))?;
        self.persist_active_state(operation, active_revision)?;
        if let Err(error) = self.persist(&next, revision) {
            if self.active_state_root.is_none() {
                return Err(error);
            }
            log::warn!(
                "Global mutation journal snapshot could not be updated after durable disk commit; active operation record remains authoritative: {error}"
            );
        }
        state.entries = next;
        state.revision = revision;
        state
            .active_revisions
            .insert(id.to_string(), active_revision);
        Ok(revision)
    }

    pub fn mark_projection_failed(
        &self,
        id: &str,
        error: impl Into<String>,
    ) -> Result<(), AppError> {
        let error = error.into();
        self.mutate_operation(id, |operation| {
            require_status(operation, &[OperationStatus::DiskCommitted])?;
            operation.database_projection_status = DatabaseProjectionStatus::Failed;
            operation.last_error = Some(error);
            Ok(())
        })
    }

    /// The caller has committed the database checkpoint for these exact disk
    /// operations. Publish one durable terminal snapshot before deleting progress.
    pub(crate) fn complete_disk_projection(&self, ids: &[String]) -> Result<(), AppError> {
        self.complete_projection_batch(ids, |operation| {
            if operation.disk_revision.is_none()
                || operation.database_projection_status == DatabaseProjectionStatus::NeedsRepair
                || operation
                    .steps
                    .iter()
                    .any(|step| step.status == StepStatus::Planned)
                || (operation.status == OperationStatus::DbCommitted
                    && operation.database_projection_status != DatabaseProjectionStatus::Committed)
            {
                return Err(AppError::Validation(format!(
                    "Mutation operation {} is not pending proven disk projection",
                    operation.id
                )));
            }
            Ok(())
        })
    }

    /// Complete isolated repair operations with one lock and one durable
    /// terminal snapshot after every ID passes validation.
    pub(crate) fn complete_repaired_disk_projection(&self, ids: &[String]) -> Result<(), AppError> {
        self.complete_projection_batch(ids, |operation| {
            if operation.database_projection_status != DatabaseProjectionStatus::NeedsRepair {
                return Err(AppError::Validation(
                    "Only an isolated disk projection can be repaired".to_string(),
                ));
            }
            Ok(())
        })
    }

    fn complete_projection_batch(
        &self,
        ids: &[String],
        validate: impl Fn(&Operation) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut remaining = ids.iter().map(String::as_str).collect::<HashSet<_>>();
        let mut state = self.lock_state()?;
        let mut next = state.entries.clone();
        for operation in &mut next {
            if !remaining.remove(operation.id.as_str()) {
                continue;
            }
            require_status(
                operation,
                &[OperationStatus::DiskCommitted, OperationStatus::DbCommitted],
            )?;
            validate(operation)?;
            operation.database_projection_status = DatabaseProjectionStatus::Committed;
            operation.status = OperationStatus::Completed;
            operation.last_error = None;
        }
        if let Some(missing) = remaining.into_iter().next() {
            return Err(AppError::NotFound(format!(
                "Mutation journal operation {missing}"
            )));
        }
        let revision = next_revision(state.revision)?;
        self.persist(&next, revision)?;
        state.entries = next;
        state.revision = revision;
        for id in ids {
            state.active_revisions.remove(id);
            self.remove_active_state(id);
        }
        Ok(())
    }

    pub fn complete(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(operation, &[OperationStatus::DbCommitted])?;
            if operation.database_projection_status != DatabaseProjectionStatus::Committed {
                return Err(AppError::Validation(format!(
                    "Mutation operation {id} cannot complete before its database projection commits"
                )));
            }
            operation.status = OperationStatus::Completed;
            Ok(())
        })
    }

    #[cfg(test)]
    pub(crate) fn mark_repaired_projection_committed(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(
                operation,
                &[OperationStatus::DiskCommitted, OperationStatus::DbCommitted],
            )?;
            if operation.database_projection_status != DatabaseProjectionStatus::NeedsRepair {
                return Err(AppError::Validation(
                    "Only an isolated disk projection can be repaired".to_string(),
                ));
            }
            operation.database_projection_status = DatabaseProjectionStatus::Committed;
            operation.status = OperationStatus::DbCommitted;
            operation.last_error = None;
            Ok(())
        })
    }

    pub fn begin_rollback(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(
                operation,
                &[
                    OperationStatus::Planned,
                    OperationStatus::Applying,
                    OperationStatus::Applied,
                    OperationStatus::RollingBack,
                ],
            )?;
            operation.status = OperationStatus::RollingBack;
            Ok(())
        })
    }

    /// Settle a plan rejected after acquiring its operation lock, before any
    /// filesystem step starts. No repair is needed because disk is untouched.
    pub fn abort_unapplied(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(
                operation,
                &[OperationStatus::Planned, OperationStatus::Applying],
            )?;
            if operation
                .steps
                .iter()
                .any(|step| step.status != StepStatus::Planned)
            {
                return Err(AppError::Validation(format!(
                    "Mutation operation {id} has already applied a step"
                )));
            }
            for step in &mut operation.steps {
                step.status = StepStatus::Skipped;
            }
            operation.status = OperationStatus::RolledBack;
            Ok(())
        })
    }

    pub fn mark_step_rolled_back(&self, id: &str, sequence: u32) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(
                operation,
                &[
                    OperationStatus::Applying,
                    OperationStatus::Applied,
                    OperationStatus::RollingBack,
                ],
            )?;
            let step = operation
                .steps
                .iter_mut()
                .find(|step| step.sequence == sequence)
                .ok_or_else(|| {
                    AppError::NotFound(format!(
                        "Mutation journal step {sequence} for operation {id}"
                    ))
                })?;
            step.status = StepStatus::RolledBack;
            refresh_application_status(operation);
            Ok(())
        })
    }

    pub fn finish_rollback(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            require_status(operation, &[OperationStatus::RollingBack])?;
            if operation
                .steps
                .iter()
                .any(|step| !matches!(step.status, StepStatus::RolledBack | StepStatus::Skipped))
            {
                return Err(AppError::Validation(format!(
                    "Mutation operation {id} still has steps that were not rolled back"
                )));
            }
            operation.status = OperationStatus::RolledBack;
            Ok(())
        })
    }

    pub fn fail(&self, id: &str, error: impl Into<String>) -> Result<(), AppError> {
        let error = error.into();
        self.mutate_operation(id, |operation| {
            if operation.status.is_terminal() {
                return Err(AppError::Validation(format!(
                    "Mutation operation {id} is already terminal"
                )));
            }
            if operation.disk_revision.is_some() {
                return Err(AppError::Validation(format!(
                    "Mutation operation {id} is disk committed and must remain pending projection"
                )));
            }
            if operation.database_projection_status != DatabaseProjectionStatus::Committed {
                operation.database_projection_status = DatabaseProjectionStatus::Failed;
            }
            operation.last_error = Some(error);
            operation.status = OperationStatus::FailedNeedsRepair;
            Ok(())
        })
    }

    pub fn finalize_recovered_commit(&self, id: &str) -> Result<(), AppError> {
        self.mutate_operation(id, |operation| {
            if operation.database_projection_status != DatabaseProjectionStatus::Committed {
                return Err(AppError::Validation(format!(
                    "Mutation operation {id} has no committed database projection"
                )));
            }
            operation.status = OperationStatus::Completed;
            Ok(())
        })
    }

    /// Preserve acknowledged storage and immutable recovery evidence while
    /// excluding foreign-root work from ordinary projection retries.
    pub(crate) fn isolate_disk_commit_for_repair(
        &self,
        id: &str,
        error: impl Into<String>,
    ) -> Result<(), AppError> {
        let error = error.into();
        self.mutate_operation(id, |operation| {
            require_status(
                operation,
                &[OperationStatus::DiskCommitted, OperationStatus::DbCommitted],
            )?;
            if operation.disk_revision.is_none() {
                return Err(AppError::Validation(
                    "Repair isolation requires a durable disk commit".to_string(),
                ));
            }
            operation.database_projection_status = DatabaseProjectionStatus::NeedsRepair;
            operation.last_error = Some(error);
            Ok(())
        })
    }

    pub fn entries(&self) -> Vec<Operation> {
        self.state
            .lock()
            .expect("mutation journal lock poisoned")
            .entries
            .clone()
    }

    pub fn pending_disk_commits(&self) -> Vec<Operation> {
        let mut pending = self
            .entries()
            .into_iter()
            .filter(|operation| {
                operation.disk_revision.is_some()
                    && operation.database_projection_status != DatabaseProjectionStatus::NeedsRepair
                    && matches!(
                        operation.status,
                        OperationStatus::DiskCommitted | OperationStatus::DbCommitted
                    )
            })
            .collect::<Vec<_>>();
        pending.sort_by_key(|operation| operation.disk_revision);
        pending
    }

    pub fn has_pending_disk_commit_for_game(&self, game_id: &str) -> bool {
        self.state
            .lock()
            .expect("mutation journal lock poisoned")
            .entries
            .iter()
            .any(|operation| {
                operation.game_id == game_id
                    && operation.disk_revision.is_some()
                    && operation.database_projection_status != DatabaseProjectionStatus::NeedsRepair
                    && matches!(
                        operation.status,
                        OperationStatus::DiskCommitted | OperationStatus::DbCommitted
                    )
            })
    }

    pub fn current_revision(&self) -> Result<u64, AppError> {
        Ok(self.lock_state()?.revision)
    }

    fn mutate_operation<R>(
        &self,
        id: &str,
        mutate: impl FnOnce(&mut Operation) -> Result<R, AppError>,
    ) -> Result<R, AppError> {
        let mut state = self.lock_state()?;
        let mut next = state.entries.clone();
        let operation = next
            .iter_mut()
            .find(|operation| operation.id == id)
            .ok_or_else(|| AppError::NotFound(format!("Mutation journal operation {id}")))?;
        let output = mutate(operation)?;
        let updated_operation = operation.clone();
        if updated_operation.status.is_terminal() {
            let revision = next_revision(state.revision)?;
            self.persist(&next, revision)?;
            self.remove_active_state(&updated_operation.id);
            state.entries = next;
            state.revision = revision;
            state.active_revisions.remove(id);
        } else {
            let active_revision = next_revision(*state.active_revisions.get(id).unwrap_or(&0))?;
            self.persist_active_state(&updated_operation, active_revision)?;
            state.entries = next;
            state
                .active_revisions
                .insert(id.to_string(), active_revision);
        }
        Ok(output)
    }

    fn lock_state(&self) -> Result<std::sync::MutexGuard<'_, JournalState>, AppError> {
        self.state
            .lock()
            .map_err(|_| AppError::Internal("Mutation journal lock poisoned".to_string()))
    }

    fn persist(&self, entries: &[Operation], revision: u64) -> Result<(), AppError> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        let bytes = serialize_snapshot(entries, revision)?;
        self.record_persistence_metrics(bytes.len())?;
        atomic_write(path, &bytes)
    }

    fn persist_active_state(&self, operation: &Operation, revision: u64) -> Result<(), AppError> {
        let Some(root) = self.active_state_root.as_ref() else {
            return Ok(());
        };
        let path = active_state_path(root, &operation.id)?;
        let bytes = serialize_active_state(operation, revision)?;
        self.record_persistence_metrics(bytes.len())?;
        atomic_write(&path, &bytes)
    }

    fn remove_active_state(&self, operation_id: &str) {
        let Some(root) = self.active_state_root.as_ref() else {
            return;
        };
        let Ok(path) = active_state_path(root, operation_id) else {
            return;
        };
        if path.exists() {
            if let Err(error) = std::fs::remove_file(&path) {
                log::warn!(
                    "Terminal mutation journal progress state remains at {}: {error}",
                    path.display()
                );
            }
        }
    }

    #[cfg(test)]
    fn record_persistence_metrics(&self, bytes: usize) -> Result<(), AppError> {
        let mut metrics = self.persistence_metrics.lock().map_err(|_| {
            AppError::Internal("Mutation journal persistence metrics lock poisoned".to_string())
        })?;
        metrics.writes += 1;
        metrics.serialized_bytes += bytes as u64;
        Ok(())
    }

    #[cfg(not(test))]
    fn record_persistence_metrics(&self, _bytes: usize) -> Result<(), AppError> {
        Ok(())
    }

    fn trim(entries: &mut Vec<Operation>, max_history: usize) {
        while entries.len() > max_history {
            let Some(index) = entries
                .iter()
                .position(|operation| operation.status.is_terminal())
            else {
                break;
            };
            entries.remove(index);
        }
    }

    #[cfg(test)]
    pub(crate) fn reset_persistence_metrics(&self) {
        *self
            .persistence_metrics
            .lock()
            .expect("mutation journal persistence metrics lock poisoned") =
            JournalPersistenceMetrics::default();
    }

    #[cfg(test)]
    pub(crate) fn persistence_metrics(&self) -> JournalPersistenceMetrics {
        *self
            .persistence_metrics
            .lock()
            .expect("mutation journal persistence metrics lock poisoned")
    }

    #[cfg(test)]
    pub(crate) fn seed_terminal_history_for_benchmark(
        &self,
        history_count: usize,
    ) -> Result<(), AppError> {
        let mut state = self.lock_state()?;
        let entries = (0..history_count)
            .map(|index| benchmark_history_operation(index as u32))
            .collect::<Vec<_>>();
        let revision = next_revision(state.revision)?;
        self.persist(&entries, revision)?;
        state.entries = entries;
        state.revision = revision;
        Ok(())
    }
}

impl Default for OperationJournal {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
fn benchmark_history_operation(index: u32) -> Operation {
    Operation {
        id: format!("benchmark-history-{index}"),
        kind: "benchmark-history".to_string(),
        game_id: "benchmark-game".to_string(),
        source_epoch: None,
        created_at: "1970-01-01T00:00:00Z".to_string(),
        status: OperationStatus::Completed,
        steps: vec![OperationStep {
            sequence: 0,
            kind: MutationStepKind::Rename,
            old_path: Some(PathBuf::from(format!("C:/Benchmark/Old/{index}"))),
            new_path: Some(PathBuf::from(format!("C:/Benchmark/New/{index}"))),
            stage_path: None,
            expected_identity: None,
            source_root_identity: None,
            status: StepStatus::Applied,
        }],
        database_projection_status: DatabaseProjectionStatus::Committed,
        last_error: None,
        disk_revision: None,
    }
}

#[cfg(test)]
mod disk_revision_format_tests {
    use super::persistence::{
        decode_active_state, decode_journal, encode_step_statuses, json_blake3_checksum,
        snapshot_checksum,
    };
    use super::types::{
        ActiveOperationStatePayload, ActiveOperationStateSnapshot, DecodedJournal, JournalSnapshot,
    };
    use super::*;

    #[test]
    fn source_epoch_is_durable_and_legacy_none_is_not_serialized() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("journal.json");
        let journal = OperationJournal::open(path.clone(), 16).unwrap();
        journal
            .plan_operation(
                OperationPlan::new(
                    "workspace-switch",
                    "game",
                    vec![PlannedStep::rename(
                        0,
                        PathBuf::from("C:/Mods/A"),
                        PathBuf::from("C:/Mods/DISABLED A"),
                    )],
                )
                .with_source_epoch("physical-root".to_string()),
            )
            .unwrap();
        drop(journal);
        let loaded = OperationJournal::open(path, 16).unwrap();
        assert_eq!(
            loaded.entries()[0].source_epoch.as_deref(),
            Some("physical-root")
        );
        let mut legacy = loaded.entries()[0].clone();
        legacy.source_epoch = None;
        assert!(!serde_json::to_value(legacy)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("source_epoch"));
    }

    #[test]
    fn legacy_snapshot_and_progress_remain_readable() {
        for legacy_version in [1, 2, 3] {
            let operation = Operation {
                id: Uuid::new_v4().to_string(),
                kind: "rename-mod".to_string(),
                game_id: "game-1".to_string(),
                source_epoch: None,
                created_at: "1970-01-01T00:00:00Z".to_string(),
                status: OperationStatus::Applied,
                steps: vec![OperationStep {
                    sequence: 0,
                    kind: MutationStepKind::Rename,
                    old_path: Some(PathBuf::from("C:/Mods/Old")),
                    new_path: Some(PathBuf::from("C:/Mods/New")),
                    stage_path: None,
                    expected_identity: None,
                    source_root_identity: None,
                    status: StepStatus::Applied,
                }],
                database_projection_status: DatabaseProjectionStatus::NotStarted,
                last_error: None,
                disk_revision: None,
            };
            let ids = vec![operation.id.clone()];
            let snapshot = JournalSnapshot {
                format_version: legacy_version,
                revision: 1,
                operation_ids: ids.clone(),
                entries: vec![operation.clone()],
                checksum: snapshot_checksum(
                    legacy_version,
                    1,
                    &ids,
                    std::slice::from_ref(&operation),
                )
                .unwrap(),
            };
            assert!(matches!(
                decode_journal(&serde_json::to_vec(&snapshot).unwrap()).unwrap(),
                DecodedJournal::Versioned { .. }
            ));

            let statuses = encode_step_statuses(&operation.steps);
            let progress = ActiveOperationStateSnapshot {
                format_version: legacy_version,
                revision: 1,
                operation_id: operation.id.clone(),
                status: operation.status,
                database_projection_status: operation.database_projection_status,
                step_statuses: statuses.clone(),
                last_error: None,
                disk_revision: None,
                checksum: json_blake3_checksum(&ActiveOperationStatePayload {
                    format_version: legacy_version,
                    revision: 1,
                    operation_id: &operation.id,
                    status: operation.status,
                    database_projection_status: operation.database_projection_status,
                    step_statuses: &statuses,
                    last_error: &None,
                    disk_revision: None,
                })
                .unwrap(),
            };
            assert!(
                decode_active_state(&serde_json::to_vec(&progress).unwrap(), &operation).is_ok()
            );
        }
    }
}
