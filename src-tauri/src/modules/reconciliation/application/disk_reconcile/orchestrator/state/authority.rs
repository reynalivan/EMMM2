//! Watcher-backed authority session, event tracking, and toggle storage proofs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileResult, DiskReconcileScanScope,
};
use crate::shared::errors::AppError;
use crate::shared::path_key::physical_namespace_path;
use crate::shared::sync::lock;

use super::{
    DiskReconcileState, InitialRecoveryOutcome, InitialRecoveryStatus, ToggleStorageProof,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AuthorityCatchUp {
    Clean {
        reconcile_revision: u64,
        observed_generation: u64,
    },
    Scoped {
        changed_paths: Vec<String>,
        observed_generation: u64,
    },
    Full {
        observed_generation: u64,
    },
}

#[derive(Debug, Default)]
pub(super) struct GameAuthorityState {
    pub(super) root_key: String,
    pub(super) root_identity: Option<String>,
    pub(super) watcher_session: u64,
    pub(super) event_generation: u64,
    pub(super) reconcile_revision: u64,
    pub(super) dirty_roots: BTreeSet<PathBuf>,
    pub(super) dropped_events: bool,
    pub(super) trusted: bool,
    pub(super) identity_cache_validity: Option<Arc<AtomicBool>>,
    pub(super) coverage_ended: bool,
}

impl GameAuthorityState {
    pub(super) fn coverage_is_valid(&self) -> bool {
        !self.coverage_ended && self.identity_cache_is_valid()
    }

    pub(super) fn identity_cache_is_valid(&self) -> bool {
        self.identity_cache_validity
            .as_ref()
            .is_none_or(|validity| validity.load(Ordering::Acquire))
    }
}

pub(in crate::modules::reconciliation::application::disk_reconcile::orchestrator) const MAX_SCOPED_DIRTY_ROOTS: usize = 512;

#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct TrustedAuthorityEvidence {
    game_id: String,
    mods_root: PathBuf,
    root_key: String,
    root_identity: String,
    watcher_session: u64,
    observed_generation: u64,
}

pub(super) fn authority_root_key(root: &Path) -> String {
    crate::shared::path_key::canonical_path_key_for_path(root)
}

fn affected_top_root(mods_root: &Path, changed_path: &Path) -> Option<PathBuf> {
    let mods_root = physical_namespace_path(mods_root).ok()?;
    let changed_path = physical_namespace_path(changed_path).ok()?;
    let relative = changed_path.strip_prefix(&mods_root).ok()?;
    let first = relative.components().next()?;
    let name = first.as_os_str().to_string_lossy();
    if name.is_empty() || name.starts_with('.') {
        return None;
    }
    Some(mods_root.join(first.as_os_str()))
}

impl DiskReconcileState {
    /// Trusted internal mutations may use regional validation only while the
    /// watcher-backed authority for this exact root is complete and clean.
    /// Any gap, unknown identity, or pending external change falls back to the
    /// conservative collector before disk is mutated.
    pub(crate) fn trusted_regional_mutation_allowed(
        &self,
        game_id: &str,
        mods_root: &Path,
    ) -> bool {
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let authority = lock(&self.authority);
        authority.get(game_id).is_some_and(|state| {
            state.root_key == authority_root_key(mods_root)
                && root_identity.is_some()
                && state.root_identity == root_identity
                && state.trusted
                && state.coverage_is_valid()
                && !state.dropped_events
                && state.dirty_roots.is_empty()
        })
    }

    pub(crate) fn toggle_scope_is_ready(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
    ) -> bool {
        self.toggle_scope_is_ready_for_session(game_id, mods_root, paths, None)
    }

