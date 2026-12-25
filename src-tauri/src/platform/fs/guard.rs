use crate::modules::settings::application::config::ConfigService;
use crate::platform::fs::file_utils::FilesystemIdentityProof;
use crate::shared::errors::AppError;
use std::path::{Component, Path, PathBuf};

pub fn validate_relative_path(path: &str) -> Result<(), AppError> {
    let path = Path::new(path);
    if path.as_os_str().is_empty() {
        return Err(AppError::Internal("Mod folder path is empty".to_string()));
    }

    if path.is_absolute() {
        return Err(AppError::Internal(format!(
            "Absolute mod folder path is not allowed: {}",
            path.display()
        )));
    }

    for component in path.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::Prefix(_) | Component::RootDir => {
                return Err(AppError::Internal(format!(
                    "Unsafe mod folder path is not allowed: {}",
                    path.display()
                )));
            }
        }
    }

    Ok(())
}

/// A canonical path proven to live inside a configured mods root.
///
/// Only this module constructs one, so an API that takes `ValidatedPath`
/// cannot receive an unchecked client path — skipping the guard is a compile
/// error, not a review miss.
#[derive(Debug, Clone)]
pub struct ValidatedPath {
    canonical: PathBuf,
    original: String,
    owner_game_id: String,
}

impl ValidatedPath {
    /// The path exactly as the caller supplied it.
    ///
    /// Canonicalization rewrites a Windows path to its `\\?\C:\...`
    /// extended-length form, which does not compare equal to the strings the
    /// database stores. Callers that key on the caller's spelling keep using
    /// this; callers that touch the filesystem deref to the canonical form.
    pub fn original(&self) -> &str {
        &self.original
    }

    /// Game whose canonical mods root contains this path.
    pub fn owner_game_id(&self) -> &str {
        &self.owner_game_id
    }

    pub fn into_path_buf(self) -> PathBuf {
        self.canonical
    }
}

impl std::ops::Deref for ValidatedPath {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.canonical
    }
}

impl AsRef<Path> for ValidatedPath {
    fn as_ref(&self) -> &Path {
        &self.canonical
    }
}

/// Keeps a selected folder bound to its original game/root across asynchronous waits.
pub(crate) struct ModFolderIdentityProof {
    game_id: String,
    root: PathBuf,
    folder: PathBuf,
    root_identity: FilesystemIdentityProof,
    folder_identity: FilesystemIdentityProof,
}

impl ModFolderIdentityProof {
    pub(crate) fn capture(
        config: &ConfigService,
        folder: &ValidatedPath,
    ) -> Result<Self, AppError> {
        let root = canonical_mods_root(config, folder.owner_game_id())?;
        if !folder.starts_with(&root) {
            return Err(AppError::Security(
                "Game Mods root changed; refresh before retrying".to_string(),
            ));
        }
        if !folder.is_dir() {
            return Err(AppError::Validation(
                "Selected mod folder is unavailable".to_string(),
            ));
        }
        Ok(Self {
            game_id: folder.owner_game_id().to_string(),
            root_identity: FilesystemIdentityProof::capture(&root)?,
            folder_identity: FilesystemIdentityProof::capture(folder)?,
            root,
            folder: folder.as_ref().to_path_buf(),
        })
    }

    pub(crate) fn validate(&self, config: &ConfigService) -> Result<(), AppError> {
        self.root_identity.validate(&self.root)?;
        let current_root = canonical_mods_root(config, &self.game_id)?;
        self.root_identity.validate(&current_root)?;
        let current_folder = canonicalize_for_guard(&self.folder)?;
        if !current_folder.starts_with(&current_root) {
            return Err(AppError::Security(
                "Selected mod folder escapes the configured Mods root; refresh before retrying"
                    .to_string(),
            ));
        }
        self.folder_identity.validate(&current_folder)
    }
}

/// Resolves a path to its canonical form, reporting failure the same way at
/// every containment check so the two entry points below stay in step.
fn canonicalize_for_guard(path: &Path) -> Result<PathBuf, AppError> {
    path.canonicalize()
        .map_err(|e| AppError::Security(format!("Path does not exist or invalid: {}", e)))
}

/// Validates that `candidate_path` is within the configured `mods_path` for the given game.
/// Returns the canonicalized absolute path if valid, or `AppError::Security` if not.
pub fn validate_path(
    config: &ConfigService,
    game_id: &str,
    candidate_path: &str,
) -> Result<ValidatedPath, AppError> {
    let canonical_root = canonical_mods_root(config, game_id)?;
    validate_against_root(&canonical_root, game_id, candidate_path)
}

