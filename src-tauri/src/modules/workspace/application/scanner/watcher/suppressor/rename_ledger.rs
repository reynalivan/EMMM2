use super::session::WatcherSession;
use crate::shared::path_key::exact_location_key_for_path as rename_location_key;
use crate::shared::sync::lock;
use notify::event::{ModifyKind, RenameMode};
use notify::EventKind;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub(super) type UnprovenRenameObserver = Arc<dyn Fn(&[PathBuf], bool) + Send + Sync>;

#[derive(Clone, Debug)]
pub(crate) struct ExpectedRenameEcho {
    pub(crate) old_path: PathBuf,
    pub(crate) new_path: PathBuf,
    pub(crate) expected_identity: String,
}

#[derive(Clone, Debug)]
pub(crate) struct TrustedWatcherMutationEvidence {
    pub(super) id: u64,
    pub(super) game_id: String,
    pub(super) owner: WatcherSession,
}

pub(super) struct PendingRenameEcho {
    pub(super) evidence_id: u64,
    pub(super) game_id: String,
    pub(super) owner: WatcherSession,
    pub(super) old_key: String,
    pub(super) new_key: String,
    pub(super) expected_identity: String,
    pub(super) old_path: PathBuf,
    pub(super) new_path: PathBuf,
    pub(super) committed: bool,
    pub(super) saw_old_path: bool,
    pub(super) saw_new_path: bool,
    pub(super) expires_at: Instant,
    pub(super) on_unproven: Option<UnprovenRenameObserver>,
}

impl PendingRenameEcho {
    pub(super) fn belongs_to(&self, evidence: &TrustedWatcherMutationEvidence) -> bool {
        self.evidence_id == evidence.id
            && self.game_id == evidence.game_id
            && self.owner == evidence.owner
    }

    pub(super) fn completed(&self) -> bool {
        self.saw_old_path && self.saw_new_path
    }
}

#[derive(Default)]
pub(super) struct RenameEchoLedger {
    pub(super) edges: Vec<PendingRenameEcho>,
    pub(super) expiry_worker_running: bool,
}

pub(super) enum RenameObservation {
    Both { old_key: String, new_key: String },
    Old(String),
    New(String),
    Either(String),
}

impl RenameObservation {
    pub(super) fn from_event(kind: &EventKind, paths: &[PathBuf]) -> Option<Self> {
        match kind {
            EventKind::Modify(ModifyKind::Name(RenameMode::Both | RenameMode::Any))
                if paths.len() == 2 =>
            {
                Some(Self::Both {
                    old_key: rename_location_key(&paths[0]),
                    new_key: rename_location_key(&paths[1]),
                })
            }
            EventKind::Modify(ModifyKind::Name(RenameMode::From)) if paths.len() == 1 => {
                Some(Self::Old(rename_location_key(&paths[0])))
            }
            EventKind::Modify(ModifyKind::Name(RenameMode::To)) if paths.len() == 1 => {
                Some(Self::New(rename_location_key(&paths[0])))
            }
            EventKind::Modify(ModifyKind::Name(RenameMode::Any)) if paths.len() == 1 => {
                Some(Self::Either(rename_location_key(&paths[0])))
            }
            _ => None,
        }
    }

    pub(super) fn matches(&self, edge: &PendingRenameEcho) -> bool {
        if !self.matches_locations(edge) {
            return false;
        }
        match self {
            Self::Both { .. } => !edge.saw_old_path && !edge.saw_new_path,
            Self::Old(_) => !edge.saw_old_path,
            Self::New(_) => !edge.saw_new_path,
            Self::Either(key) => {
                (!edge.saw_old_path && edge.old_key == *key)
                    || (!edge.saw_new_path && edge.new_key == *key)
            }
        }
    }

