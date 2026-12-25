use super::*;

#[derive(Debug, Clone)]
pub struct MoveJournalEntry {
    pub source: PathBuf,
    pub target: PathBuf,
    pub(super) target_proof: Option<crate::platform::fs::file_utils::FilesystemIdentityProof>,
    pub(super) source_identity: Option<String>,
}

impl MoveJournalEntry {
    pub(crate) fn from_owned_move(
        source: PathBuf,
        target: PathBuf,
        source_proof: &crate::platform::fs::file_utils::FilesystemIdentityProof,
        target_proof: &crate::platform::fs::file_utils::FilesystemIdentityProof,
    ) -> Self {
        Self {
            source,
            target,
            source_identity: Some(source_proof.identity().to_string()),
            target_proof: Some(target_proof.clone()),
        }
    }
    #[cfg(test)]
    pub fn new(source: PathBuf, target: PathBuf) -> Self {
        let target_proof =
            crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&target).ok();
        let source_identity = crate::platform::fs::file_utils::filesystem_identity(&source);
        Self {
            source,
            target,
            target_proof,
            source_identity,
        }
    }
}

pub(super) struct PlannedMove {
    pub(super) source_proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
    pub(super) source_root_proof: Option<SourceRootProof>,
    pub(super) destination_proof: DestinationAncestryProof,
    pub(super) item: ImportItem,
    pub(super) source: PathBuf,
    pub(super) object_dir: PathBuf,
    pub(super) target: PathBuf,
    pub(super) creates_object: bool,
}

#[derive(Debug)]
pub(super) struct SourceRootProof {
    pub(super) path: PathBuf,
    pub(super) proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
}

impl SourceRootProof {
    pub(super) fn capture(root: &Path, source: &Path) -> Result<Option<Self>, AppError> {
        let root = match root.canonicalize() {
            Ok(root) => crate::shared::path_key::physical_namespace_path(&root)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let source = crate::shared::path_key::physical_namespace_path(source)?;
        if source == root || !source.starts_with(&root) {
            return Ok(None);
        }
        Ok(Some(Self {
            proof: crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?,
            path: root,
        }))
    }

    pub(super) fn validate(&self) -> Result<(), AppError> {
        self.proof.validate(&self.path)
    }

    pub(super) fn pin(&self) -> Result<crate::platform::fs::rename::PinnedDirectory, AppError> {
        let pin = crate::platform::fs::rename::PinnedDirectory::open(&self.path)?;
        if pin.identity() != self.proof.identity() {
            return Err(AppError::Security(
                "Import source root changed before publication".to_string(),
            ));
        }
        Ok(pin)
    }
}

#[derive(Debug)]
pub(super) struct DestinationAncestryProof {
    pub(super) root: PathBuf,
    pub(super) existing_ancestors: Vec<(
        PathBuf,
        crate::platform::fs::file_utils::FilesystemIdentityProof,
    )>,
}

#[derive(Debug, Default)]
pub(super) struct DestinationDirectoryPins {
    pub(super) directories: BTreeMap<PathBuf, crate::platform::fs::rename::PinnedDirectory>,
}

impl DestinationDirectoryPins {
    pub(super) fn get_parent(
        &self,
        target: &Path,
    ) -> Result<&crate::platform::fs::rename::PinnedDirectory, AppError> {
        let parent = target
            .parent()
            .ok_or_else(|| AppError::Validation("Import destination has no parent".to_string()))?;
        let parent = crate::shared::path_key::physical_namespace_path(parent)?;
        self.directories.get(&parent).ok_or_else(|| {
            AppError::Internal(format!(
                "Import destination parent is not pinned: {}",
                parent.display()
            ))
        })
    }
}

impl DestinationAncestryProof {
    pub(super) fn capture(root: &Path, target: &Path) -> Result<Self, AppError> {
        let root = crate::shared::path_key::physical_namespace_path(&root.canonicalize()?)?;
        let target = crate::shared::path_key::physical_namespace_path(target)?;
        if target == root || !target.starts_with(&root) {
            return Err(AppError::Security(format!(
                "Import destination escapes the configured mods path: {}",
                target.display()
            )));
        }
        let mut existing_ancestors = Vec::new();
        let mut reached_root = false;
        for ancestor in target.parent().into_iter().flat_map(Path::ancestors) {
            if !ancestor.starts_with(&root) {
                break;
            }
            if ancestor.exists() {
                let canonical =
                    crate::shared::path_key::physical_namespace_path(&ancestor.canonicalize()?)?;
                if canonical != ancestor {
                    return Err(AppError::Security(format!(
                        "Import destination ancestor is rebound: {}",
                        ancestor.display()
                    )));
                }
                existing_ancestors.push((
                    ancestor.to_path_buf(),
                    crate::platform::fs::file_utils::FilesystemIdentityProof::capture(ancestor)?,
                ));
            }
            if ancestor == root {
                reached_root = true;
                break;
            }
        }
        if !reached_root {
            return Err(AppError::Security(
                "Import destination is not covered by the configured mods path".to_string(),
            ));
        }
        Ok(Self {
            root,
            existing_ancestors,
        })
    }

