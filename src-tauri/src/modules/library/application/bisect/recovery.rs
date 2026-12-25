use super::state::BisectSession;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct RecoveryConflict {
    pub disabled_path: String,
    pub active_path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct RecoveryReport {
    pub restored_count: u32,
    pub dropped_identical_duplicates: u32,
    pub conflicts: Vec<RecoveryConflict>,
}

fn file_blake3(path: &Path) -> Result<String, AppError> {
    let bytes = fs::read(path)?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

/// Restores disabled entries from an interrupted bisect session.
/// If both active and disabled paths exist for a file:
/// - Identical content (BLAKE3 match): removes the redundant disabled copy.
/// - Differing content: preserves both and reports a `RecoveryConflict`.
pub fn recover_orphaned_session(session: &BisectSession) -> Result<RecoveryReport, AppError> {
    let mut report = RecoveryReport::default();
    for raw in &session.current_disabled_batch {
        let disabled_path = Path::new(raw);
        if !disabled_path.exists() {
            continue;
        }
        let Some(parent) = disabled_path.parent() else {
            continue;
        };
        let Some(name) = disabled_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let active_name = if is_disabled_folder(name) {
            &name["DISABLED ".len()..]
        } else {
            name
        };
        let active_path = parent.join(active_name);
        if !active_path.exists() {
            fs::rename(disabled_path, &active_path)?;
            report.restored_count += 1;
            continue;
        }
        if disabled_path.is_file() && active_path.is_file() {
            let h_dis = file_blake3(disabled_path)?;
            let h_act = file_blake3(&active_path)?;
            if h_dis == h_act {
                fs::remove_file(disabled_path)?;
                report.dropped_identical_duplicates += 1;
            } else {
                report.conflicts.push(RecoveryConflict {
                    disabled_path: raw.clone(),
                    active_path: active_path.to_string_lossy().into_owned(),
                    reason: "Active and disabled files have different content; both preserved"
                        .to_string(),
                });
            }
            continue;
        }
        report.conflicts.push(RecoveryConflict {
            disabled_path: raw.clone(),
            active_path: active_path.to_string_lossy().into_owned(),
            reason: "Both active and disabled directories exist; both preserved".to_string(),
        });
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::library::application::bisect::{
        abort_bisect_session, start_bisect_session, step_bisect_session, undo_bisect_step,
        BisectScope, BisectStatus, StartBisectRequest,
    };
    use tempfile::TempDir;

    #[test]
    fn binary_search_narrows_and_undoes_cleanly() {
        let dir = TempDir::new().unwrap();
        for name in ["a.ini", "b.ini", "c.ini", "d.ini"] {
            fs::write(dir.path().join(name), format!("; {name}")).unwrap();
        }
        let mut session = start_bisect_session(
            dir.path(),
            StartBisectRequest {
                game_id: "g1".into(),
                scope: BisectScope::Ini,
                root_path: dir.path().to_string_lossy().into_owned(),
                candidates: vec![],
                pinned_exclusions: vec![],
            },
        )
        .unwrap();
        assert_eq!(session.remaining.len(), 4);
        assert_eq!(session.current_disabled_batch.len(), 2);

        // Culprit is inside the disabled half ("a.ini" or "b.ini").
        step_bisect_session(&mut session, 1, true).unwrap();
        assert_eq!(session.remaining.len(), 2);
        assert_eq!(session.status, BisectStatus::Running);

        // Undo returns to 4 candidates.
        undo_bisect_step(&mut session, 2).unwrap();
        assert_eq!(session.remaining.len(), 4);

        // Narrow twice to find culprit "a.ini".
        let v = session.version;
        step_bisect_session(&mut session, v, true).unwrap();
        let v = session.version;
        step_bisect_session(&mut session, v, true).unwrap();
        assert_eq!(session.status, BisectStatus::Found);
        assert!(session.culprit.as_deref().unwrap().ends_with("a.ini"));

        abort_bisect_session(&mut session).unwrap();
        assert!(dir.path().join("a.ini").is_file());
    }

    #[test]
    fn recovery_drops_identical_duplicate_and_preserves_conflict() {
        let dir = TempDir::new().unwrap();
        let act_same = dir.path().join("same.ini");
        let dis_same = dir.path().join("DISABLED same.ini");
        fs::write(&act_same, b"identical").unwrap();
        fs::write(&dis_same, b"identical").unwrap();

        let act_diff = dir.path().join("diff.ini");
        let dis_diff = dir.path().join("DISABLED diff.ini");
        fs::write(&act_diff, b"version A").unwrap();
        fs::write(&dis_diff, b"version B").unwrap();

        let session = BisectSession {
            session_id: "s1".into(),
            game_id: "g1".into(),
            scope: BisectScope::Ini,
            root_path: dir.path().to_string_lossy().into_owned(),
            status: BisectStatus::Running,
            version: 1,
            initial_candidates: vec![],
            remaining: vec![],
            current_disabled_batch: vec![
                dis_same.to_string_lossy().into_owned(),
                dis_diff.to_string_lossy().into_owned(),
            ],
            pinned_exclusions: vec![],
            culprit: None,
            history: vec![],
            started_at_utc: String::new(),
        };

        let report = recover_orphaned_session(&session).unwrap();
        assert_eq!(report.dropped_identical_duplicates, 1);
        assert!(!dis_same.exists());
        assert_eq!(report.conflicts.len(), 1);
        assert!(dis_diff.exists());
        assert!(act_diff.exists());
    }
}
