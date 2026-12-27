//! Watcher suppression.
//!
//! Two mechanisms:
//! - **Blanket** (`SuppressionGuard`): drops every event while held. For broad
//!   operations (deep scan, archive extraction) whose
//!   write set is unknown up front. Self-healing: those flows end with a full
//!   reconcile that re-reads disk anyway.
//! - **Path-scoped** (`PathSuppressionGuard`): drops only events under the
//!   registered paths, matched by identity key — so registering either the
//!   enabled or DISABLED spelling covers both sides of a toggle rename.
//!   Trusted rename echoes may be consumed only with session-, path-, and
//!   filesystem-identity evidence; every other observation remains dirty.

use crate::shared::path_key::exact_location_key_for_path as rename_location_key;
use crate::shared::sync::lock;
#[cfg(test)]
use notify::event::{ModifyKind, RenameMode};
use notify::EventKind;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TRUSTED_ECHO_TTL: Duration = Duration::from_secs(10);
const SCOPED_ECHO_TAIL_TTL: Duration = Duration::from_millis(2500);
const MAX_EXPECTED_RENAME_EDGES: usize = 8192;

mod rename_ledger;
mod session;

pub(crate) use session::WatcherBinding;

#[cfg(test)]
use rename_ledger::expire_edges;
use rename_ledger::{
    expire_edges_with_flag, lineage_proof, lineage_proof_with_root, observed_paths_match_identity,
    record_folded_rename, release_unproven, LineageProof, PendingRenameEcho, RenameEchoLedger,
    RenameObservation, RepairLedger, UnprovenRenameObserver,
};
pub(crate) use rename_ledger::{
    ExpectedRenameEcho, TrustedWatcherMutationEvidence, WatcherRepairEvidence,
};
pub use session::WatcherSession;

pub struct WatcherSuppressor {
    guard_depth: AtomicUsize,
    next_evidence_id: AtomicU64,
    repair: Arc<Mutex<RepairLedger>>,
    /// Canonical suppressed roots and the number of live guards using each.
    /// Duplicate registrations are folded so bulk mutations do not make every
    /// watcher event scan the same path repeatedly.
    scoped: Mutex<HashMap<String, usize>>,
    scoped_count: AtomicUsize,
    scoped_tails: Mutex<HashMap<String, Vec<(WatcherSession, Instant)>>>,
    scoped_tails_count: AtomicUsize,
    has_expected_echoes: Arc<AtomicBool>,
    expected_rename_echoes: Arc<Mutex<RenameEchoLedger>>,
}

impl WatcherSuppressor {
    pub fn new(suppressed: bool) -> Self {
        Self {
            guard_depth: AtomicUsize::new(usize::from(suppressed)),
            next_evidence_id: AtomicU64::new(0),
            repair: Arc::new(Mutex::new(RepairLedger::default())),
            scoped: Mutex::new(HashMap::new()),
            scoped_count: AtomicUsize::new(0),
            scoped_tails: Mutex::new(HashMap::new()),
            scoped_tails_count: AtomicUsize::new(0),
            has_expected_echoes: Arc::new(AtomicBool::new(false)),
            expected_rename_echoes: Arc::new(Mutex::new(RenameEchoLedger::default())),
        }
    }

    pub fn load(&self, ordering: Ordering) -> bool {
        self.guard_depth.load(ordering) > 0
    }

    pub(crate) fn begin_session(&self, session: &WatcherSession) {
        *lock(&self.repair) = RepairLedger {
            owner: Some(session.clone()),
            ..RepairLedger::default()
        };
    }

    pub(crate) fn invalidate_session(&self, session: &WatcherSession) {
        self.invalidate_rename_echoes(session);
        {
            let mut tails = lock(&self.scoped_tails);
            tails.retain(|_, owners| {
                owners.retain(|(owner, _)| owner != session);
                !owners.is_empty()
            });
            self.scoped_tails_count
                .store(tails.len(), Ordering::Release);
        }
        let mut repair = lock(&self.repair);
        if repair.owner.as_ref() == Some(session) {
            *repair = RepairLedger::default();
        }
    }

