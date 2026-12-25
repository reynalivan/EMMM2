use std::path::Path;

use crate::modules::games::api::domain::models::ItemStatus;
use crate::modules::workspace::api::domain::normalizer::{
    is_disabled_folder, normalize_display_name,
};
use crate::modules::workspace::api::scanner::sync::helpers::classify_safety;
use crate::shared::safety_constants::SAFETY_SOURCE_MANUAL;

#[derive(Debug, Clone)]
pub struct RuntimeModMetadata {
    pub actual_name: String,
    pub is_safe: bool,
    pub safety_source: &'static str,
    pub status: ItemStatus,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DiskModMetadata {
    pub(super) actual_name: Option<String>,
    info_is_safe: Option<bool>,
    pub(super) gb_item_id: Option<u64>,
    pub(super) gb_file_id: Option<u64>,
    pub(super) gb_url: Option<String>,
    /// `Some(ns >= 1)` when `info.json` exists, `None` when absent.
    pub(super) info_json_mtime_ns: Option<i64>,
    /// `true` when filesystem mtime matched the cached sentinel so JSON parsing was skipped.
    pub(super) info_json_unchanged: bool,
}

/// Sentinel convention stored in `mods.info_json_mtime_ns`:
/// - `NULL` (Rust `None`): never cached — must inspect file.
/// - `0` (`Some(0)`): cached as absent (`info.json` did not exist).
/// - `>= 1` (`Some(ts)`): cached with modification timestamp in nanoseconds.
pub(super) fn stat_info_json_mtime_ns(mod_path: &Path) -> Option<i64> {
    let metadata = std::fs::metadata(mod_path.join("info.json")).ok()?;
    let modified = metadata.modified().ok()?;
    let nanos = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let clamped = nanos.min(i64::MAX as u128) as i64;
    Some(clamped.max(1))
}

pub(super) fn observe_runtime_mod_metadata_cached(
    mod_path: &Path,
    cached_mtime_sentinel: Option<i64>,
) -> DiskModMetadata {
    let current_mtime = stat_info_json_mtime_ns(mod_path);
    let current_sentinel = current_mtime.unwrap_or(0);
    if cached_mtime_sentinel == Some(current_sentinel) {
        return DiskModMetadata {
            info_json_mtime_ns: current_mtime,
            info_json_unchanged: true,
            ..Default::default()
        };
    }
    let mut observed = observe_runtime_mod_metadata(mod_path);
    observed.info_json_mtime_ns = current_mtime;
    observed.info_json_unchanged = false;
    observed
}

pub(super) fn observe_runtime_mod_metadata(mod_path: &Path) -> DiskModMetadata {
    match crate::modules::library::api::mods::info_json::read_info_json(mod_path) {
        Ok(Some(info)) => {
            let info_name = info.actual_name.trim();
            let gb_url = info
                .metadata
                .get("gamebanana_url")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let gb_item_id = info
                .metadata
                .get("gamebanana_item_id")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&id| id > 0)
                .or_else(|| {
                    gb_url.as_deref().and_then(|u| {
                        crate::modules::discover::api::parse_gamebanana_mod_url(u).ok()
                    })
                });
            let gb_file_id = info
                .metadata
                .get("gamebanana_file_id")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&id| id > 0);
            DiskModMetadata {
                actual_name: (!info_name.is_empty()).then(|| info_name.to_string()),
                info_is_safe: Some(info.is_safe),
                gb_item_id,
                gb_file_id,
                gb_url,
                info_json_mtime_ns: None,
                info_json_unchanged: false,
            }
        }
        Ok(None) => DiskModMetadata::default(),
        Err(error) => {
            log::warn!(
                "Disk Reconcile failed to read info.json for '{}': {}",
                mod_path.display(),
                error
            );
            DiskModMetadata::default()
        }
    }
}

/// A mod's status comes from its own folder name only. A disabled parent object
/// must never cascade into its children: re-enabling the object has to restore
/// exactly the per-mod states the user left behind.
pub fn load_runtime_mod_metadata(
    mod_path: &Path,
    raw_folder_name: &str,
    safe_mode_keywords: &[String],
    existing_manual_safe: Option<bool>,
) -> RuntimeModMetadata {
    let observation = observe_runtime_mod_metadata(mod_path);
    derive_runtime_mod_metadata(
        &observation,
        raw_folder_name,
        safe_mode_keywords,
        existing_manual_safe,
    )
}