/// Validates a mod folder that must be a child of the configured Mods root.
///
/// Structural mod mutations must never operate on the root itself: moving or
/// renaming it would make the whole configured mod library unavailable.
pub fn validate_mod_target_path(
    config: &ConfigService,
    game_id: &str,
    candidate_path: &str,
) -> Result<ValidatedPath, AppError> {
    let canonical_root = canonical_mods_root(config, game_id)?;
    let candidate = validate_against_root(&canonical_root, game_id, candidate_path)?;
    if candidate.as_ref() == canonical_root {
        return Err(AppError::Security(
            "Security Violation: The configured Mods root cannot be a mod target".to_string(),
        ));
    }
    Ok(candidate)
}

/// Batch form of [`validate_path`]: the mods root is resolved and
/// canonicalized once instead of once per candidate — a 500-item bulk toggle
/// previously canonicalized the same root 500 times.
pub fn validate_paths(
    config: &ConfigService,
    game_id: &str,
    candidate_paths: &[String],
) -> Result<Vec<ValidatedPath>, AppError> {
    let canonical_root = canonical_mods_root(config, game_id)?;
    candidate_paths
        .iter()
        .map(|candidate| validate_against_root(&canonical_root, game_id, candidate))
        .collect()
}

/// Validates bulk enable/disable targets. A missing or inaccessible selected
/// folder is reported per item so the remaining selection can complete, but
/// containment violations reject the entire request before any filesystem
/// mutation begins. The configured Mods root itself is never a toggle target.
pub type ModTogglePathValidation = (Vec<ValidatedPath>, Vec<(String, AppError)>);

pub fn validate_mod_toggle_paths(
    config: &ConfigService,
    game_id: &str,
    candidate_paths: &[String],
) -> Result<ModTogglePathValidation, AppError> {
    let canonical_root = canonical_mods_root(config, game_id)?;
    let mut valid = Vec::with_capacity(candidate_paths.len());
    let mut failures = Vec::new();

    for candidate_path in candidate_paths {
        let candidate = Path::new(candidate_path);
        if candidate
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(AppError::Security(
                "Security Violation: Bulk toggle paths must not contain '..'".to_string(),
            ));
        }
        let absolute_candidate = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            canonical_root.join(candidate)
        };
        let canonical_candidate = match canonicalize_for_guard(&absolute_candidate) {
            Ok(path) => path,
            Err(_) => {
                failures.push((
                    candidate_path.clone(),
                    AppError::Io("Mod folder is no longer available".to_string()),
                ));
                continue;
            }
        };

        if !canonical_candidate.starts_with(&canonical_root) {
            return Err(AppError::Security(
                "Security Violation: Path escapes the configured mods directory".to_string(),
            ));
        }
        if canonical_candidate == canonical_root {
            return Err(AppError::Security(
                "Security Violation: The configured Mods root cannot be toggled".to_string(),
            ));
        }
        if !canonical_candidate.is_dir() {
            failures.push((
                candidate_path.clone(),
                AppError::Validation("Bulk toggle targets must be folders".to_string()),
            ));
            continue;
        }

        valid.push(ValidatedPath {
            canonical: canonical_candidate,
            original: candidate_path.clone(),
            owner_game_id: game_id.to_string(),
        });
    }

    Ok((valid, failures))
}

/// Validates an exact configured mods root for commands that bind a long-lived
/// scanner or watcher to a game. Child paths are valid mutation targets but
/// must never become the source root for another game's projection.
pub fn validate_mods_root(
    config: &ConfigService,
    game_id: &str,
    candidate_path: &str,
) -> Result<PathBuf, AppError> {
    let configured_root = canonical_mods_root(config, game_id)?;
    let candidate_root = canonicalize_for_guard(Path::new(candidate_path))?;
    if candidate_root != configured_root {
        return Err(AppError::Security(
            "Path does not match the configured game mods directory".to_string(),
        ));
    }
    Ok(configured_root)
}

fn canonical_mods_root(config: &ConfigService, game_id: &str) -> Result<PathBuf, AppError> {
    // Read only the one field: `get_settings` would deep-clone every game,
    // keyword, and hotkey binding, and this runs per item in bulk loops.
    let mods_root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::Security(format!("Game not found: {}", game_id)))?;

    if mods_root.as_os_str().is_empty() {
        return Err(AppError::Security(format!(
            "Mods path not configured for game: {}",
            game_id
        )));
    }

    mods_root
        .canonicalize()
        .map_err(|e| AppError::Security(format!("Failed to canonicalize mods root: {}", e)))
}

