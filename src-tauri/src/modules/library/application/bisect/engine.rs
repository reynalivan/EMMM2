use super::state::{
    BisectHistoryEntry, BisectScope, BisectSession, BisectStatus, StartBisectRequest,
};
use crate::modules::workspace::api::domain::normalizer::{
    is_disabled_folder, normalize_display_name,
};
use crate::shared::errors::AppError;
use chrono::Utc;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const DISABLED_PREFIX: &str = "DISABLED ";

fn canonical_contained(root: &Path, raw: &str) -> Result<PathBuf, AppError> {
    let canonical_root = root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Bisect root unavailable: {e}")))?;
    let path = PathBuf::from(raw);
    let meta = fs::symlink_metadata(&path)
        .map_err(|_| AppError::Validation(format!("Bisect path does not exist: {raw}")))?;
    if meta.file_type().is_symlink() {
        return Err(AppError::Security(format!(
            "Symlink path rejected during bisect: {raw}"
        )));
    }
    let canonical = path
        .canonicalize()
        .map_err(|_| AppError::Validation(format!("Cannot canonicalize bisect path: {raw}")))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(AppError::Security(format!(
            "Path escapes bisect root: {raw}"
        )));
    }
    Ok(canonical)
}

fn strip_prefix_extended(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\")
        .map(str::to_string)
        .unwrap_or_else(|| s.into_owned())
}

pub fn toggle_disk_entry_disabled(path: &Path, disable: bool) -> Result<PathBuf, AppError> {
    let Some(parent) = path.parent() else {
        return Err(AppError::Validation("Path has no parent directory".into()));
    };
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(AppError::Validation("Invalid file name".into()));
    };
    let currently_disabled = is_disabled_folder(name);
    if currently_disabled == disable {
        return Ok(path.to_path_buf());
    }
    let target_name = if disable {
        format!("{DISABLED_PREFIX}{name}")
    } else {
        // The detector also accepts `DISABLED_x`, `disabled-x` and multi-space prefixes, so the
        // prefix must be removed with the same rule instead of a fixed-width slice.
        let restored = normalize_display_name(name).into_owned();
        if restored.is_empty() {
            return Err(AppError::Validation(format!(
                "Cannot derive an enabled folder name from '{name}'"
            )));
        }
        restored
    };
    let target = parent.join(target_name);
    if target.exists() {
        return Err(AppError::Validation(format!(
            "Bisect toggle target already exists: {}",
            target.display()
        )));
    }
    fs::rename(path, &target)?;
    Ok(target)
}

pub fn discover_default_candidates(
    root: &Path,
    scope: BisectScope,
) -> Result<Vec<String>, AppError> {
    let canonical_root = root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Bisect root unavailable: {e}")))?;
    let mut found = Vec::new();
    match scope {
        BisectScope::Ini => {
            for entry in walkdir::WalkDir::new(&canonical_root)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy();
                if name.starts_with('.')
                    || is_disabled_folder(&name)
                    || name.eq_ignore_ascii_case("desktop.ini")
                    || name.eq_ignore_ascii_case("d3dx_user.ini")
                {
                    continue;
                }
                if entry
                    .path()
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
                {
                    found.push(strip_prefix_extended(entry.path()));
                }
            }
        }
        BisectScope::Mod => {
            for entry in fs::read_dir(&canonical_root)? {
                let entry = entry?;
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() || !ft.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || is_disabled_folder(&name) {
                    continue;
                }
                found.push(strip_prefix_extended(&entry.path()));
            }
        }
    }
    found.sort();
    Ok(found)
}

fn pick_half(items: &[String]) -> Vec<String> {
    let count = (items.len() / 2).max(1);
    items[..count].to_vec()
}

pub fn start_bisect_session(
    root: &Path,
    request: StartBisectRequest,
) -> Result<BisectSession, AppError> {
    let canonical_root = root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Bisect root unavailable: {e}")))?;
    let mut exclusions = HashSet::new();
    let mut pinned_clean = Vec::new();
    for raw in &request.pinned_exclusions {
        let canon = canonical_contained(&canonical_root, raw)?;
        let clean = strip_prefix_extended(&canon);
        exclusions.insert(clean.to_ascii_lowercase());
        pinned_clean.push(clean);
    }

    let raw_candidates = if request.candidates.is_empty() {
        discover_default_candidates(&canonical_root, request.scope)?
    } else {
        request.candidates
    };

    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for raw in raw_candidates {
        let canon = canonical_contained(&canonical_root, &raw)?;
        let clean = strip_prefix_extended(&canon);
        let key = clean.to_ascii_lowercase();
        if exclusions.contains(&key) || !seen.insert(key) {
            continue;
        }
        candidates.push(clean);
    }
    candidates.sort();
    if candidates.len() < 2 {
        return Err(AppError::Validation(
            "Bisect requires at least 2 active candidates after exclusions".into(),
        ));
    }

    let batch = pick_half(&candidates);
    let mut disabled_now = Vec::new();
    for item in &batch {
        match toggle_disk_entry_disabled(Path::new(item), true) {
            Ok(new_path) => disabled_now.push(strip_prefix_extended(&new_path)),
            Err(err) => {
                // Roll back already-disabled entries in this batch.
                for prev in disabled_now.drain(..) {
                    let _ = toggle_disk_entry_disabled(Path::new(&prev), false);
                }
                return Err(err);
            }
        }
    }

    Ok(BisectSession {
        session_id: Uuid::new_v4().to_string(),
        game_id: request.game_id,
        scope: request.scope,
        root_path: strip_prefix_extended(&canonical_root),
        status: BisectStatus::Running,
        version: 1,
        initial_candidates: candidates.clone(),
        remaining: candidates,
        current_disabled_batch: disabled_now,
        pinned_exclusions: pinned_clean,
        culprit: None,
        history: Vec::new(),
        started_at_utc: Utc::now().to_rfc3339(),
    })
}

