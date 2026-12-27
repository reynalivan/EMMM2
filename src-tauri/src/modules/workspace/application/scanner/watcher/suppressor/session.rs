use crate::shared::path_key::exact_location_key_for_path as rename_location_key;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct WatcherSession {
    generation: u64,
    pub(super) binding: WatcherBinding,
    identity_cache_validity: Arc<AtomicBool>,
    work_wake: Arc<tokio::sync::Notify>,
}

/// Filesystem evidence only; capturing a binding never creates a live session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WatcherBinding {
    canonical_root: String,
    canonical_runtime_config: Option<String>,
    pub(super) root_path: PathBuf,
    pub(crate) root_identity: Option<String>,
    runtime_parent_identity: Option<String>,
}

impl WatcherBinding {
    pub(crate) fn capture(root: &Path, runtime_config_path: Option<&Path>) -> Self {
        Self {
            canonical_root: rename_location_key(root),
            canonical_runtime_config: runtime_config_path.map(rename_location_key),
            root_path: root.to_path_buf(),
            root_identity: crate::platform::fs::file_utils::filesystem_identity(root),
            runtime_parent_identity: runtime_config_path
                .and_then(Path::parent)
                .and_then(crate::platform::fs::file_utils::filesystem_identity),
        }
    }

    pub(crate) fn has_full_coverage_identities(&self) -> bool {
        self.root_identity.is_some()
            && (self.canonical_runtime_config.is_none() || self.runtime_parent_identity.is_some())
    }

    pub(crate) fn matches_coverage(&self, evidence: &Self) -> bool {
        evidence.has_full_coverage_identities()
            && self.canonical_root == evidence.canonical_root
            && self.canonical_runtime_config == evidence.canonical_runtime_config
            && self.root_identity == evidence.root_identity
            && self.runtime_parent_identity == evidence.runtime_parent_identity
    }
}

impl PartialEq for WatcherSession {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation && self.binding == other.binding
    }
}

impl Eq for WatcherSession {}

impl WatcherSession {
    pub(crate) fn new_with_runtime_config(
        generation: u64,
        root: &Path,
        runtime_config_path: Option<&Path>,
    ) -> Self {
        Self {
            generation,
            binding: WatcherBinding::capture(root, runtime_config_path),
            identity_cache_validity: Arc::new(AtomicBool::new(true)),
            work_wake: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn identity_cache_validity(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.identity_cache_validity)
    }

    /// Signal the resource's single receiver; dirty generations remain the demand.
    pub(crate) fn request_work(&self) {
        self.work_wake.notify_one();
    }

    pub(crate) async fn wait_for_work(&self) {
        self.work_wake.notified().await;
    }

    pub(crate) fn covers_root(&self, root: &Path) -> bool {
        self.binding.canonical_root == rename_location_key(root)
    }

    pub(crate) fn covers(&self, root: &Path, runtime_config_path: Option<&Path>) -> bool {
        self.covers_root(root)
            && self.binding.canonical_runtime_config == runtime_config_path.map(rename_location_key)
            && self.runtime_parent_matches(runtime_config_path)
    }

    pub(crate) fn runtime_parent_matches(&self, runtime_config_path: Option<&Path>) -> bool {
        match runtime_config_path {
            None => self.binding.runtime_parent_identity.is_none(),
            Some(path) => {
                self.binding.runtime_parent_identity.is_some()
                    && self.binding.runtime_parent_identity
                        == path
                            .parent()
                            .and_then(crate::platform::fs::file_utils::filesystem_identity)
            }
        }
    }

    pub(crate) fn matches_current_binding(
        &self,
        root: &Path,
        runtime_config: Option<&Path>,
    ) -> bool {
        let evidence = WatcherBinding::capture(root, runtime_config);
        self.binding.root_path == evidence.root_path && self.matches_binding_evidence(&evidence)
    }

    pub(crate) fn matches_binding_evidence(&self, evidence: &WatcherBinding) -> bool {
        self.binding.matches_coverage(evidence)
            && self.identity_cache_validity.load(Ordering::Acquire)
    }
}