fn validate_against_root(
    canonical_root: &Path,
    game_id: &str,
    candidate_path: &str,
) -> Result<ValidatedPath, AppError> {
    let candidate = Path::new(candidate_path);
    let absolute_candidate = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        canonical_root.join(candidate)
    };

    let canonical_candidate = canonicalize_for_guard(&absolute_candidate)?;

    if !canonical_candidate.starts_with(canonical_root) {
        return Err(AppError::Security(
            "Security Violation: Path escapes the configured mods directory".to_string(),
        ));
    }

    Ok(ValidatedPath {
        canonical: canonical_candidate,
        original: candidate_path.to_string(),
        owner_game_id: game_id.to_string(),
    })
}

/// Validates that `candidate_path` is within the mods root of ANY configured
/// game. For commands that receive a target directory without a game id
/// (import/drop flows) — the invariant is that writes may only land inside a
/// configured mods tree, whichever game it belongs to.
pub fn validate_dir_in_configured_roots(
    config: &ConfigService,
    candidate_path: &str,
) -> Result<ValidatedPath, AppError> {
    let canonical_candidate = canonicalize_for_guard(Path::new(candidate_path))?;
    containment_in_any_root(config, canonical_candidate, candidate_path)
}

/// Like [`validate_dir_in_configured_roots`], but for a directory that may not
/// exist yet (import flows create the target folder). The deepest existing
/// ancestor is canonicalized and the remaining segments re-joined, so the
/// containment check still runs on a canonical path.
pub fn validate_future_dir_in_configured_roots(
    config: &ConfigService,
    candidate_path: &str,
) -> Result<ValidatedPath, AppError> {
    let candidate = Path::new(candidate_path);
    if !candidate.is_absolute() {
        return Err(AppError::Security(format!(
            "Target directory must be absolute: {candidate_path}"
        )));
    }
    if candidate
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(AppError::Security(
            "Security Violation: Target directory must not contain '..'".to_string(),
        ));
    }

    // Walk up to the deepest existing ancestor, canonicalize it, re-join.
    let mut existing = candidate;
    let mut suffix: Vec<&std::ffi::OsStr> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            return Err(AppError::Security(format!(
                "Target directory has no existing ancestor: {candidate_path}"
            )));
        };
        suffix.push(name);
        existing = existing.parent().ok_or_else(|| {
            AppError::Security(format!(
                "Target directory has no existing ancestor: {candidate_path}"
            ))
        })?;
    }

    let mut canonical = canonicalize_for_guard(existing)?;
    for segment in suffix.into_iter().rev() {
        canonical.push(segment);
    }

    containment_in_any_root(config, canonical, candidate_path)
}

fn containment_in_any_root(
    config: &ConfigService,
    canonical_candidate: PathBuf,
    original: &str,
) -> Result<ValidatedPath, AppError> {
    let settings = config.get_settings();
    let mut owner: Option<(usize, String)> = None;
    let mut owner_is_ambiguous = false;
    for game in &settings.games {
        if game.mod_path.as_os_str().is_empty() {
            continue;
        }

        let Ok(canonical_root) = game.mod_path.canonicalize() else {
            continue;
        };

        if canonical_candidate.starts_with(&canonical_root) {
            let depth = canonical_root.components().count();
            match owner.as_ref() {
                Some((current_depth, current_game_id))
                    if depth == *current_depth && current_game_id != &game.id =>
                {
                    owner_is_ambiguous = true;
                }
                Some((current_depth, _)) if depth <= *current_depth => {}
                _ => {
                    owner = Some((depth, game.id.clone()));
                    owner_is_ambiguous = false;
                }
            }
        }
    }

    if owner_is_ambiguous {
        return Err(AppError::Security(
            "Security Violation: Target belongs to multiple configured mods directories"
                .to_string(),
        ));
    }

    if let Some((_, owner_game_id)) = owner {
        return Ok(ValidatedPath {
            original: original.to_string(),
            canonical: canonical_candidate,
            owner_game_id,
        });
    }

    Err(AppError::Security(
        "Security Violation: Target is outside every configured mods directory".to_string(),
    ))
}

#[cfg(test)]
#[path = "tests/guard_tests.rs"]
mod tests;