pub(super) fn derive_runtime_mod_metadata(
    observation: &DiskModMetadata,
    raw_folder_name: &str,
    safe_mode_keywords: &[String],
    existing_manual_safe: Option<bool>,
) -> RuntimeModMetadata {
    let actual_name = observation
        .actual_name
        .clone()
        .unwrap_or_else(|| normalize_display_name(raw_folder_name).into_owned());

    // The latest explicit in-app classification is authoritative. info.json is
    // only the first-index fallback for folders that have no remembered choice.
    let (is_safe, safety_source) = match existing_manual_safe.or(observation.info_is_safe) {
        Some(value) => (value, SAFETY_SOURCE_MANUAL),
        None => classify_safety(&actual_name, safe_mode_keywords),
    };

    RuntimeModMetadata {
        actual_name,
        is_safe,
        safety_source,
        status: ItemStatus::from_is_disabled(is_disabled_folder(raw_folder_name)),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        derive_runtime_mod_metadata, load_runtime_mod_metadata, observe_runtime_mod_metadata,
    };
    use crate::modules::games::api::domain::models::ItemStatus;

    #[test]
    fn object_disabled_does_not_mutate_child_mod_status() {
        let temp = tempfile::tempdir().expect("tempdir should be created");

        let metadata = load_runtime_mod_metadata(temp.path(), "Blue Dress", &[], None);

        assert_eq!(metadata.status, ItemStatus::Enabled);
    }

    #[test]
    fn disabled_mod_folder_controls_mod_status() {
        let temp = tempfile::tempdir().expect("tempdir should be created");

        let metadata = load_runtime_mod_metadata(temp.path(), "DISABLED Blue Dress", &[], None);

        assert_eq!(metadata.status, ItemStatus::Disabled);
    }

    #[test]
    fn remembered_manual_classification_wins_over_stale_info_json() {
        let temp = tempfile::tempdir().expect("tempdir should be created");
        std::fs::write(
            temp.path().join("info.json"),
            r#"{"actual_name":"Blue Dress","is_safe":false}"#,
        )
        .expect("write metadata");

        let metadata = load_runtime_mod_metadata(temp.path(), "Blue Dress", &[], Some(true));

        assert!(metadata.is_safe);
    }

    #[test]
    fn disk_observation_uses_the_current_manual_choice_when_policy_is_derived() {
        let temp = tempfile::tempdir().expect("metadata fixture");
        std::fs::write(
            temp.path().join("info.json"),
            r#"{"actual_name":"  Disk Name  ","is_safe":false}"#,
        )
        .expect("disk metadata");
        let observation = observe_runtime_mod_metadata(temp.path());
        let metadata =
            derive_runtime_mod_metadata(&observation, "DISABLED Folder Name", &[], Some(true));
        assert_eq!(metadata.actual_name, "Disk Name");
        assert!(metadata.is_safe);
        assert_eq!(metadata.safety_source, "manual");
        assert_eq!(metadata.status, ItemStatus::Disabled);
    }

    #[test]
    fn observed_invalid_json_keeps_folder_fallback_and_does_not_hide_validation() {
        let temp = tempfile::tempdir().expect("metadata fixture");
        std::fs::write(
            temp.path().join("info.json"),
            r#"{"actual_name":"Disk Name","is_safe":false,"tags":42}"#,
        )
        .expect("invalid metadata");
        let observation = observe_runtime_mod_metadata(temp.path());
        let metadata =
            derive_runtime_mod_metadata(&observation, "DISABLED Folder Name", &[], Some(true));
        assert_eq!(metadata.actual_name, "Folder Name");
        assert!(metadata.is_safe);
        assert_eq!(metadata.status, ItemStatus::Disabled);
    }

    #[test]
    fn observe_runtime_mod_metadata_cached_skips_parse_when_mtime_matches() {
        let temp = tempfile::tempdir().expect("metadata fixture");
        // Absent info.json hits Some(0) sentinel.
        let absent = super::observe_runtime_mod_metadata_cached(temp.path(), Some(0));
        assert!(absent.info_json_unchanged);
        assert_eq!(absent.info_json_mtime_ns, None);

        // Present info.json hits matching mtime sentinel without parsing JSON.
        std::fs::write(temp.path().join("info.json"), r#"{invalid json skipped}"#)
            .expect("write info.json");
        let ts = super::stat_info_json_mtime_ns(temp.path()).expect("mtime exists");
        let hit = super::observe_runtime_mod_metadata_cached(temp.path(), Some(ts));
        assert!(hit.info_json_unchanged);
        assert_eq!(hit.info_json_mtime_ns, Some(ts));
    }

    #[test]
    fn observe_runtime_mod_metadata_cached_reparses_when_sentinel_differs() {
        let temp = tempfile::tempdir().expect("metadata fixture");
        std::fs::write(
            temp.path().join("info.json"),
            r#"{"actual_name":"Fresh Name","is_safe":true}"#,
        )
        .expect("write info.json");
        let miss = super::observe_runtime_mod_metadata_cached(temp.path(), Some(0));
        assert!(!miss.info_json_unchanged);
        assert_eq!(miss.actual_name.as_deref(), Some("Fresh Name"));
        assert!(miss.info_json_mtime_ns.is_some());
    }
}
