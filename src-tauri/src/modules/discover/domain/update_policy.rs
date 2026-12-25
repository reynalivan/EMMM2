//! Local-modification guard, pre-armed/one-shot update ignore policy,
//! non-replacement newer-file filtering, and dropped-archive MD5 matching.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::DiscoverFileEntryDto;
use crate::modules::library::api::ini::document::MAX_PARSEABLE_INI_BYTES;

const MAX_FINGERPRINT_FILES: usize = 8_000;

/// Content fingerprint of an installed mod folder at install/update/check time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModContentFingerprint {
    #[specta(type = f64)]
    pub content_mtime_secs: u64,
    pub ini_blake3: String,
}

/// Snapshot of local edits the user explicitly accepted for update checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct AcceptedLocalChanges {
    #[specta(type = f64)]
    pub content_mtime_secs: u64,
    pub ini_blake3: String,
}

/// Outcome of evaluating local edits against baseline and accepted snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum LocalModificationState {
    Clean,
    Accepted,
    ModifiedLocally,
}

/// Compute a deterministic `(max_mtime_secs, ini_blake3)` fingerprint of a mod folder,
/// skipping `.emmm` and `.backup` sidecar directories so manager metadata never
/// marks a mod as user-modified.
pub fn compute_mod_fingerprint(mod_dir: &Path) -> Option<ModContentFingerprint> {
    if !mod_dir.is_dir() {
        return None;
    }
    let mut ini_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut max_mtime: u64 = 0;

    for entry in WalkDir::new(mod_dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            name != ".emmm"
                && !name.eq_ignore_ascii_case(".backup")
                && !name.eq_ignore_ascii_case(".emmm_live_state.ini")
        })
        .flatten()
        .filter(|e| e.file_type().is_file())
        .take(MAX_FINGERPRINT_FILES)
    {
        let path = entry.path();
        if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
            if file_name.eq_ignore_ascii_case("info.json")
                || file_name.eq_ignore_ascii_case(".emmm_live_state.ini")
            {
                continue;
            }
        }
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        if let Ok(modified) = meta.modified() {
            if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                max_mtime = max_mtime.max(dur.as_secs());
            }
        }
        let is_ini = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"));
        if is_ini && meta.len() <= MAX_PARSEABLE_INI_BYTES {
            if let (Ok(rel), Ok(bytes)) = (path.strip_prefix(mod_dir), fs::read(path)) {
                let rel_key = rel
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                ini_entries.push((rel_key, bytes));
            }
        }
    }

    ini_entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = blake3::Hasher::new();
    for (rel, bytes) in ini_entries {
        hasher.update(rel.as_bytes());
        hasher.update(&[0]);
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
        hasher.update(&[1]);
    }
    Some(ModContentFingerprint {
        content_mtime_secs: max_mtime,
        ini_blake3: hasher.finalize().to_hex().to_string(),
    })
}

/// Evaluate whether the current mod state diverges from its install/update baseline
/// and whether an explicit acceptance snapshot still covers those edits.
pub fn evaluate_local_modification(
    current: &ModContentFingerprint,
    baseline: Option<&ModContentFingerprint>,
    accepted: Option<&AcceptedLocalChanges>,
) -> LocalModificationState {
    let Some(base) = baseline else {
        return LocalModificationState::Clean;
    };
    if current.ini_blake3 == base.ini_blake3
        && current.content_mtime_secs <= base.content_mtime_secs
    {
        return LocalModificationState::Clean;
    }
    if let Some(acc) = accepted {
        if current.ini_blake3 == acc.ini_blake3
            && current.content_mtime_secs <= acc.content_mtime_secs
        {
            return LocalModificationState::Accepted;
        }
    }
    LocalModificationState::ModifiedLocally
}