    pub(crate) fn capture_toggle_storage_proof(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[PathBuf],
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<Option<ToggleStorageProof>, AppError> {
        let Some(session) = watcher.current_session_for_root(mods_root) else {
            return Ok(None);
        };
        if paths.is_empty()
            || !self.toggle_storage_coverage_is_ready(game_id, mods_root, session.generation())
            || watcher.suppressor.has_unrepaired_drops()
            || watcher.suppressor.pending_repair(&session).is_some()
        {
            return Ok(None);
        }
        Ok(Some(ToggleStorageProof {
            session,
            namespace: Arc::new(
                crate::platform::fs::file_utils::FilesystemNamespaceProof::capture(
                    mods_root, paths,
                )?,
            ),
        }))
    }

    pub(crate) fn validate_toggle_storage_proof(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
        proof: &ToggleStorageProof,
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<(), AppError> {
        if paths.is_empty()
            || watcher.current_session_for_root(mods_root).as_ref() != Some(&proof.session)
            || !self.toggle_storage_coverage_is_ready(
                game_id,
                mods_root,
                proof.session.generation(),
            )
            || watcher.suppressor.has_unrepaired_drops()
            || watcher.suppressor.pending_repair(&proof.session).is_some()
        {
            #[cfg(debug_assertions)]
            {
                let identity = crate::platform::fs::file_utils::filesystem_identity(mods_root);
                let (trusted, dropped, root_matches) = lock(&self.authority)
                    .get(game_id)
                    .map(|state| {
                        (
                            state.trusted,
                            state.dropped_events,
                            state.root_identity == identity,
                        )
                    })
                    .unwrap_or((false, false, false));
                log::info!(
                    "toggle storage proof rejected game_id={} session={} current_session_matches={} indexed_root={} suppressor_repair={} authority_trusted={} authority_dropped={} root_matches={}",
                    game_id,
                    proof.session.generation(),
                    watcher.current_session_for_root(mods_root).as_ref() == Some(&proof.session),
                    self.ensure_indexed_root(game_id, mods_root).is_ok(),
                    watcher.suppressor.has_unrepaired_drops(),
                    trusted,
                    dropped,
                    root_matches
                );
            }
            return Err(AppError::Io(
                "Toggle watcher coverage changed; repair indexing before retrying".into(),
            ));
        }
        proof
            .namespace
            .validate_paths(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    }

    fn toggle_storage_coverage_is_ready(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> bool {
        if self.ensure_indexed_root(game_id, mods_root).is_err() {
            return false;
        }
        let current_identity = crate::platform::fs::file_utils::filesystem_identity(mods_root);
        lock(&self.authority).get(game_id).is_some_and(|state| {
            state.root_key == authority_root_key(mods_root)
                && state.watcher_session == watcher_session
                && state.root_identity.is_some()
                && state.root_identity == current_identity
                && state.trusted
                && state.coverage_is_valid()
                && !state.dropped_events
        })
    }

    pub(crate) fn trusted_toggle_session_is_ready(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
        watcher_session: u64,
    ) -> bool {
        self.toggle_scope_is_ready_for_session(game_id, mods_root, paths, Some(watcher_session))
    }

    fn toggle_scope_is_ready_for_session(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
        watcher_session: Option<u64>,
    ) -> bool {
        if self.ensure_indexed_root(game_id, mods_root).is_err() || paths.is_empty() {
            return false;
        }
        let Ok(paths) = paths
            .iter()
            .map(|path| physical_namespace_path(Path::new(path)))
            .collect::<std::io::Result<Vec<_>>>()
        else {
            return false;
        };
        let identity = crate::platform::fs::file_utils::filesystem_identity(mods_root);
        lock(&self.authority).get(game_id).is_some_and(|state| {
            state.root_key == authority_root_key(mods_root)
                && watcher_session.is_none_or(|session| state.watcher_session == session)
                && identity.is_some()
                && state.root_identity == identity
                && state.trusted
                && state.coverage_is_valid()
                && !state.dropped_events
                && !state.dirty_roots.iter().any(|dirty| {
                    paths
                        .iter()
                        .any(|path| path.starts_with(dirty) || dirty.starts_with(path))
                })
        })
    }

    pub(crate) fn ensure_indexed_root(
        &self,
        game_id: &str,
        mods_root: &Path,
    ) -> Result<(), AppError> {
        self.ensure_core_recovery_allows_preflight(game_id)?;
        let current = crate::platform::fs::file_utils::filesystem_identity(mods_root);
        let gate = self.initial_recovery_gate(game_id);
        let proof = lock(&gate.state).core_root_identity.clone();
        if current.is_some() && proof == current {
            Ok(())
        } else {
            Err(AppError::Io("Mods root identity changed or core proof is unavailable; index this game before modifying mods".to_string()))
        }
    }

    /// Starts watcher coverage without continuity proof. A full catch-up is
    /// required before this session may become authoritative.
    #[cfg(test)]
    pub(crate) fn begin_authority_session(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) {
        self.begin_authority_session_with_validity(game_id, mods_root, watcher_session, None);
    }

    pub(crate) fn begin_authority_session_with_coverage(
        &self,
        game_id: &str,
        mods_root: &Path,
        session: &crate::modules::workspace::api::scanner::watcher::WatcherSession,
    ) {
        self.begin_authority_session_with_validity(
            game_id,
            mods_root,
            session.generation(),
            Some(session.identity_cache_validity()),
        );
    }

    fn begin_authority_session_with_validity(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
        identity_cache_validity: Option<Arc<AtomicBool>>,
    ) {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let state = authority.entry(game_id.to_string()).or_default();
        if watcher_session < state.watcher_session
            || (watcher_session == state.watcher_session && state.coverage_ended)
        {
            return;
        }
        *state = GameAuthorityState {
            root_key,
            root_identity,
            watcher_session,
            identity_cache_validity,
            dropped_events: true,
            ..GameAuthorityState::default()
        };
        self.projection_wakeup(game_id).notify_one();
    }

    /// Moves the existing observation to an overlapping watcher without
    /// acknowledging any events or changing its reconcile revision.
    #[cfg(test)]
    pub(crate) fn handoff_authority_session(
        &self,
        game_id: &str,
        mods_root: &Path,
        covered_session: u64,
        watcher_session: u64,
    ) -> bool {
        self.handoff_authority_session_with_validity(
            game_id,
            mods_root,
            covered_session,
            watcher_session,
            None,
        )
    }

    pub(crate) fn handoff_authority_session_with_coverage(
        &self,
        game_id: &str,
        mods_root: &Path,
        covered_session: u64,
        session: &crate::modules::workspace::api::scanner::watcher::WatcherSession,
    ) -> bool {
        self.handoff_authority_session_with_validity(
            game_id,
            mods_root,
            covered_session,
            session.generation(),
            Some(session.identity_cache_validity()),
        )
    }

    fn handoff_authority_session_with_validity(
        &self,
        game_id: &str,
        mods_root: &Path,
        covered_session: u64,
        watcher_session: u64,
        identity_cache_validity: Option<Arc<AtomicBool>>,
    ) -> bool {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let Some(state) = authority.get_mut(game_id) else {
            return false;
        };
        if watcher_session <= covered_session
            || state.watcher_session != covered_session
            || state.root_key != root_key
            || root_identity.is_none()
            || state.root_identity != root_identity
            || !state.coverage_is_valid()
        {
            return false;
        }
        state.watcher_session = watcher_session;
        if let Some(validity) = identity_cache_validity {
            state.identity_cache_validity = Some(validity);
        }
        true
    }

    pub(crate) fn invalidate_authority(&self, game_id: &str, mods_root: &Path) {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let state = authority.entry(game_id.to_string()).or_default();
        if state.root_key != root_key || state.root_identity != root_identity {
            *state = GameAuthorityState {
                root_key,
                root_identity,
                dropped_events: true,
                ..GameAuthorityState::default()
            };
            return;
        }
        state.event_generation = state.event_generation.saturating_add(1);
        state.dropped_events = true;
        state.trusted = false;
    }

    #[cfg(test)]
    pub(crate) fn trusted_internal_mutation_evidence(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> Option<TrustedAuthorityEvidence> {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root)?;
        let authority = lock(&self.authority);
        let state = authority.get(game_id)?;
        (state.root_key == root_key
            && state.root_identity.as_deref() == Some(root_identity.as_str())
            && state.watcher_session == watcher_session
            && state.trusted
            && state.coverage_is_valid()
            && !state.dropped_events
            && state.dirty_roots.is_empty())
        .then(|| TrustedAuthorityEvidence {
            game_id: game_id.to_string(),
            mods_root: mods_root.to_path_buf(),
            root_key,
            root_identity,
            watcher_session,
            observed_generation: state.event_generation,
        })
    }

    #[cfg(test)]
    pub(crate) fn mark_trusted_internal_mutation_reconciled(
        &self,
        evidence: &TrustedAuthorityEvidence,
        result: &DiskReconcileResult,
        changed_paths: &[String],
    ) -> bool {
        if authority_root_key(&evidence.mods_root) != evidence.root_key
            || crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&evidence.mods_root)
                .as_deref()
                != Some(evidence.root_identity.as_str())
        {
            return false;
        }
        self.mark_authority_reconciled(
            &evidence.game_id,
            &evidence.mods_root,
            evidence.watcher_session,
            evidence.observed_generation,
            result,
            changed_paths,
        )
    }

    /// Records watcher evidence before suppression or batching. This makes a
    /// clean token conservative: app-owned writes may make it dirty, but no
    /// filesystem write can silently preserve a stale clean token.
    pub(crate) fn observe_authority_event(
        &self,
        game_id: &str,
        watcher_session: u64,
        mods_root: &Path,
        paths: &[PathBuf],
        events_lost: bool,
    ) {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let state = authority.entry(game_id.to_string()).or_default();
        if watcher_session == state.watcher_session
            && state.coverage_ended
            && state.root_key != root_key
        {
            state.event_generation = state.event_generation.saturating_add(1);
            state.dropped_events = true;
            return;
        }
        if watcher_session < state.watcher_session {
            if state.root_key == root_key {
                state.event_generation = state.event_generation.saturating_add(1);
                state.dropped_events = true;
            }
            return;
        }
        if watcher_session > state.watcher_session || state.root_key != root_key {
            *state = GameAuthorityState {
                root_key,
                root_identity,
                watcher_session,
                dropped_events: true,
                ..GameAuthorityState::default()
            };
        }
        state.event_generation = state.event_generation.saturating_add(1);
        state.dropped_events |= events_lost;
        let physical_root = physical_namespace_path(mods_root);
        for path in paths {
            if let Some(root) = affected_top_root(mods_root, path) {
                state.dirty_roots.insert(root);
                if state.dirty_roots.len() > MAX_SCOPED_DIRTY_ROOTS {
                    state.dirty_roots.clear();
                    state.dropped_events = true;
                    break;
                }
            } else if physical_root
                .as_ref()
                .ok()
                .zip(physical_namespace_path(path).ok())
                .is_none_or(|(root, path)| path == *root || !path.starts_with(root))
            {
                // Importer/settings changes sit outside Mods and can alter the
                // effective runtime roots. A root-only event is equally
                // ambiguous because it may summarize unknown descendant work.
                state.dropped_events = true;
            }
        }
    }

    pub(crate) fn end_authority_session(
        &self,
        game_id: &str,
        watcher_session: u64,
        mods_root: &Path,
    ) {
        let mut authority = lock(&self.authority);
        if let Some(state) = authority.get_mut(game_id) {
            if state.watcher_session == watcher_session
                && state.root_key == authority_root_key(mods_root)
            {
                state.event_generation = state.event_generation.saturating_add(1);
                state.dropped_events = true;
                state.coverage_ended = true;
            }
        }
    }

    pub(crate) fn authority_catch_up(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> AuthorityCatchUp {
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let authority = lock(&self.authority);
        let Some(state) = authority.get(game_id) else {
            return AuthorityCatchUp::Full {
                observed_generation: 0,
            };
        };
        let observed_generation = state.event_generation;
        if state.watcher_session != watcher_session
            || state.root_key != authority_root_key(mods_root)
            || root_identity.is_none()
            || state.root_identity != root_identity
            || !state.trusted
            || !state.coverage_is_valid()
            || state.dropped_events
        {
            return AuthorityCatchUp::Full {
                observed_generation,
            };
        }
        if state.dirty_roots.is_empty() {
            return AuthorityCatchUp::Clean {
                reconcile_revision: state.reconcile_revision,
                observed_generation,
            };
        }
        AuthorityCatchUp::Scoped {
            changed_paths: state
                .dirty_roots
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            observed_generation,
        }
    }

    pub(crate) fn authority_event_generation(
        &self,
        game_id: &str,
        watcher_session: u64,
    ) -> Option<u64> {
        lock(&self.authority)
            .get(game_id)
            .filter(|state| state.watcher_session == watcher_session)
            .map(|state| state.event_generation)
    }

    /// Accepts a reconcile as authority only if no watcher observation arrived
    /// after its input snapshot. Newer evidence remains dirty for the next
    /// batch instead of being accidentally acknowledged.
    pub(crate) fn mark_authority_reconciled(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
        observed_generation: u64,
        result: &DiskReconcileResult,
        changed_paths: &[String],
    ) -> bool {
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let games = lock(&self.games);
        if games
            .get(game_id)
            .and_then(|game| game.last_result.as_ref())
            .is_none_or(|latest| latest.reconcile_revision != result.reconcile_revision)
        {
            return false;
        }
        let mut authority = lock(&self.authority);
        let Some(state) = authority.get_mut(game_id) else {
            return false;
        };
        if state.watcher_session != watcher_session
            || state.event_generation != observed_generation
            || state.root_key != authority_root_key(mods_root)
            || root_identity.is_none()
            || state.root_identity != root_identity
            || !result.status.applied()
            || !state.coverage_is_valid()
            || result.reconcile_revision < state.reconcile_revision
        {
            return false;
        }

        match result.scan_scope {
            DiskReconcileScanScope::Full => {
                state.dirty_roots.clear();
                state.dropped_events = false;
            }
            DiskReconcileScanScope::Scoped | DiskReconcileScanScope::ThumbnailOnly => {
                for changed_path in changed_paths {
                    if let Some(root) = affected_top_root(mods_root, Path::new(changed_path)) {
                        state.dirty_roots.remove(&root);
                    }
                }
            }
            DiskReconcileScanScope::None => {}
        }
        state.reconcile_revision = result.reconcile_revision;
        state.trusted = true;
        self.projection_wakeup(game_id).notify_one();
        if let Some(gate) = lock(&self.initial_recovery).get(game_id).cloned() {
            let mut core = lock(&gate.state);
            if core.core_root_identity.is_none()
                && matches!(&core.status,
                InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(result)) if result.status.applied())
            {
                core.core_root_identity = state.root_identity.clone();
            }
        }
        true
    }

    pub(crate) fn authoritative_result(&self, game_id: &str) -> Option<DiskReconcileResult> {
        lock(&self.games)
            .get(game_id)
            .and_then(|state| state.last_result.clone())
    }

    pub(crate) fn clean_authoritative_result(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> Option<DiskReconcileResult> {
        let (reconcile_revision, observed_generation) =
            match self.authority_catch_up(game_id, mods_root, watcher_session) {
                AuthorityCatchUp::Clean {
                    reconcile_revision,
                    observed_generation,
                } => (reconcile_revision, observed_generation),
                AuthorityCatchUp::Scoped { .. } | AuthorityCatchUp::Full { .. } => return None,
            };
        let mut result = self.authoritative_result(game_id)?;
        if !result.status.applied() || result.reconcile_revision != reconcile_revision {
            return None;
        }
        if !matches!(
            self.authority_catch_up(game_id, mods_root, watcher_session),
            AuthorityCatchUp::Clean {
                reconcile_revision: current_revision,
                observed_generation: current_generation,
            } if current_revision == reconcile_revision && current_generation == observed_generation
        ) {
            return None;
        }
        result.scan_scope = DiskReconcileScanScope::None;
        Some(result)
    }
}
