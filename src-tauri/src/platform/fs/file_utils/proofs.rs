use super::filesystem_identity;
use std::path::{Path, PathBuf};

/// Retain pre-wait ownership for immutable writers without rebinding a path
/// to a replacement folder after acquiring the mutation lease.
#[derive(Debug, Clone)]
pub(crate) struct FilesystemIdentityProof {
    identity: String,
}

impl FilesystemIdentityProof {
    pub(crate) fn capture(path: &Path) -> Result<Self, crate::shared::errors::AppError> {
        let identity = filesystem_identity(path).ok_or_else(|| {
            crate::shared::errors::AppError::Io(format!(
                "Cannot verify filesystem identity at {}; refresh before retrying",
                path.display()
            ))
        })?;
        Ok(Self { identity })
    }

    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }

    pub(crate) fn validate(&self, path: &Path) -> Result<(), crate::shared::errors::AppError> {
        if filesystem_identity(path).as_deref() != Some(self.identity()) {
            return Err(crate::shared::errors::AppError::Io(format!(
                "Selected filesystem entry changed at {}; refresh before retrying",
                path.display()
            )));
        }
        Ok(())
    }
}

/// Request-local ancestry ownership for sibling renames. Source spelling is
/// deliberately excluded so a preceding enabled/DISABLED rename stays valid.
#[derive(Debug, Clone)]
pub(crate) struct FilesystemNamespaceProof {
    root: PathBuf,
    parents: std::collections::BTreeMap<PathBuf, FilesystemIdentityProof>,
}

impl FilesystemNamespaceProof {
    pub(crate) fn capture(
        root: &Path,
        paths: &[PathBuf],
    ) -> Result<Self, crate::shared::errors::AppError> {
        let root = crate::shared::path_key::physical_namespace_path(root)?;
        let mut proof = Self {
            root,
            parents: std::collections::BTreeMap::new(),
        };
        for path in paths {
            for parent in proof.parent_chain(path)? {
                if !proof.parents.contains_key(&parent) {
                    proof
                        .parents
                        .insert(parent.clone(), FilesystemIdentityProof::capture(&parent)?);
                }
            }
        }
        proof.validate_paths(paths)?;
        Ok(proof)
    }

    fn parent_chain(&self, path: &Path) -> Result<Vec<PathBuf>, crate::shared::errors::AppError> {
        let path = crate::shared::path_key::physical_namespace_path(path)?;
        if path == self.root || !path.starts_with(&self.root) {
            return Err(crate::shared::errors::AppError::Security(
                "Toggle must remain below its captured Mods root".into(),
            ));
        }
        let mut parents = Vec::new();
        for parent in path.parent().into_iter().flat_map(Path::ancestors) {
            parents.push(parent.to_path_buf());
            if parent == self.root {
                break;
            }
        }
        Ok(parents)
    }

    pub(crate) fn validate_paths(
        &self,
        paths: &[PathBuf],
    ) -> Result<(), crate::shared::errors::AppError> {
        let mut checked = std::collections::BTreeSet::new();
        for path in paths {
            for parent in self.parent_chain(path)? {
                if !checked.insert(parent.clone()) {
                    continue;
                }
                let proof = self.parents.get(&parent).ok_or_else(|| {
                    crate::shared::errors::AppError::Io(
                        "Toggle ancestry is not covered by its original request".into(),
                    )
                })?;
                proof.validate(&parent)?;
                let canonical = parent.canonicalize()?;
                if crate::shared::path_key::physical_namespace_path(&canonical)? != parent {
                    return Err(crate::shared::errors::AppError::Security(
                        "Toggle ancestor binding changed; refresh before retrying".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Retain the original ancestry while a native directory mutation runs.
    pub(crate) fn pin_paths(
        &self,
        paths: &[PathBuf],
    ) -> Result<Vec<super::super::rename::PinnedDirectory>, crate::shared::errors::AppError> {
        self.validate_paths(paths)?;
        let mut pins = Vec::new();
        let mut checked = std::collections::BTreeSet::new();
        for path in paths {
            for parent in self.parent_chain(path)? {
                if !checked.insert(parent.clone()) {
                    continue;
                }
                let pin = super::super::rename::PinnedDirectory::open(&parent)?;
                if self
                    .parents
                    .get(&parent)
                    .map(FilesystemIdentityProof::identity)
                    != Some(pin.identity())
                {
                    return Err(crate::shared::errors::AppError::Io(
                        "Mutation ancestry changed while acquiring ownership; refresh before retrying"
                            .into(),
                    ));
                }
                pins.push(pin);
            }
        }
        self.validate_paths(paths)?;
        Ok(pins)
    }
}