    pub(crate) fn mark_blanket_event_dropped(&self, session: &WatcherSession) {
        let mut repair = lock(&self.repair);
        if repair.owner.as_ref() == Some(session) {
            repair.dropped_generation = repair.dropped_generation.saturating_add(1);
        }
    }

    pub fn has_unrepaired_drops(&self) -> bool {
        let repair = lock(&self.repair);
        repair.dropped_generation > repair.repaired_generation
    }

    pub(crate) fn pending_repair(&self, session: &WatcherSession) -> Option<WatcherRepairEvidence> {
        let repair = lock(&self.repair);
        (repair.owner.as_ref() == Some(session)
            && repair.dropped_generation > repair.repaired_generation)
            .then(|| WatcherRepairEvidence {
                owner: session.clone(),
                through_generation: repair.dropped_generation,
            })
    }

    pub(crate) fn mark_repaired_through(&self, evidence: &WatcherRepairEvidence) -> bool {
        let mut repair = lock(&self.repair);
        if repair.owner.as_ref() != Some(&evidence.owner) {
            return false;
        }
        repair.repaired_generation = repair.repaired_generation.max(evidence.through_generation);
        true
    }

    /// Register paths the app is about to mutate. Events under them (in any
    /// prefix/case spelling) are dropped until the guard drops.
    pub fn suppress_paths(
        self: &Arc<Self>,
        paths: impl IntoIterator<Item = impl AsRef<Path>>,
    ) -> PathSuppressionGuard {
        let mut keys = paths
            .into_iter()
            .map(|path| crate::shared::path_key::canonical_path_key_for_path(path.as_ref()))
            .collect::<Vec<_>>();
        keys.sort_by_key(String::len);
        keys.dedup();
        let mut minimal_keys = Vec::with_capacity(keys.len());
        let mut minimal_set: HashSet<String> = HashSet::with_capacity(keys.len());
        for key in keys {
            let covered_by_parent = crate::shared::path_key::key_and_ancestors(&key)
                .skip(1)
                .any(|ancestor| minimal_set.contains(ancestor));
            if !covered_by_parent {
                minimal_set.insert(key.clone());
                minimal_keys.push(key);
            }
        }
        if !minimal_keys.is_empty() {
            let mut scoped = lock(&self.scoped);
            for key in &minimal_keys {
                *scoped.entry(key.clone()).or_insert(0) += 1;
            }
            self.scoped_count.store(scoped.len(), Ordering::Release);
        }
        PathSuppressionGuard {
            suppressor: self.clone(),
            keys: minimal_keys,
        }
    }

    /// Whether an event path falls under a live scoped registration.
    pub fn is_path_suppressed(&self, path: &Path) -> bool {
        if self.scoped_count.load(Ordering::Acquire) == 0 {
            return false;
        }
        let key = crate::shared::path_key::canonical_path_key_for_path(path);
        let scoped = lock(&self.scoped);
        let matched = crate::shared::path_key::key_and_ancestors(&key)
            .any(|candidate| scoped.contains_key(candidate));
        matched
    }

    pub(crate) fn commit_scoped_echoes(
        &self,
        owner: &WatcherSession,
        paths: impl IntoIterator<Item = impl AsRef<Path>>,
    ) {
        let now = Instant::now();
        let expires_at = now + SCOPED_ECHO_TAIL_TTL;
        let keys: Vec<String> = paths
            .into_iter()
            .map(|path| crate::shared::path_key::canonical_path_key_for_path(path.as_ref()))
            .collect();
        self.record_scoped_tail_keys(owner, &keys, now, expires_at);
    }