    pub(super) fn validate(&self, target: &Path) -> Result<(), AppError> {
        let target = crate::shared::path_key::physical_namespace_path(target)?;
        if target == self.root || !target.starts_with(&self.root) {
            return Err(AppError::Security(format!(
                "Import destination escapes the configured mods path: {}",
                target.display()
            )));
        }
        for (ancestor, proof) in &self.existing_ancestors {
            proof.validate(ancestor)?;
            let canonical =
                crate::shared::path_key::physical_namespace_path(&ancestor.canonicalize()?)?;
            if canonical != *ancestor {
                return Err(AppError::Security(format!(
                    "Import destination ancestor binding changed: {}",
                    ancestor.display()
                )));
            }
        }
        ensure_target_under_root(&self.root, &target, true)
    }

    pub(super) fn prepare_parent(
        &self,
        target: &Path,
        pins: &mut DestinationDirectoryPins,
        created_directories: &mut Vec<PathBuf>,
    ) -> Result<(), AppError> {
        self.validate(target)?;
        let target = crate::shared::path_key::physical_namespace_path(target)?;
        let target_parent = target
            .parent()
            .ok_or_else(|| AppError::Validation("Import destination has no parent".to_string()))?;
        let relative = target_parent.strip_prefix(&self.root).map_err(|_| {
            AppError::Security("Import destination escaped its captured root".to_string())
        })?;
        let mut current = self.root.clone();
        self.pin_existing(&current, pins)?;
        for component in relative.components() {
            let Component::Normal(name) = component else {
                return Err(AppError::Security(
                    "Import destination contains a non-normal component".to_string(),
                ));
            };
            let next = current.join(name);
            if pins.directories.contains_key(&next) {
                current = next;
                continue;
            }
            if self
                .existing_ancestors
                .iter()
                .any(|(ancestor, _)| ancestor == &next)
            {
                self.pin_existing(&next, pins)?;
            } else {
                if next.exists() {
                    return Err(AppError::Io(format!(
                        "Import destination ancestor appeared after planning: {}",
                        next.display()
                    )));
                }
                let parent = pins.directories.get(&current).ok_or_else(|| {
                    AppError::Internal("Import destination parent pin is missing".to_string())
                })?;
                let pinned = parent.create_child(name)?;
                if pinned.path() != next {
                    return Err(AppError::Internal(
                        "Created import directory resolved to an unexpected path".to_string(),
                    ));
                }
                created_directories.push(next.clone());
                pins.directories.insert(next.clone(), pinned);
            }
            current = next;
        }
        self.validate(target.as_path())
    }

    pub(super) fn pin_existing(
        &self,
        path: &Path,
        pins: &mut DestinationDirectoryPins,
    ) -> Result<(), AppError> {
        let expected = self
            .existing_ancestors
            .iter()
            .find_map(|(ancestor, proof)| (ancestor == path).then_some(proof))
            .ok_or_else(|| {
                AppError::Io(format!(
                    "Import destination ancestor was not captured: {}",
                    path.display()
                ))
            })?;
        if let Some(pinned) = pins.directories.get(path) {
            if pinned.identity() != expected.identity() {
                return Err(AppError::Io(format!(
                    "Pinned import destination identity changed: {}",
                    path.display()
                )));
            }
            return Ok(());
        }
        let pinned = crate::platform::fs::rename::PinnedDirectory::open(path)?;
        if pinned.identity() != expected.identity() {
            return Err(AppError::Io(format!(
                "Import destination changed while it was being pinned: {}",
                path.display()
            )));
        }
        expected.validate(path)?;
        pins.directories.insert(path.to_path_buf(), pinned);
        Ok(())
    }
}

pub fn fingerprint_matches(expected: &SourceFingerprint, current: &SourceFingerprint) -> bool {
    fingerprint_path_key(&expected.path) == fingerprint_path_key(&current.path)
        && expected.modified_unix_ms == current.modified_unix_ms
        && expected.size_bytes == current.size_bytes
        && expected.file_count == current.file_count
}

pub(super) fn fingerprint_path_key(path: &str) -> String {
    let path = Path::new(path);
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    crate::shared::path_key::folder_path_key(&resolved.to_string_lossy(), None)
}

pub(super) fn validate_import_root(
    proof: &crate::platform::fs::file_utils::FilesystemIdentityProof,
    captured_root: &Path,
    configured_root: &Path,
) -> Result<(), AppError> {
    proof.validate(captured_root)?;
    proof.validate(configured_root)
}

/// Compute a deterministic BLAKE3 manifest digest across all regular files inside `dir`
/// (sorted relative path + byte length + content) to detect tampering between staging and commit.
pub fn compute_dir_manifest_hash(dir: &Path) -> Result<String, AppError> {
    use std::io::Read;
    let mut rel_paths: Vec<(String, PathBuf)> = Vec::new();
    for entry in walkdir::WalkDir::new(dir).follow_links(false) {
        let entry = entry.map_err(|e| AppError::Io(e.to_string()))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(dir)
            .map_err(|e| AppError::Io(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        rel_paths.push((rel, entry.into_path()));
    }
    rel_paths.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    for (rel, full_path) in rel_paths {
        let mut file = std::fs::File::open(&full_path)?;
        let len = file.metadata()?.len();
        hasher.update(rel.as_bytes());
        hasher.update(&[0]);
        hasher.update(&len.to_le_bytes());
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        hasher.update(&[1]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Verify that a staged directory still matches its previously captured BLAKE3 manifest digest.
pub fn verify_dir_manifest_hash(dir: &Path, expected_hex: &str) -> Result<(), AppError> {
    let actual = compute_dir_manifest_hash(dir)?;
    if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        return Err(AppError::Security(
            "Staged mod directory changed between staging and commit; aborting import.".to_string(),
        ));
    }
    Ok(())
}