/// Re-enables every tracked disabled entry. Entries that fail stay in
/// `current_disabled_batch` so a retry or abort can still restore them.
fn reenable_current_batch(session: &mut BisectSession) -> Result<(), AppError> {
    let mut still_disabled = Vec::new();
    let mut first_error = None;
    for path in std::mem::take(&mut session.current_disabled_batch) {
        if let Err(error) = toggle_disk_entry_disabled(Path::new(&path), false) {
            log::warn!("Bisect could not re-enable {path}: {error}");
            first_error.get_or_insert(error);
            still_disabled.push(path);
        }
    }
    session.current_disabled_batch = still_disabled;
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn active_original_name(disabled_path: &Path) -> String {
    let name = disabled_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let restored = if is_disabled_folder(name) {
        normalize_display_name(name).into_owned()
    } else {
        name.to_string()
    };
    strip_prefix_extended(
        &disabled_path
            .parent()
            .unwrap_or(disabled_path)
            .join(restored),
    )
}

/// Apply the user's verdict (`fixed == true` means the culprit IS inside the currently disabled half).
pub fn step_bisect_session(
    session: &mut BisectSession,
    expected_version: u32,
    fixed: bool,
) -> Result<(), AppError> {
    if session.status != BisectStatus::Running {
        return Err(AppError::Validation(
            "Bisect session is no longer running".into(),
        ));
    }
    if session.version != expected_version {
        return Err(AppError::Validation(
            "Bisect session version mismatch".into(),
        ));
    }

    let previous_disabled_originals: HashSet<String> = session
        .current_disabled_batch
        .iter()
        .map(|p| active_original_name(Path::new(p)).to_ascii_lowercase())
        .collect();

    let disabled_batch = session.current_disabled_batch.clone();

    // Re-enable the previously disabled batch before narrowing/applying the next split.
    // Entries that fail to re-enable stay tracked so abort/retry can still restore them.
    reenable_current_batch(session)?;

    session.history.push(BisectHistoryEntry {
        version: session.version,
        disabled_batch,
        remaining: session.remaining.clone(),
        verdict_fixed: Some(fixed),
    });

    let next_remaining: Vec<String> = session
        .remaining
        .iter()
        .filter(|item| {
            let in_batch = previous_disabled_originals.contains(&item.to_ascii_lowercase());
            if fixed {
                in_batch
            } else {
                !in_batch
            }
        })
        .cloned()
        .collect();

    session.remaining = next_remaining;
    session.version += 1;

    if session.remaining.len() <= 1 {
        session.status = BisectStatus::Found;
        session.culprit = session.remaining.first().cloned();
        return Ok(());
    }

    let next_batch = pick_half(&session.remaining);
    let mut disabled_now = Vec::new();
    for item in &next_batch {
        match toggle_disk_entry_disabled(Path::new(item), true) {
            Ok(new_path) => disabled_now.push(strip_prefix_extended(&new_path)),
            Err(error) => {
                // Keep what is already disabled tracked so abort can restore it.
                session.current_disabled_batch = disabled_now;
                return Err(error);
            }
        }
    }
    session.current_disabled_batch = disabled_now;
    Ok(())
}

pub fn undo_bisect_step(
    session: &mut BisectSession,
    expected_version: u32,
) -> Result<(), AppError> {
    if session.version != expected_version {
        return Err(AppError::Validation(
            "Bisect session version mismatch".into(),
        ));
    }
    let Some(prev) = session.history.last() else {
        return Err(AppError::Validation("No bisect step to undo".into()));
    };
    let prev = prev.clone();
    reenable_current_batch(session)?;
    session.history.pop();
    let mut restored_disabled = Vec::new();
    for target in &prev.disabled_batch {
        let orig = active_original_name(Path::new(target));
        match toggle_disk_entry_disabled(Path::new(&orig), true) {
            Ok(disabled) => restored_disabled.push(strip_prefix_extended(&disabled)),
            Err(error) => {
                session.current_disabled_batch = restored_disabled;
                return Err(error);
            }
        }
    }
    session.remaining = prev.remaining;
    session.current_disabled_batch = restored_disabled;
    session.status = BisectStatus::Running;
    session.culprit = None;
    session.version += 1;
    Ok(())
}

pub fn finalize_bisect_session(
    session: &mut BisectSession,
    keep_culprit_disabled: bool,
) -> Result<(), AppError> {
    reenable_current_batch(session)?;
    if keep_culprit_disabled {
        if let Some(culprit) = session.culprit.clone() {
            let new_path = toggle_disk_entry_disabled(Path::new(&culprit), true)?;
            session.culprit = Some(strip_prefix_extended(&new_path));
        }
    }
    session.status = BisectStatus::Found;
    session.version += 1;
    Ok(())
}

pub fn abort_bisect_session(session: &mut BisectSession) -> Result<(), AppError> {
    reenable_current_batch(session)?;
    session.status = BisectStatus::Cancelled;
    session.version += 1;
    Ok(())
}