/// True when a previously accepted local-changes snapshot no longer matches disk
/// (the user edited the mod again), so acceptance must be cleared automatically.
pub fn should_clear_accepted_changes(
    current: &ModContentFingerprint,
    accepted: Option<&AcceptedLocalChanges>,
) -> bool {
    let Some(acc) = accepted else {
        return false;
    };
    current.ini_blake3 != acc.ini_blake3 || current.content_mtime_secs > acc.content_mtime_secs
}

/// Order-independent signature representing a set of candidate update file IDs.
pub fn candidate_set_signature(file_ids: &[u64]) -> String {
    let sorted: BTreeSet<u64> = file_ids.iter().copied().collect();
    let mut hasher = blake3::Hasher::new();
    for id in sorted {
        hasher.update(&id.to_le_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

/// Persisted one-shot / pre-armed ignore state for a mod's update checks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct UpdateIgnoreState {
    pub ignored_signature: Option<String>,
    pub prearmed_next_update: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreEvaluation {
    pub should_suppress: bool,
    pub next_state: UpdateIgnoreState,
}

/// Evaluate one-shot ignore signature and pre-armed next-update disarming.
pub fn evaluate_ignore_decision(
    state: &UpdateIgnoreState,
    candidate_file_ids: &[u64],
) -> IgnoreEvaluation {
    if candidate_file_ids.is_empty() {
        return IgnoreEvaluation {
            should_suppress: false,
            next_state: state.clone(),
        };
    }
    let sig = candidate_set_signature(candidate_file_ids);
    if state.prearmed_next_update {
        // Capture this arriving update signature and automatically disarm pre-arm.
        return IgnoreEvaluation {
            should_suppress: true,
            next_state: UpdateIgnoreState {
                ignored_signature: Some(sig),
                prearmed_next_update: false,
            },
        };
    }
    if state.ignored_signature.as_deref() == Some(sig.as_str()) {
        return IgnoreEvaluation {
            should_suppress: true,
            next_state: state.clone(),
        };
    }
    IgnoreEvaluation {
        should_suppress: false,
        next_state: state.clone(),
    }
}

/// Filter GameBanana files uploaded after `installed_date_added` that are neither
/// direct update candidates nor claimed by sibling installed mods sharing the same page.
pub fn filter_newer_non_replacement_files<'a>(
    remote_files: &'a [DiscoverFileEntryDto],
    installed_date_added: u64,
    direct_candidate_ids: &BTreeSet<u64>,
    peer_mod_file_ids: &BTreeSet<u64>,
    dismissed_file_ids: &BTreeSet<u64>,
) -> Vec<&'a DiscoverFileEntryDto> {
    remote_files
        .iter()
        .filter(|file| {
            file.date_added > installed_date_added
                && !direct_candidate_ids.contains(&file.id)
                && !peer_mod_file_ids.contains(&file.id)
                && !dismissed_file_ids.contains(&file.id)
        })
        .collect()
}

/// Identify which remote GameBanana file matches a manually dropped archive MD5.
pub fn match_dropped_archive_md5<'a>(
    dropped_md5: &str,
    remote_files: &'a [DiscoverFileEntryDto],
) -> Option<&'a DiscoverFileEntryDto> {
    let needle = dropped_md5.trim().to_ascii_lowercase();
    if needle.len() != 32 || !needle.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    remote_files.iter().find(|file| {
        file.md5
            .as_deref()
            .is_some_and(|m| m.trim().eq_ignore_ascii_case(&needle))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sample_file(
        id: u64,
        name: &str,
        date_added: u64,
        md5: Option<&str>,
    ) -> DiscoverFileEntryDto {
        DiscoverFileEntryDto {
            id,
            file_name: name.into(),
            filesize: 1024,
            download_url: format!("https://gamebanana.com/dl/{id}"),
            download_count: 0,
            md5: md5.map(str::to_string),
            av_result: None,
            date_added,
            description: None,
            version: None,
            is_archived: false,
            has_contents: false,
            analysis_result: None,
            analysis_verbose: None,
            contains_exe: false,
            analysis_warnings: Vec::new(),
        }
    }

    #[test]
    fn fingerprint_ignores_sidecars_and_detects_ini_edits_with_acceptance_expiry() {
        let dir = TempDir::new().unwrap();
        let ini = dir.path().join("mod.ini");
        fs::write(&ini, "[TextureOverride]\n").unwrap();
        fs::write(dir.path().join("info.json"), r#"{"actual_name":"A"}"#).unwrap();

        let base = compute_mod_fingerprint(dir.path()).unwrap();
        fs::write(dir.path().join("info.json"), r#"{"actual_name":"B"}"#).unwrap();
        let after_meta = compute_mod_fingerprint(dir.path()).unwrap();
        assert_eq!(
            evaluate_local_modification(&after_meta, Some(&base), None),
            LocalModificationState::Clean
        );

        fs::write(&ini, "[TextureOverride]\n; edited\n").unwrap();
        let edited = compute_mod_fingerprint(dir.path()).unwrap();
        assert_eq!(
            evaluate_local_modification(&edited, Some(&base), None),
            LocalModificationState::ModifiedLocally
        );

        let accepted = AcceptedLocalChanges {
            content_mtime_secs: edited.content_mtime_secs,
            ini_blake3: edited.ini_blake3.clone(),
        };
        assert_eq!(
            evaluate_local_modification(&edited, Some(&base), Some(&accepted)),
            LocalModificationState::Accepted
        );
        assert!(!should_clear_accepted_changes(&edited, Some(&accepted)));

        fs::write(&ini, "[TextureOverride]\n; edited again\n").unwrap();
        let edited2 = compute_mod_fingerprint(dir.path()).unwrap();
        assert!(should_clear_accepted_changes(&edited2, Some(&accepted)));
        assert_eq!(
            evaluate_local_modification(&edited2, Some(&base), Some(&accepted)),
            LocalModificationState::ModifiedLocally
        );
    }

    #[test]
    fn prearmed_ignore_captures_once_and_disarms() {
        let prearmed = UpdateIgnoreState {
            ignored_signature: None,
            prearmed_next_update: true,
        };
        let eval1 = evaluate_ignore_decision(&prearmed, &[10, 20]);
        assert!(eval1.should_suppress);
        assert!(!eval1.next_state.prearmed_next_update);
        assert!(eval1.next_state.ignored_signature.is_some());

        // Same set remains ignored (order-independent)
        let eval_same = evaluate_ignore_decision(&eval1.next_state, &[20, 10]);
        assert!(eval_same.should_suppress);

        // Newer update set breaks through
        let eval_new = evaluate_ignore_decision(&eval1.next_state, &[10, 21]);
        assert!(!eval_new.should_suppress);
    }

    #[test]
    fn newer_non_replacement_files_and_dropped_md5_work() {
        let md5 = "d41d8cd98f00b204e9800998ecf8427e";
        let files = vec![
            sample_file(1, "old.zip", 100, None),
            sample_file(2, "direct_update.zip", 200, None),
            sample_file(3, "peer_mod.zip", 250, None),
            sample_file(4, "extra_addon.zip", 300, Some(md5)),
            sample_file(5, "dismissed_addon.zip", 350, None),
        ];
        let direct: BTreeSet<u64> = [2].into_iter().collect();
        let peer: BTreeSet<u64> = [3].into_iter().collect();
        let dismissed: BTreeSet<u64> = [5].into_iter().collect();
        let newer = filter_newer_non_replacement_files(&files, 150, &direct, &peer, &dismissed);
        assert_eq!(newer.len(), 1);
        assert_eq!(newer[0].id, 4);

        assert_eq!(
            match_dropped_archive_md5("D41D8CD98F00B204E9800998ECF8427E", &files).map(|f| f.id),
            Some(4)
        );
        assert!(match_dropped_archive_md5("not-an-md5", &files).is_none());
    }
}
