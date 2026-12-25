use super::*;

#[derive(Debug, Clone)]
pub(super) struct FallbackCandidate {
    pub(super) mod_path: ModFolderPath,
    pub(super) sentinels: Vec<matcher::RuntimeSentinel>,
    pub(super) keybinds: Vec<crate::modules::library::api::ini::document::KeyBinding>,
    pub(super) cycle_summaries: BTreeMap<String, String>,
    pub(super) control_labels: BTreeMap<String, String>,
    pub(super) has_lock_guard: bool,
    pub(super) has_builtin_hud: bool,
    pub(super) help_key: Option<String>,
}

#[derive(Debug)]
pub(super) struct FallbackPanel {
    pub(super) name: String,
    pub(super) sentinels: Vec<matcher::RuntimeSentinel>,
    pub(super) sources: Vec<generator::SourceKeyBinding>,
    pub(super) matched_mod_paths: Vec<ModFolderPath>,
}

pub(super) fn fallback_sentinels(
    targets: &[harvester::HarvestedTarget],
) -> Vec<matcher::RuntimeSentinel> {
    matcher::select_geometry_first_sentinels(targets.iter().map(|target| {
        matcher::RuntimeSentinel {
            hash: target.hash.clone(),
            resource_kind: target.resource_kind,
            callback_slot: target.callback_slot.clone(),
            match_first_index: target.match_first_index,
            source: matcher::RuntimeSentinelSource::Harvest {
                section_name: target.section_name.clone(),
                file_path: target.file_path.clone(),
            },
        }
    }))
}

pub(super) fn fallback_is_geometry(candidate: &FallbackCandidate) -> bool {
    candidate.sentinels.first().is_some_and(|sentinel| {
        matches!(
            sentinel.resource_kind,
            RuntimeResourceKind::PositionVb
                | RuntimeResourceKind::DrawVb
                | RuntimeResourceKind::VertexBuffer
        )
    })
}

pub(super) fn same_sentinel(
    left: &matcher::RuntimeSentinel,
    right: &matcher::RuntimeSentinel,
) -> bool {
    left.stable_key() == right.stable_key()
}

pub(super) fn fallback_name(paths: &[ModFolderPath]) -> String {
    let mut names: Vec<_> = paths
        .iter()
        .map(|path| path.folder_name().to_string())
        .collect();
    names.sort_by_key(|name| name.to_ascii_lowercase());
    let first = names.first().cloned().unwrap_or_else(|| "Mod".to_string());
    if paths.len() > 1 {
        format!("{first} + {}", paths.len() - 1)
    } else {
        first
    }
}

/// Group fallback mods only when their selected geometry observer is shared.
/// Index/texture collisions remain excluded instead of inventing ownership.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct FallbackDiagnostics {
    pub(super) missing_sentinels: usize,
    pub(super) missing_keybinds: usize,
    pub(super) ambiguous_hashes: bool,
}

type FallbackPanelGrouping = Option<(Vec<FallbackPanel>, FallbackDiagnostics)>;

pub(super) fn group_fallback_panels(
    mut candidates: Vec<FallbackCandidate>,
    is_current: CurrentGenerationCheck<'_>,
    game_id: &str,
) -> Result<FallbackPanelGrouping, AppError> {
    candidates.sort_by(|left, right| left.mod_path.cmp(&right.mod_path));
    let mut diagnostics = FallbackDiagnostics::default();
    candidates.retain(|candidate| {
        if candidate.sentinels.is_empty() {
            diagnostics.missing_sentinels += 1;
        }
        if candidate.keybinds.is_empty() {
            diagnostics.missing_keybinds += 1;
        }
        !candidate.sentinels.is_empty() && !candidate.keybinds.is_empty()
    });

    let mut parent: Vec<usize> = (0..candidates.len()).collect();
    let mut first_sentinel_owner = BTreeMap::new();
    let mut first_geometry_owner = BTreeMap::new();
    let mut ambiguous = HashSet::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "fallback_grouping", index)?
        {
            return Ok(None);
        }
        let is_geometry = fallback_is_geometry(candidate);
        let sentinel_keys = candidate
            .sentinels
            .iter()
            .map(matcher::RuntimeSentinel::stable_key)
            .collect::<BTreeSet<_>>();
        for key in sentinel_keys {
            if let Some(&other_index) = first_sentinel_owner.get(&key) {
                if !is_geometry {
                    ambiguous.insert(index);
                }
                if !fallback_is_geometry(&candidates[other_index]) {
                    ambiguous.insert(other_index);
                }
            } else {
                first_sentinel_owner.insert(key.clone(), index);
            }

            if is_geometry {
                if let Some(&other_index) = first_geometry_owner.get(&key) {
                    union_find_union(&mut parent, index, other_index);
                } else {
                    first_geometry_owner.insert(key, index);
                }
            }
        }
    }
    if !ambiguous.is_empty() {
        diagnostics.ambiguous_hashes = true;
    }

    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..candidates.len() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "fallback_materialize", index)?
        {
            return Ok(None);
        }
        if ambiguous.contains(&index) {
            continue;
        }
        let root = union_find_root(&mut parent, index);
        groups.entry(root).or_default().push(index);
    }

    let mut panels = Vec::new();
    for indices in groups.into_values() {
        let mut paths = Vec::new();
        let mut sentinels = Vec::new();
        let mut sources = Vec::new();
        for index in indices {
            let candidate = &candidates[index];
            paths.push(candidate.mod_path.clone());
            sentinels.extend(candidate.sentinels.clone());
            sources.push(generator::SourceKeyBinding {
                mod_name: candidate.mod_path.folder_name().to_string(),
                keybinds: candidate.keybinds.clone(),
                cycle_summaries: candidate.cycle_summaries.clone(),
                control_labels: candidate.control_labels.clone(),
                has_lock_guard: candidate.has_lock_guard,
                has_builtin_hud: candidate.has_builtin_hud,
                help_key: candidate.help_key.clone(),
            });
        }
        sentinels.sort_by_key(|sentinel| sentinel.stable_key());
        sentinels.dedup_by(|left, right| same_sentinel(left, right));
        sources.sort_by(|left, right| {
            left.mod_name
                .to_ascii_lowercase()
                .cmp(&right.mod_name.to_ascii_lowercase())
        });
        panels.push(FallbackPanel {
            name: fallback_name(&paths),
            sentinels,
            sources,
            matched_mod_paths: paths,
        });
    }
    panels.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(Some((panels, diagnostics)))
}

pub(super) fn union_find_root(parent: &mut [usize], index: usize) -> usize {
    if parent[index] != index {
        let root = union_find_root(parent, parent[index]);
        parent[index] = root;
    }
    parent[index]
}

pub(super) fn union_find_union(parent: &mut [usize], left: usize, right: usize) {
    let left_root = union_find_root(parent, left);
    let right_root = union_find_root(parent, right);
    if left_root != right_root {
        parent[right_root] = left_root;
    }
}