    fn record_scoped_tail_keys(
        &self,
        owner: &WatcherSession,
        keys: &[String],
        now: Instant,
        expires_at: Instant,
    ) {
        if keys.is_empty() {
            return;
        }
        let mut tails = lock(&self.scoped_tails);
        tails.retain(|_, owners| {
            owners.retain(|(_, expiry)| *expiry > now);
            !owners.is_empty()
        });
        let mut total_entries: usize = tails.values().map(Vec::len).sum();
        for key in keys {
            if let Some(owners) = tails.get_mut(key) {
                if let Some((_, existing_expiry)) = owners
                    .iter_mut()
                    .find(|(entry_owner, _)| entry_owner == owner)
                {
                    *existing_expiry = expires_at;
                } else {
                    owners.push((owner.clone(), expires_at));
                    total_entries += 1;
                }
            } else {
                tails.insert(key.clone(), vec![(owner.clone(), expires_at)]);
                total_entries += 1;
            }
        }
        if total_entries > MAX_EXPECTED_RENAME_EDGES {
            let to_evict = total_entries - MAX_EXPECTED_RENAME_EDGES;
            let mut ranked: Vec<(Instant, String, usize)> = tails
                .iter()
                .map(|(root, owners)| {
                    let oldest = owners
                        .iter()
                        .map(|(_, expiry)| *expiry)
                        .min()
                        .unwrap_or(now);
                    (oldest, root.clone(), owners.len())
                })
                .collect();
            ranked.sort_unstable_by_key(|(oldest, _, _)| *oldest);
            let mut evicted = 0usize;
            for (_, root, len) in ranked {
                if evicted >= to_evict {
                    break;
                }
                if tails.remove(&root).is_some() {
                    evicted = evicted.saturating_add(len);
                }
            }
        }
        self.scoped_tails_count
            .store(tails.len(), Ordering::Release);
    }

    fn matches_committed_scoped_tail(&self, owner: &WatcherSession, key: &str) -> bool {
        let tails = lock(&self.scoped_tails);
        if tails.is_empty() {
            return false;
        }
        let now = Instant::now();
        crate::shared::path_key::key_and_ancestors(key).any(|candidate| {
            tails.get(candidate).is_some_and(|owners| {
                owners
                    .iter()
                    .any(|(entry_owner, expires_at)| entry_owner == owner && *expires_at > now)
            })
        })
    }

    pub(crate) fn is_scoped_echo_suppressed(&self, owner: &WatcherSession, path: &Path) -> bool {
        if self.is_path_suppressed(path) {
            return true;
        }
        if self.scoped_tails_count.load(Ordering::Acquire) == 0 {
            return false;
        }
        let key = crate::shared::path_key::canonical_path_key_for_path(path);
        self.matches_committed_scoped_tail(owner, &key)
    }

    pub(crate) fn are_all_paths_committed_scoped_echo(
        &self,
        owner: &WatcherSession,
        paths: &[PathBuf],
    ) -> bool {
        if paths.is_empty() || self.scoped_tails_count.load(Ordering::Acquire) == 0 {
            return false;
        }
        let tails = lock(&self.scoped_tails);
        if tails.is_empty() {
            return false;
        }
        let now = Instant::now();
        paths.iter().all(|path| {
            let key = crate::shared::path_key::canonical_path_key_for_path(path);
            let matched = crate::shared::path_key::key_and_ancestors(&key).any(|candidate| {
                tails.get(candidate).is_some_and(|owners| {
                    owners
                        .iter()
                        .any(|(entry_owner, expires_at)| entry_owner == owner && *expires_at > now)
                })
            });
            matched
        })
    }

