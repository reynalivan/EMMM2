//! Terminal-node rules: which folder in a nested path counts as "the mod",
//! and the per-object totals that follow from it.
//!
//! This lived in `repo::object::counts` and walked the disk from inside
//! the data-access layer, once per row per ancestor with no memo. Resolving a
//! terminal reads directories and parses INI headers, so it belongs here.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::modules::catalog::adapters::sqlite::object::{ObjectCountCandidate, TerminalDescriptor};
use crate::modules::catalog::domain::objects::ObjectSummary;
use crate::modules::games::api::domain::models::ItemStatus;
use crate::modules::workspace::api::domain::classifier::TerminalFolderResolver;
use crate::shared::folder_policy::has_disabled_ancestor_segment;
use crate::shared::path_key::{canonical_name_key, folder_path_key, resolve_collection_path};

pub(crate) struct TerminalCounts {
    pub total: i64,
    pub enabled: i64,
    pub safe: i64,
    pub unsafe_count: i64,
    pub unclassified: i64,
    pub active_paths: Option<String>,
}

/// Memoized `classify_folder`, backed by `TerminalFolderResolver`.
pub(crate) type ClassificationCache = TerminalFolderResolver;

pub(crate) fn build_terminal_counts(
    objects: &[ObjectSummary],
    candidates: &[ObjectCountCandidate],
    mods_path: Option<&str>,
) -> HashMap<String, TerminalCounts> {
    let object_lookup: HashMap<&str, &ObjectSummary> = objects
        .iter()
        .map(|object| (object.id.as_str(), object))
        .collect();
    let mut totals_by_object: HashMap<String, HashSet<String>> = HashMap::new();
    let mut enabled_by_object: HashMap<String, HashSet<String>> = HashMap::new();
    let mut safe_by_object: HashMap<String, HashSet<String>> = HashMap::new();
    let mut unsafe_by_object: HashMap<String, HashSet<String>> = HashMap::new();
    let mut unclassified_by_object: HashMap<String, HashSet<String>> = HashMap::new();
    let mut active_paths_by_object: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut cache = ClassificationCache::default();

    for candidate in candidates {
        let Some(object) = object_lookup.get(candidate.object_id.as_str()) else {
            continue;
        };
        let Some(descriptor) =
            resolve_terminal_descriptor(object, candidate, mods_path, &mut cache)
        else {
            continue;
        };

        let terminal_key = folder_path_key(&descriptor.display_path, mods_path);
        totals_by_object
            .entry(candidate.object_id.clone())
            .or_default()
            .insert(terminal_key.clone());

        match candidate.safety_source.as_deref() {
            Some(source) if source != crate::shared::safety_constants::SAFETY_SOURCE_UNKNOWN => {
                let target = if candidate.is_safe {
                    &mut safe_by_object
                } else {
                    &mut unsafe_by_object
                };
                target
                    .entry(candidate.object_id.clone())
                    .or_default()
                    .insert(terminal_key.clone());
            }
            _ => {
                unclassified_by_object
                    .entry(candidate.object_id.clone())
                    .or_default()
                    .insert(terminal_key.clone());
            }
        }

        if candidate.status != ItemStatus::Enabled {
            continue;
        }
        if has_disabled_ancestor(&descriptor.display_segments) {
            continue;
        }

        enabled_by_object
            .entry(candidate.object_id.clone())
            .or_default()
            .insert(terminal_key.clone());
        active_paths_by_object
            .entry(candidate.object_id.clone())
            .or_default()
            .entry(terminal_key)
            .or_insert(descriptor.display_path);
    }

    let mut counts = HashMap::new();
    for object in objects {
        let total = totals_by_object
            .get(&object.id)
            .map(|entries| entries.len() as i64)
            .unwrap_or(0);
        let enabled = enabled_by_object
            .get(&object.id)
            .map(|entries| entries.len() as i64)
            .unwrap_or(0);
        let active_paths = active_paths_by_object.get(&object.id).map(|entries| {
            let mut values: Vec<String> = entries.values().cloned().collect();
            values.sort_by_key(|value| canonical_name_key(value));
            values.join("|")
        });
        let count = |values: &HashMap<String, HashSet<String>>| {
            values
                .get(&object.id)
                .map(|entries| entries.len() as i64)
                .unwrap_or(0)
        };
        counts.insert(
            object.id.clone(),
            TerminalCounts {
                total,
                enabled,
                safe: count(&safe_by_object),
                unsafe_count: count(&unsafe_by_object),
                unclassified: count(&unclassified_by_object),
                active_paths,
            },
        );
    }

    counts
}

pub(crate) fn resolve_terminal_descriptor(
    object: &ObjectSummary,
    candidate: &ObjectCountCandidate,
    mods_path: Option<&str>,
    cache: &mut ClassificationCache,
) -> Option<TerminalDescriptor> {
    let relative_segments = relative_segments_for_path(
        &object.folder_path,
        &object.name,
        &candidate.folder_path,
        &candidate.actual_name,
    );
    if relative_segments.is_empty() {
        return None;
    }

    let terminal_path = resolve_collection_path(&candidate.folder_path, mods_path);
    let candidate_paths = cumulative_candidate_paths(&terminal_path, relative_segments.len());
    for candidate_path in candidate_paths {
        let Some(_node_type) = cache.classify_terminal(candidate_path.as_deref()) else {
            continue;
        };
        let display_path = candidate_path
            .as_ref()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| candidate.folder_path.clone());
        let display_segments = relative_segments_for_path(
            &object.folder_path,
            &object.name,
            &display_path,
            &candidate.actual_name,
        );
        if display_segments.is_empty() {
            continue;
        }

        return Some(TerminalDescriptor {
            display_path,
            display_segments,
        });
    }

    let node_type = cache.classify_terminal(terminal_path.as_deref())?;
    let display_path = terminal_path
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| candidate.folder_path.clone());
    let display_segments = relative_segments_for_path(
        &object.folder_path,
        &object.name,
        &display_path,
        &candidate.actual_name,
    );
    if display_segments.is_empty() {
        return None;
    }

    if !node_type.is_terminal_mod() {
        return None;
    }

    Some(TerminalDescriptor {
        display_path,
        display_segments,
    })
}

pub(crate) fn has_disabled_ancestor(segments: &[String]) -> bool {
    has_disabled_ancestor_segment(segments)
}

pub(crate) fn cumulative_candidate_paths(
    path: &Option<PathBuf>,
    segment_count: usize,
) -> Vec<Option<PathBuf>> {
    TerminalFolderResolver::cumulative_candidate_paths(path, segment_count)
}

pub(crate) fn relative_segments_for_path(
    object_folder_path: &str,
    object_name: &str,
    path: &str,
    fallback_name: &str,
) -> Vec<String> {
    TerminalFolderResolver::relative_segments_for_anchors(
        &[object_folder_path, object_name],
        path,
        fallback_name,
    )
}

pub(crate) fn split_segments(path: &str) -> Vec<String> {
    TerminalFolderResolver::split_segments(path)
}