    pub(super) fn matches_locations(&self, edge: &PendingRenameEcho) -> bool {
        match self {
            Self::Both { old_key, new_key } => edge.old_key == *old_key && edge.new_key == *new_key,
            Self::Old(key) => edge.old_key == *key,
            Self::New(key) => edge.new_key == *key,
            Self::Either(key) => edge.old_key == *key || edge.new_key == *key,
        }
    }

    pub(super) fn record(self, edge: &mut PendingRenameEcho) {
        match self {
            Self::Both { .. } => {
                edge.saw_old_path = true;
                edge.saw_new_path = true;
            }
            Self::Old(_) => edge.saw_old_path = true,
            Self::New(_) => edge.saw_new_path = true,
            Self::Either(key) => {
                edge.saw_old_path |= edge.old_key == key;
                edge.saw_new_path |= edge.new_key == key;
            }
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum LineageProof {
    Verified,
    Pending,
    Unproven,
}

pub(super) fn lineage_proof_with_root(
    edges: &[PendingRenameEcho],
    index: usize,
    cached_root_matches: Option<bool>,
) -> LineageProof {
    let first = &edges[index];
    let root_matches = cached_root_matches.unwrap_or_else(|| {
        first.owner.binding.root_identity.is_some()
            && crate::platform::fs::file_utils::filesystem_identity(&first.owner.binding.root_path)
                == first.owner.binding.root_identity
    });
    if !root_matches {
        return LineageProof::Unproven;
    }
    let mut participants = vec![(first.expected_identity.as_str(), first.old_path.clone())];
    let mut planned = false;
    let mut checked_locations = HashSet::new();
    for edge in edges
        .iter()
        .skip(index)
        .filter(|edge| edge.game_id == first.game_id && edge.owner == first.owner)
    {
        let participant = participants
            .iter()
            .position(|(identity, _)| *identity == edge.expected_identity);
        if let Some(participant) = participant {
            if rename_location_key(&participants[participant].1) != edge.old_key {
                return LineageProof::Unproven;
            }
        } else if participants
            .iter()
            .any(|(_, endpoint)| endpoint.starts_with(&edge.old_path))
        {
            participants.push((edge.expected_identity.as_str(), edge.old_path.clone()));
        } else {
            continue;
        }
        planned |= !edge.committed;
        for (key, path) in [
            (&edge.old_key, &edge.old_path),
            (&edge.new_key, &edge.new_path),
        ] {
            if !checked_locations.insert((edge.expected_identity.as_str(), key)) {
                continue;
            }
            match path.try_exists() {
                Ok(false) => {}
                Ok(true)
                    if crate::platform::fs::file_utils::filesystem_identity(path).as_deref()
                        == Some(edge.expected_identity.as_str()) => {}
                _ => return LineageProof::Unproven,
            }
        }
        for (_, endpoint) in &mut participants {
            if let Ok(suffix) = endpoint.strip_prefix(&edge.old_path) {
                *endpoint = edge.new_path.join(suffix);
            }
        }
    }
    if planned {
        return LineageProof::Pending;
    }
    if participants.iter().all(|(identity, endpoint)| {
        crate::platform::fs::file_utils::filesystem_identity(endpoint).as_deref() == Some(*identity)
    }) {
        LineageProof::Verified
    } else {
        LineageProof::Unproven
    }
}

pub(super) fn lineage_proof(edges: &[PendingRenameEcho], index: usize) -> LineageProof {
    lineage_proof_with_root(edges, index, None)
}

pub(super) fn observed_paths_match_identity(paths: &[PathBuf], expected_identity: &str) -> bool {
    paths.iter().all(|path| match path.try_exists() {
        Ok(false) => true,
        Ok(true) => {
            crate::platform::fs::file_utils::filesystem_identity(path).as_deref()
                == Some(expected_identity)
        }
        Err(_) => false,
    })
}

pub(super) fn record_folded_rename(
    edges: &mut [PendingRenameEcho],
    game_id: &str,
    owner: &WatcherSession,
    observation: &RenameObservation,
    paths: &[PathBuf],
    observer: &UnprovenRenameObserver,
) -> bool {
    let RenameObservation::Both { old_key, new_key } = observation else {
        return false;
    };
    for start in 0..edges.len() {
        let first = &edges[start];
        if first.game_id != game_id
            || first.owner != *owner
            || first.old_key != *old_key
            || !observed_paths_match_identity(paths, &first.expected_identity)
        {
            continue;
        }
        let proof = lineage_proof(edges, start);
        if proof == LineageProof::Unproven {
            continue;
        }
        let mut endpoint = old_key.as_str();
        let mut chain = Vec::new();
        let mut covered = 0;
        for (index, edge) in edges.iter().enumerate().skip(start) {
            if edge.expected_identity != first.expected_identity {
                continue;
            }
            if edge.game_id != game_id || edge.owner != *owner || edge.old_key != endpoint {
                break;
            }
            chain.push(index);
            endpoint = &edge.new_key;
            if endpoint == new_key {
                covered = chain.len();
            }
        }
        if covered < 2 {
            continue;
        }
        for index in chain.into_iter().take(covered) {
            edges[index].saw_old_path = true;
            edges[index].saw_new_path = true;
            edges[index].on_unproven =
                (proof == LineageProof::Pending).then(|| Arc::clone(observer));
        }
        return true;
    }
    false
}

pub(super) fn release_unproven(
    edges: Vec<PendingRenameEcho>,
    repair: &Mutex<RepairLedger>,
    coverage_lost: bool,
) {
    if edges.is_empty() {
        return;
    }
    let mut callbacks = Vec::new();
    let mut work_owners = Vec::new();
    {
        let mut ledger = lock(repair);
        for edge in edges {
            let unresolved = !edge.committed || !edge.completed() || edge.on_unproven.is_some();
            if unresolved {
                if ledger.owner.as_ref() == Some(&edge.owner) {
                    ledger.dropped_generation = ledger.dropped_generation.saturating_add(1);
                }
                if let Some(observer) = edge.on_unproven {
                    callbacks.push((observer, vec![edge.old_path, edge.new_path]));
                }
                if !work_owners.contains(&edge.owner) {
                    work_owners.push(edge.owner);
                }
            }
        }
    }
    for (observer, paths) in callbacks {
        observer(&paths, coverage_lost);
    }
    for owner in work_owners {
        owner.request_work();
    }
}

#[cfg(test)]
pub(super) fn expire_edges(ledger: &Mutex<RenameEchoLedger>, repair: &Mutex<RepairLedger>) {
    expire_edges_with_flag(ledger, repair, None);
}

pub(super) fn expire_edges_with_flag(
    ledger: &Mutex<RenameEchoLedger>,
    repair: &Mutex<RepairLedger>,
    has_expected_echoes: Option<&AtomicBool>,
) {
    if has_expected_echoes.is_some_and(|flag| !flag.load(Ordering::Acquire)) {
        return;
    }
    let now = Instant::now();
    let mut ledger = lock(ledger);
    let mut expired = Vec::new();
    if ledger.edges.iter().any(|edge| edge.expires_at <= now) {
        let mut kept = Vec::with_capacity(ledger.edges.len());
        for edge in ledger.edges.drain(..) {
            if edge.expires_at <= now {
                expired.push(edge);
            } else {
                kept.push(edge);
            }
        }
        ledger.edges = kept;
    }
    if let Some(flag) = has_expected_echoes {
        flag.store(!ledger.edges.is_empty(), Ordering::Release);
    }
    drop(ledger);
    release_unproven(expired, repair, true);
}

#[derive(Clone, Debug)]
pub(crate) struct WatcherRepairEvidence {
    pub(super) owner: WatcherSession,
    pub(super) through_generation: u64,
}

#[derive(Default)]
pub(super) struct RepairLedger {
    pub(super) owner: Option<WatcherSession>,
    pub(super) dropped_generation: u64,
    pub(super) repaired_generation: u64,
}
