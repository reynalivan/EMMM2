//! Unified identity-pinned, namespace-proven directory rename primitive.
//!
//! Shared by single-mod toggle, bulk toggle, object switch, and collection
//! apply so every rename path enforces identical identity, parent-handle,
//! no-overwrite, and retry-budget invariants.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::platform::fs::file_utils::FilesystemNamespaceProof;
use crate::platform::fs::rename::rename_pinned_with_identity;
use crate::platform::fs::retry::{blocking_error, RetryBudget};

#[derive(Debug, Clone)]
pub struct PinnedRenamePlan {
    old_path: PathBuf,
    new_path: PathBuf,
    expected_identity: String,
    expected_parent_identity: Option<String>,
    namespace_proof: Option<Arc<FilesystemNamespaceProof>>,
}

impl PinnedRenamePlan {
    pub fn new(
        old_path: PathBuf,
        new_path: PathBuf,
        expected_identity: String,
        expected_parent_identity: Option<String>,
    ) -> Self {
        Self {
            old_path,
            new_path,
            expected_identity,
            expected_parent_identity,
            namespace_proof: None,
        }
    }

    pub(crate) fn set_namespace_proof(&mut self, proof: Arc<FilesystemNamespaceProof>) {
        self.namespace_proof = Some(proof);
    }

    pub(crate) fn namespace_proof(&self) -> Option<&Arc<FilesystemNamespaceProof>> {
        self.namespace_proof.as_ref()
    }

    pub fn old_path(&self) -> &Path {
        &self.old_path
    }

    pub fn new_path(&self) -> &Path {
        &self.new_path
    }

    pub fn expected_identity(&self) -> &str {
        &self.expected_identity
    }

    pub fn expected_parent_identity(&self) -> Option<&str> {
        self.expected_parent_identity.as_deref()
    }

    pub fn rebase_paths(&mut self, rewrites: &[(PathBuf, PathBuf)]) {
        self.old_path = crate::shared::path_key::rebase_path(self.old_path.clone(), rewrites);
        self.new_path = crate::shared::path_key::rebase_path(self.new_path.clone(), rewrites);
    }

    pub fn execute_io(&self, reverse: bool) -> std::io::Result<()> {
        self.execute_io_with_hook(reverse, || {})
    }

    pub fn execute_io_with_hook(
        &self,
        reverse: bool,
        before_publication: impl FnOnce(),
    ) -> std::io::Result<()> {
        let (source, destination) = if reverse {
            (&self.new_path, &self.old_path)
        } else {
            (&self.old_path, &self.new_path)
        };
        let expected_parent = self
            .expected_parent_identity
            .as_deref()
            .ok_or_else(|| std::io::Error::other("Pinned rename parent changed after planning"))?;
        if source == destination {
            let actual_identity =
                crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                    source,
                );
            if actual_identity.as_deref() != Some(self.expected_identity.as_str()) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Folder changed while preparing the rename: {}",
                        source.display()
                    ),
                ));
            }
            return Ok(());
        }
        rename_pinned_with_identity(
            source,
            destination,
            &self.expected_identity,
            expected_parent,
            self.namespace_proof.as_deref(),
            before_publication,
        )
    }

    pub(crate) async fn execute_async(
        &self,
        reverse: bool,
        budget: &mut RetryBudget,
    ) -> std::io::Result<()> {
        budget
            .run(|| {
                let plan = self.clone();
                async move {
                    tokio::task::spawn_blocking(move || plan.execute_io(reverse))
                        .await
                        .map_err(blocking_error)?
                }
            })
            .await
    }
}