    pub(crate) fn expect_rename_echoes(
        &self,
        game_id: &str,
        owner: &WatcherSession,
        renames: impl IntoIterator<Item = ExpectedRenameEcho>,
    ) -> TrustedWatcherMutationEvidence {
        let id = self
            .next_evidence_id
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        expire_edges_with_flag(
            &self.expected_rename_echoes,
            &self.repair,
            Some(&self.has_expected_echoes),
        );
        let expires_at = Instant::now() + TRUSTED_ECHO_TTL;
        let mut ledger = lock(&self.expected_rename_echoes);
        let mut overflow = Vec::new();
        for rename in renames {
            let edge = PendingRenameEcho {
                evidence_id: id,
                game_id: game_id.to_string(),
                owner: owner.clone(),
                old_key: rename_location_key(&rename.old_path),
                new_key: rename_location_key(&rename.new_path),
                expected_identity: rename.expected_identity,
                old_path: rename.old_path,
                new_path: rename.new_path,
                committed: false,
                saw_old_path: false,
                saw_new_path: false,
                expires_at,
                on_unproven: None,
            };
            if ledger.edges.len() < MAX_EXPECTED_RENAME_EDGES {
                ledger.edges.push(edge);
            } else {
                overflow.push(edge);
            }
        }
        if !overflow.is_empty() {
            let mut kept = Vec::with_capacity(ledger.edges.len());
            for edge in ledger.edges.drain(..) {
                if edge.owner == *owner {
                    overflow.push(edge);
                } else {
                    kept.push(edge);
                }
            }
            ledger.edges = kept;
        }
        self.has_expected_echoes
            .store(!ledger.edges.is_empty(), Ordering::Release);
        let spawn_expiry = !ledger.expiry_worker_running && !ledger.edges.is_empty();
        if spawn_expiry {
            ledger.expiry_worker_running = true;
        }
        drop(ledger);
        release_unproven(overflow, &self.repair, true);
        if spawn_expiry {
            let ledger = Arc::clone(&self.expected_rename_echoes);
            let repair = Arc::clone(&self.repair);
            let has_expected_echoes = Arc::clone(&self.has_expected_echoes);
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move {
                    loop {
                        let deadline = {
                            let mut pending = lock(&ledger);
                            let deadline = pending.edges.iter().map(|edge| edge.expires_at).min();
                            if deadline.is_none() {
                                pending.expiry_worker_running = false;
                            }
                            deadline
                        };
                        let Some(deadline) = deadline else {
                            break;
                        };
                        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                        expire_edges_with_flag(&ledger, &repair, Some(&has_expected_echoes));
                    }
                });
            } else {
                lock(&ledger).expiry_worker_running = false;
            }
        }
        TrustedWatcherMutationEvidence {
            id,
            game_id: game_id.to_string(),
            owner: owner.clone(),
        }
    }

    pub(crate) fn discard_expected_rename_echoes(&self, evidence: &TrustedWatcherMutationEvidence) {
        self.remove_rename_echoes(|edge| edge.belongs_to(evidence), false);
    }

    #[cfg(feature = "watcher-verification")]
    pub(crate) fn verification_echo_observed(
        &self,
        evidence: &TrustedWatcherMutationEvidence,
    ) -> bool {
        lock(&self.expected_rename_echoes)
            .edges
            .iter()
            .any(|edge| edge.belongs_to(evidence) && edge.on_unproven.is_some())
    }

    #[cfg(feature = "watcher-verification")]
    pub(crate) fn verification_echo_deadline(
        &self,
        evidence: &TrustedWatcherMutationEvidence,
    ) -> Option<Instant> {
        lock(&self.expected_rename_echoes)
            .edges
            .iter()
            .filter(|edge| edge.belongs_to(evidence))
            .map(|edge| edge.expires_at)
            .min()
    }

    pub(crate) fn retain_expected_rename_echoes<'a>(
        &self,
        evidence: &TrustedWatcherMutationEvidence,
        renames: impl IntoIterator<Item = (&'a Path, &'a Path)>,
    ) {
        let retained = renames
            .into_iter()
            .map(|(old_path, new_path)| {
                (rename_location_key(old_path), rename_location_key(new_path))
            })
            .collect::<HashSet<_>>();
        self.remove_rename_echoes(
            |edge| {
                edge.belongs_to(evidence)
                    && !retained.contains(&(edge.old_key.clone(), edge.new_key.clone()))
            },
            false,
        );
    }

    fn remove_rename_echoes(
        &self,
        remove: impl Fn(&PendingRenameEcho) -> bool,
        coverage_lost: bool,
    ) {
        if !self.has_expected_echoes.load(Ordering::Acquire) {
            return;
        }
        let mut ledger = lock(&self.expected_rename_echoes);
        let mut removed = Vec::new();
        let mut kept = Vec::with_capacity(ledger.edges.len());
        for edge in ledger.edges.drain(..) {
            if remove(&edge) {
                removed.push(edge);
            } else {
                kept.push(edge);
            }
        }
        ledger.edges = kept;
        self.has_expected_echoes
            .store(!ledger.edges.is_empty(), Ordering::Release);
        drop(ledger);
        release_unproven(removed, &self.repair, coverage_lost);
        self.settle_deferred_echoes();
    }

    /// Called only after storage verification and durable DiskCommitted.
    pub(crate) fn commit_expected_rename_echoes(
        &self,
        evidence: &TrustedWatcherMutationEvidence,
    ) -> bool {
        expire_edges_with_flag(
            &self.expected_rename_echoes,
            &self.repair,
            Some(&self.has_expected_echoes),
        );
        let mut ledger = lock(&self.expected_rename_echoes);
        let root_matches = evidence.owner.binding.root_identity.is_some()
            && crate::platform::fs::file_utils::filesystem_identity(
                &evidence.owner.binding.root_path,
            ) == evidence.owner.binding.root_identity;
        let mut found = false;
        for edge in &mut ledger.edges {
            if edge.belongs_to(evidence) {
                edge.committed = true;
                found = true;
            }
        }
        let verified = found
            && root_matches
            && ledger
                .edges
                .iter()
                .enumerate()
                .filter(|(_, edge)| edge.belongs_to(evidence))
                .all(|(index, _)| {
                    lineage_proof_with_root(&ledger.edges, index, Some(root_matches))
                        == LineageProof::Verified
                });
        if !verified {
            drop(ledger);
            self.discard_expected_rename_echoes(evidence);
            return false;
        }
        drop(ledger);
        self.settle_deferred_echoes();
        true
    }

    fn settle_deferred_echoes(&self) {
        if !self.has_expected_echoes.load(Ordering::Acquire) {
            return;
        }
        let mut ledger = lock(&self.expected_rename_echoes);
        let mut failed_callbacks = Vec::new();
        for index in 0..ledger.edges.len() {
            if ledger.edges[index].on_unproven.is_none() {
                continue;
            }
            match lineage_proof(&ledger.edges, index) {
                LineageProof::Verified => {
                    ledger.edges[index].on_unproven = None;
                }
                LineageProof::Pending => {}
                LineageProof::Unproven => {
                    let edge = &mut ledger.edges[index];
                    if let Some(observer) = edge.on_unproven.take() {
                        failed_callbacks
                            .push((observer, vec![edge.old_path.clone(), edge.new_path.clone()]));
                    }
                }
            }
        }
        drop(ledger);
        for (observer, paths) in failed_callbacks {
            observer(&paths, false);
        }
    }

    pub(crate) fn expected_echo_watermark(&self) -> u64 {
        self.next_evidence_id.load(Ordering::Acquire)
    }

    /// The caller has verified a disk snapshot and continuity through this watermark.
    pub(crate) fn mark_rename_echoes_reconciled_through(
        &self,
        owner: &WatcherSession,
        watermark: u64,
    ) {
        let mut ledger = lock(&self.expected_rename_echoes);
        let mut unresolved_identities = ledger
            .edges
            .iter()
            .filter(|edge| {
                edge.owner == *owner
                    && (!edge.committed || !edge.completed() || edge.on_unproven.is_some())
            })
            .map(|edge| (edge.game_id.clone(), edge.expected_identity.clone()))
            .collect::<HashSet<_>>();
        // Retain ancestor evidence while an outstanding child echo still needs
        // its path rewrite, even when the parent's own echo was consumed.
        let mut identities_by_location: HashMap<(String, String), HashSet<String>> = HashMap::new();
        let mut locations_by_identity: HashMap<(String, String), HashSet<PathBuf>> = HashMap::new();
        for edge in ledger.edges.iter().filter(|edge| edge.owner == *owner) {
            for (key, path) in [
                (&edge.old_key, &edge.old_path),
                (&edge.new_key, &edge.new_path),
            ] {
                identities_by_location
                    .entry((edge.game_id.clone(), key.clone()))
                    .or_default()
                    .insert(edge.expected_identity.clone());
                locations_by_identity
                    .entry((edge.game_id.clone(), edge.expected_identity.clone()))
                    .or_default()
                    .insert(path.clone());
            }
        }
        let mut pending = unresolved_identities.iter().cloned().collect::<Vec<_>>();
        while let Some((game_id, identity)) = pending.pop() {
            let Some(paths) = locations_by_identity.get(&(game_id.clone(), identity)) else {
                continue;
            };
            for path in paths {
                for ancestor in path.ancestors().skip(1) {
                    let Some(identities) = identities_by_location
                        .get(&(game_id.clone(), rename_location_key(ancestor)))
                    else {
                        continue;
                    };
                    for identity in identities {
                        let participant = (game_id.clone(), identity.clone());
                        if unresolved_identities.insert(participant.clone()) {
                            pending.push(participant);
                        }
                    }
                }
            }
        }
        ledger.edges.retain(|edge| {
            edge.owner != *owner
                || edge.evidence_id > watermark
                || unresolved_identities
                    .contains(&(edge.game_id.clone(), edge.expected_identity.clone()))
        });
        self.has_expected_echoes
            .store(!ledger.edges.is_empty(), Ordering::Release);
    }

    /// Holds early authority observations until their operation supplies disk proof.
    pub(crate) fn observe_expected_rename_echo(
        &self,
        game_id: &str,
        owner: &WatcherSession,
        kind: &EventKind,
        paths: &[PathBuf],
        on_unproven: UnprovenRenameObserver,
    ) -> bool {
        self.consume_rename_echo(game_id, owner, kind, paths, Some(on_unproven))
            || self.committed_rename_echo_matches(Some(game_id), owner, kind, paths)
    }

    /// Only durable identity-proven echoes may bypass delivery; pending edges
    /// still reach reconciliation in case their operation fails or rolls back.
    pub(crate) fn is_committed_rename_echo(
        &self,
        owner: &WatcherSession,
        kind: &EventKind,
        paths: &[PathBuf],
    ) -> bool {
        self.committed_rename_echo_matches(None, owner, kind, paths)
    }

    fn committed_rename_echo_matches(
        &self,
        game_id: Option<&str>,
        owner: &WatcherSession,
        kind: &EventKind,
        paths: &[PathBuf],
    ) -> bool {
        if !self.has_expected_echoes.load(Ordering::Acquire) {
            return false;
        }
        expire_edges_with_flag(
            &self.expected_rename_echoes,
            &self.repair,
            Some(&self.has_expected_echoes),
        );
        if !self.has_expected_echoes.load(Ordering::Acquire) {
            return false;
        }
        let Some(observation) = RenameObservation::from_event(kind, paths) else {
            return false;
        };
        let ledger = lock(&self.expected_rename_echoes);
        if ledger.edges.is_empty() {
            return false;
        }
        let root_matches = owner.binding.root_identity.is_some()
            && crate::platform::fs::file_utils::filesystem_identity(&owner.binding.root_path)
                == owner.binding.root_identity;
        if !root_matches {
            return false;
        }
        ledger.edges.iter().enumerate().any(|(index, edge)| {
            edge.owner == *owner
                && game_id.is_none_or(|game_id| edge.game_id == game_id)
                && observation.matches_locations(edge)
                && observed_paths_match_identity(paths, &edge.expected_identity)
                && lineage_proof_with_root(&ledger.edges, index, Some(root_matches))
                    == LineageProof::Verified
        })
    }

    #[cfg(test)]
    pub(crate) fn consume_expected_rename_echo(
        &self,
        game_id: &str,
        owner: &WatcherSession,
        kind: &EventKind,
        paths: &[PathBuf],
    ) -> bool {
        self.consume_rename_echo(game_id, owner, kind, paths, None)
    }

    fn consume_rename_echo(
        &self,
        game_id: &str,
        owner: &WatcherSession,
        kind: &EventKind,
        paths: &[PathBuf],
        on_unproven: Option<UnprovenRenameObserver>,
    ) -> bool {
        if !self.has_expected_echoes.load(Ordering::Acquire) {
            return false;
        }
        expire_edges_with_flag(
            &self.expected_rename_echoes,
            &self.repair,
            Some(&self.has_expected_echoes),
        );
        if !self.has_expected_echoes.load(Ordering::Acquire) {
            return false;
        }
        let Some(observation) = RenameObservation::from_event(kind, paths) else {
            return false;
        };
        let mut ledger = lock(&self.expected_rename_echoes);
        if on_unproven.as_ref().is_some_and(|observer| {
            record_folded_rename(
                &mut ledger.edges,
                game_id,
                owner,
                &observation,
                paths,
                observer,
            )
        }) {
            return true;
        }
        let Some(index) = ledger.edges.iter().position(|edge| {
            edge.game_id == game_id
                && edge.owner == *owner
                && (observation.matches(edge)
                    // A stitched observation can supply the missing half of an
                    // earlier split event; it still needs the full native proof.
                    || (on_unproven.is_some()
                        && matches!(observation, RenameObservation::Both { .. })
                        && !edge.completed()
                        && observation.matches_locations(edge)))
        }) else {
            return false;
        };
        let expected_identity = &ledger.edges[index].expected_identity;
        if !observed_paths_match_identity(paths, expected_identity) {
            return false;
        }
        match lineage_proof(&ledger.edges, index) {
            LineageProof::Unproven => return false,
            LineageProof::Pending => {
                let Some(observer) = on_unproven else {
                    return false;
                };
                ledger.edges[index].on_unproven = Some(observer);
            }
            LineageProof::Verified => {}
        }
        observation.record(&mut ledger.edges[index]);
        true
    }

    pub(crate) fn invalidate_rename_echoes(&self, owner: &WatcherSession) {
        self.remove_rename_echoes(|edge| edge.owner == *owner, true);
    }

    fn release_scoped(&self, keys: &[String]) {
        let mut scoped = lock(&self.scoped);
        for key in keys {
            let Some(ref_count) = scoped.get_mut(key) else {
                continue;
            };
            *ref_count = ref_count.saturating_sub(1);
            if *ref_count == 0 {
                scoped.remove(key);
            }
        }
        self.scoped_count.store(scoped.len(), Ordering::Release);
    }

    fn wake_after_suppression(&self) {
        let owner = lock(&self.repair).owner.clone();
        if let Some(owner) = owner {
            owner.request_work();
        }
    }

    fn increment(&self) {
        self.guard_depth.fetch_add(1, Ordering::AcqRel);
    }

    fn decrement(&self) {
        let _ = self
            .guard_depth
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                Some(current.saturating_sub(1))
            });
    }
}

pub struct SuppressionGuard {
    suppressor: Arc<WatcherSuppressor>,
}

impl SuppressionGuard {
    pub fn new(suppressor: &Arc<WatcherSuppressor>) -> Self {
        suppressor.increment();
        Self {
            suppressor: suppressor.clone(),
        }
    }
}

impl Drop for SuppressionGuard {
    fn drop(&mut self) {
        self.suppressor.decrement();
        if !self.suppressor.load(Ordering::Acquire) {
            self.suppressor.wake_after_suppression();
        }
    }
}

pub struct PathSuppressionGuard {
    suppressor: Arc<WatcherSuppressor>,
    keys: Vec<String>,
}

impl Drop for PathSuppressionGuard {
    fn drop(&mut self) {
        self.suppressor.release_scoped(&self.keys);
        self.suppressor.wake_after_suppression();
    }
}

#[cfg(test)]
mod tests;
