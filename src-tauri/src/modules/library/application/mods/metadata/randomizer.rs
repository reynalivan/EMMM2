use super::conflicts_for_enabled_paths;
use crate::modules::catalog::api::domain::objects::RandomizerMode;
use crate::modules::games::api::domain::models::ItemStatus;
use crate::modules::settings::api::config::ConfigService;
use crate::platform::images::thumbnail_cache::ThumbnailCache;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Debug, Serialize, Deserialize, specta::Type)]
pub struct RandomModProposal {
    pub object_id: String,
    pub object_name: String,
    pub object_type: Option<String>,
    pub mode: RandomizerLoadoutMode,
    pub is_safe: bool,
    pub active_mod_names: Vec<String>,
    pub mod_id: String,
    pub name: String,
    pub thumbnail_path: Option<String>,
    pub folder_path: String,
    #[serde(default)]
    pub is_vanilla: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub target_skin: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RandomizerLoadoutMode {
    Exclusive,
    Additive,
}

fn effective_mode(
    object_type: Option<&str>,
    override_value: Option<&str>,
) -> RandomizerLoadoutMode {
    match override_value.and_then(RandomizerMode::from_persisted) {
        Some(RandomizerMode::Exclusive) => RandomizerLoadoutMode::Exclusive,
        Some(RandomizerMode::Additive) => RandomizerLoadoutMode::Additive,
        Some(RandomizerMode::Default) | None => match object_type {
            Some("Character" | "Weapon") => RandomizerLoadoutMode::Exclusive,
            _ => RandomizerLoadoutMode::Additive,
        },
    }
}

/// Safety scope selected in the global explorer controls and enforced by both
/// randomizer generation and loadout application.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RandomizerSafetyFilter {
    All,
    Safe,
    Unsafe,
}

impl RandomizerSafetyFilter {
    pub fn allows(self, is_safe: bool) -> bool {
        match self {
            Self::All => true,
            Self::Safe => is_safe,
            Self::Unsafe => !is_safe,
        }
    }

    pub fn allows_for_mode(
        self,
        is_safe: bool,
        safety_source: Option<&str>,
        safe_mode_active: bool,
    ) -> bool {
        if safe_mode_active {
            return is_safe
                && safety_source.is_some_and(|source| {
                    let trimmed = source.trim();
                    !trimmed.is_empty()
                        && trimmed != crate::shared::safety_constants::SAFETY_SOURCE_UNKNOWN
                });
        }
        self.allows(is_safe)
    }
}

/// Object categories included in one randomizer roll.
#[derive(Debug, Clone, Deserialize, Serialize, specta::Type, PartialEq, Eq)]
pub struct RandomizerScope {
    pub categories: Vec<crate::modules::ingestion::api::import_batch::types::StableCategory>,
    pub include_unclassified: bool,
}

impl RandomizerScope {
    pub fn validate(&self) -> Result<(), AppError> {
        if self.categories.is_empty() && !self.include_unclassified {
            return Err(AppError::Validation(
                "Select at least one randomizer scope".to_string(),
            ));
        }

        if self
            .categories
            .iter()
            .enumerate()
            .any(|(index, category)| self.categories[..index].contains(category))
        {
            return Err(AppError::Validation(
                "A randomizer scope cannot contain duplicate categories".to_string(),
            ));
        }

        Ok(())
    }

    fn category_names(&self) -> Vec<&'static str> {
        self.categories
            .iter()
            .map(|category| category.as_str())
            .collect()
    }
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct SuggestRandomModsInput {
    pub game_id: String,
    pub safety_filter: RandomizerSafetyFilter,
    pub scope: RandomizerScope,
    /// The last three selected ids per Object in the current modal session.
    pub recent_mod_ids_by_object: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub excluded_object_ids: Vec<String>,
    #[serde(default)]
    pub include_vanilla_chance: bool,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct RandomizedLoadoutBackupInput {
    pub collection_name: String,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct ApplyRandomizedLoadoutInput {
    pub game_id: String,
    pub mod_ids: Vec<String>,
    pub safety_filter: RandomizerSafetyFilter,
    pub scope: RandomizerScope,
    pub backup: Option<RandomizedLoadoutBackupInput>,
    pub preview_fingerprint: String,
    #[serde(default)]
    pub vanilla_object_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct PreviewRandomizedLoadoutInput {
    pub game_id: String,
    pub mod_ids: Vec<String>,
    pub safety_filter: RandomizerSafetyFilter,
    pub scope: RandomizerScope,
    #[serde(default)]
    pub vanilla_object_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct RandomizedLoadoutPreviewItem {
    pub object_id: String,
    pub object_name: String,
    pub object_type: Option<String>,
    pub mode: RandomizerLoadoutMode,
    pub selected_mod_name: String,
    pub selected_mod_id: String,
    pub active_mod_names: Vec<String>,
    pub disable_count: u32,
    #[serde(default)]
    pub is_vanilla: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub target_skin: Option<String>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct RandomizedLoadoutPreview {
    pub fingerprint: String,
    pub items: Vec<RandomizedLoadoutPreviewItem>,
    pub enable_count: u32,
    pub disable_count: u32,
    pub unsafe_mod_names: Vec<String>,
    pub runtime_conflicts: Vec<crate::modules::workspace::api::scanner::conflict::ConflictInfo>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct RandomizedLoadoutBackupResult {
    pub collection_id: String,
    pub collection_name: String,
    pub reused: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ApplyRandomizedLoadoutResult {
    pub impact: crate::modules::workspace::api::domain::workspace::WorkspaceImpact,
    pub backup: Option<RandomizedLoadoutBackupResult>,
    pub sync_warning: Option<
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning,
    >,
    pub history_warning: Option<String>,
}

fn path_has_hidden_segment(path: &str) -> bool {
    path.split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .any(|segment| segment.starts_with('.'))
}

fn path_is_effectively_disabled(path: &str) -> bool {
    path.split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .any(crate::modules::workspace::api::domain::normalizer::is_disabled_folder)
}

pub(super) fn is_randomizer_candidate(status: ItemStatus, folder_path: &str) -> bool {
    if path_has_hidden_segment(folder_path) {
        return false;
    }

    // Reconciliation stores a terminal folder's own status, while a disabled
    // parent can make an otherwise enabled row inactive. Treat both forms as
    // eligible so randomizer proposals represent the runtime state on disk.
    status == ItemStatus::Disabled || path_is_effectively_disabled(folder_path)
}

#[cfg(test)]
pub async fn suggest_random_mods(
    pool: &SqlitePool,
    input: &SuggestRandomModsInput,
) -> Result<Vec<RandomModProposal>, AppError> {
    suggest_random_mods_for_mode(pool, input, false).await
}

pub async fn suggest_random_mods_for_mode(
    pool: &SqlitePool,
    input: &SuggestRandomModsInput,
    safe_mode_active: bool,
) -> Result<Vec<RandomModProposal>, AppError> {
    use rand::{seq::SliceRandom, Rng};

    enum RolledProposalChoice {
        Mod {
            object_id: String,
            candidate: crate::modules::library::adapters::sqlite::mods::RandomizerModCandidate,
        },
        Vanilla {
            object_id: String,
            object_name: String,
            object_type: Option<String>,
            mode: RandomizerLoadoutMode,
        },
    }

    input.scope.validate()?;
    let persisted_history =
        crate::modules::library::adapters::sqlite::mods::get_recent_randomizer_history(
            pool,
            &input.game_id,
        )
        .await?;
    let excluded = input
        .excluded_object_ids
        .iter()
        .collect::<std::collections::HashSet<_>>();
    let category_names = input.scope.category_names();
    let candidates = crate::modules::library::adapters::sqlite::mods::get_randomizer_candidates(
        pool,
        &input.game_id,
        &category_names,
        input.scope.include_unclassified,
    )
    .await?;
    let mods_root = crate::modules::games::api::sqlite::game::get_mod_path(pool, &input.game_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Game not found or has no mods path".to_string()))?;
    let mut candidates_by_slot = BTreeMap::<(String, String), Vec<_>>::new();

    for candidate in candidates {
        if is_randomizer_candidate(candidate.status, &candidate.folder_path)
            && input.safety_filter.allows_for_mode(
                candidate.is_safe,
                candidate.safety_source.as_deref(),
                safe_mode_active,
            )
            && !excluded.contains(&candidate.object_id)
        {
            let slot = crate::modules::library::application::ini::skin_inference::skin_slot_key(
                candidate.target_skin.as_deref(),
            );
            candidates_by_slot
                .entry((candidate.object_id.clone(), slot))
                .or_default()
                .push(candidate);
        }
    }

    let selected = {
        let mut rng = rand::thread_rng();
        let mut vanilla_objects = std::collections::HashSet::<String>::new();
        let mut non_vanilla_exclusive_objects = std::collections::HashSet::<String>::new();
        candidates_by_slot
            .into_iter()
            .filter_map(|((object_id, _slot), candidates)| {
                if vanilla_objects.contains(&object_id) {
                    return None;
                }
                let recent = input
                    .recent_mod_ids_by_object
                    .get(&object_id)
                    .into_iter()
                    .flatten()
                    .chain(persisted_history.get(&object_id).into_iter().flatten())
                    .collect::<std::collections::HashSet<_>>();
                let alternatives = candidates
                    .iter()
                    .filter(|candidate| !recent.contains(&candidate.id))
                    .collect::<Vec<_>>();
                let selection_pool = if alternatives.is_empty() {
                    candidates.iter().collect::<Vec<_>>()
                } else {
                    alternatives
                };
                let first_candidate = &candidates[0];
                let mode = effective_mode(
                    first_candidate.object_type.as_deref(),
                    first_candidate.randomizer_mode.as_deref(),
                );
                if input.include_vanilla_chance
                    && mode == RandomizerLoadoutMode::Exclusive
                    && !non_vanilla_exclusive_objects.contains(&object_id)
                {
                    let pick = rng.gen_range(0..=selection_pool.len());
                    if pick == selection_pool.len() {
                        vanilla_objects.insert(object_id.clone());
                        Some(RolledProposalChoice::Vanilla {
                            object_id,
                            object_name: first_candidate.object_name.clone(),
                            object_type: first_candidate.object_type.clone(),
                            mode,
                        })
                    } else {
                        non_vanilla_exclusive_objects.insert(object_id.clone());
                        Some(RolledProposalChoice::Mod {
                            object_id,
                            candidate: selection_pool[pick].clone(),
                        })
                    }
                } else {
                    if mode == RandomizerLoadoutMode::Exclusive {
                        non_vanilla_exclusive_objects.insert(object_id.clone());
                    }
                    selection_pool
                        .choose(&mut rng)
                        .map(|candidate| RolledProposalChoice::Mod {
                            object_id,
                            candidate: (*candidate).clone(),
                        })
                }
            })
            .collect::<Vec<_>>()
    };

    let mut proposals = Vec::with_capacity(selected.len());
    for entry in selected {
        match entry {
            RolledProposalChoice::Vanilla {
                object_id,
                object_name,
                object_type,
                mode,
            } => {
                let active_mod_names =
                    crate::modules::library::adapters::sqlite::mods::get_effectively_enabled_mod_names(
                        pool,
                        &input.game_id,
                        &object_id,
                    )
                    .await?;
                if active_mod_names.is_empty() {
                    continue;
                }
                proposals.push(RandomModProposal {
                    mod_id: format!("vanilla:{object_id}"),
                    object_id,
                    object_name,
                    object_type,
                    mode,
                    is_safe: true,
                    active_mod_names,
                    name: "Vanilla".to_string(),
                    thumbnail_path: None,
                    folder_path: String::new(),
                    is_vanilla: true,
                    target_skin: None,
                });
            }
            RolledProposalChoice::Mod {
                object_id,
                candidate,
            } => {
                let stored_path = Path::new(&candidate.folder_path);
                let absolute_path = if stored_path.is_absolute() {
                    stored_path.to_path_buf()
                } else {
                    Path::new(&mods_root).join(stored_path)
                };
                let thumbnail_path = ThumbnailCache::resolve(&absolute_path.to_string_lossy())
                    .await
                    .ok()
                    .flatten();
                proposals.push(RandomModProposal {
                    active_mod_names:
                        crate::modules::library::adapters::sqlite::mods::get_effectively_enabled_mod_names_for_skin(
                            pool,
                            &input.game_id,
                            &object_id,
                            candidate.target_skin.as_deref(),
                        )
                        .await?,
                    mode: effective_mode(
                        candidate.object_type.as_deref(),
                        candidate.randomizer_mode.as_deref(),
                    ),
                    is_safe: candidate.is_safe,
                    object_id,
                    object_name: candidate.object_name,
                    object_type: candidate.object_type,
                    mod_id: candidate.id,
                    name: candidate.actual_name,
                    thumbnail_path,
                    folder_path: candidate.folder_path,
                    is_vanilla: false,
                    target_skin: candidate.target_skin,
                });
            }
        }
    }

    Ok(proposals)
}

async fn validated_randomizer_candidates(
    pool: &SqlitePool,
    game_id: &str,
    mod_ids: &[String],
    safety_filter: RandomizerSafetyFilter,
    scope: &RandomizerScope,
    safe_mode_active: bool,
    has_vanilla_targets: bool,
) -> Result<Vec<crate::modules::library::adapters::sqlite::mods::RandomizerModCandidate>, AppError>
{
    scope.validate()?;
    if mod_ids.is_empty() {
        if has_vanilla_targets {
            return Ok(Vec::new());
        }
        return Err(AppError::Validation(
            "Select at least one random mod before applying".to_string(),
        ));
    }
    let unique_ids = mod_ids.iter().collect::<std::collections::HashSet<_>>();
    if unique_ids.len() != mod_ids.len() {
        return Err(AppError::Validation(
            "A randomized loadout cannot contain the same mod twice".to_string(),
        ));
    }
    let category_names = scope.category_names();
    let candidates =
        crate::modules::library::adapters::sqlite::mods::get_randomizer_candidates_by_ids(
            pool,
            game_id,
            mod_ids,
            &category_names,
            scope.include_unclassified,
        )
        .await?;
    if candidates.len() != mod_ids.len() {
        return Err(AppError::Validation(
            "One or more selected mods are no longer eligible for this game".to_string(),
        ));
    }
    let mut seen_objects = std::collections::HashSet::new();
    for candidate in &candidates {
        if !is_randomizer_candidate(candidate.status, &candidate.folder_path)
            || !safety_filter.allows_for_mode(
                candidate.is_safe,
                candidate.safety_source.as_deref(),
                safe_mode_active,
            )
        {
            return Err(AppError::Validation(format!(
                "Selected mod '{}' no longer matches the randomizer filter",
                candidate.actual_name
            )));
        }
        let slot = crate::modules::library::application::ini::skin_inference::skin_slot_key(
            candidate.target_skin.as_deref(),
        );
        if !seen_objects.insert((candidate.object_id.clone(), slot)) {
            return Err(AppError::Validation(
                "A randomized loadout can select only one mod per Object and sub-skin".to_string(),
            ));
        }
    }
    Ok(candidates)
}

async fn validated_vanilla_objects(
    pool: &SqlitePool,
    game_id: &str,
    vanilla_object_ids: &[String],
    candidates: &[crate::modules::library::adapters::sqlite::mods::RandomizerModCandidate],
    scope: &RandomizerScope,
) -> Result<Vec<crate::modules::library::adapters::sqlite::mods::RandomizerVanillaObject>, AppError>
{
    if vanilla_object_ids.is_empty() {
        return Ok(Vec::new());
    }
    let unique_vanilla = vanilla_object_ids
        .iter()
        .collect::<std::collections::HashSet<_>>();
    if unique_vanilla.len() != vanilla_object_ids.len() {
        return Err(AppError::Validation(
            "A randomized loadout cannot list the same vanilla Object twice".to_string(),
        ));
    }
    for candidate in candidates {
        if unique_vanilla.contains(&candidate.object_id) {
            return Err(AppError::Validation(format!(
                "Object '{}' cannot select both a mod and Vanilla",
                candidate.object_name
            )));
        }
    }
    let category_names = scope.category_names();
    let vanilla_objects =
        crate::modules::library::adapters::sqlite::mods::get_randomizer_vanilla_objects_by_ids(
            pool,
            game_id,
            vanilla_object_ids,
            &category_names,
            scope.include_unclassified,
        )
        .await?;
    if vanilla_objects.len() != vanilla_object_ids.len() {
        return Err(AppError::Validation(
            "One or more selected vanilla Objects are no longer eligible for this scope"
                .to_string(),
        ));
    }
    for vanilla_object in &vanilla_objects {
        if effective_mode(
            vanilla_object.object_type.as_deref(),
            vanilla_object.randomizer_mode.as_deref(),
        ) != RandomizerLoadoutMode::Exclusive
        {
            return Err(AppError::Validation(format!(
                "Vanilla switch applies only to exclusive Objects ('{}')",
                vanilla_object.object_name
            )));
        }
    }
    Ok(vanilla_objects)
}

pub async fn preview_randomized_loadout(
    config: &ConfigService,
    pool: &SqlitePool,
    input: &PreviewRandomizedLoadoutInput,
) -> Result<RandomizedLoadoutPreview, AppError> {
    let safe_mode_active = config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&input.game_id);
    let candidates = validated_randomizer_candidates(
        pool,
        &input.game_id,
        &input.mod_ids,
        input.safety_filter,
        &input.scope,
        safe_mode_active,
        !input.vanilla_object_ids.is_empty(),
    )
    .await?;
    let vanilla_objects = validated_vanilla_objects(
        pool,
        &input.game_id,
        &input.vanilla_object_ids,
        &candidates,
        &input.scope,
    )
    .await?;
    let target_paths = candidates
        .iter()
        .map(|candidate| candidate.folder_path.clone())
        .collect::<Vec<_>>();
    let mut exclusive_object_ids = candidates
        .iter()
        .filter(|candidate| {
            effective_mode(
                candidate.object_type.as_deref(),
                candidate.randomizer_mode.as_deref(),
            ) == RandomizerLoadoutMode::Exclusive
        })
        .map(|candidate| candidate.object_id.clone())
        .collect::<std::collections::HashSet<_>>();
    for vanilla_object in &vanilla_objects {
        exclusive_object_ids.insert(vanilla_object.object_id.clone());
    }
    let planned =
        crate::modules::workspace::api::workspace::switch::prepare_randomized_loadout_switch(
            config,
            pool,
            &input.game_id,
            &target_paths,
            &exclusive_object_ids,
        )
        .await?;
    let mods_root = crate::modules::games::api::sqlite::game::get_mod_path(pool, &input.game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game {} has no mods path", input.game_id)))?;
    let mut projected_paths =
        crate::modules::library::adapters::sqlite::mods::get_enabled_mods_paths(
            pool,
            &input.game_id,
        )
        .await?;
    let mut items = Vec::with_capacity(candidates.len());
    let mut unsafe_mod_names = Vec::new();
    let mut fingerprint_parts = Vec::with_capacity(candidates.len());
    let selected_paths: std::collections::HashSet<String> = candidates
        .iter()
        .map(|candidate| candidate.folder_path.to_ascii_lowercase())
        .collect();
    for candidate in candidates {
        let active_mod_names =
            crate::modules::library::adapters::sqlite::mods::get_effectively_enabled_mod_names_for_skin(
                pool,
                &input.game_id,
                &candidate.object_id,
                candidate.target_skin.as_deref(),
            )
            .await?;
        let mode = effective_mode(
            candidate.object_type.as_deref(),
            candidate.randomizer_mode.as_deref(),
        );
        let disable_count = if mode == RandomizerLoadoutMode::Exclusive {
            active_mod_names.len() as u32
        } else {
            0
        };
        if mode == RandomizerLoadoutMode::Exclusive {
            let siblings =
                crate::modules::library::adapters::sqlite::mods::get_enabled_siblings_paths_for_skin(
                    pool,
                    &candidate.object_id,
                    &input.game_id,
                    Some(&candidate.id),
                    candidate.target_skin.as_deref(),
                )
                .await?;
            projected_paths.retain(|path| {
                let stored = path.as_stored();
                selected_paths.contains(&stored.to_ascii_lowercase())
                    || !siblings.iter().any(|sibling| sibling == stored)
            });
        }
        if !projected_paths
            .iter()
            .any(|path| path.as_stored() == candidate.folder_path)
        {
            projected_paths.push(
                crate::modules::system::api::domain::mod_path::ModFolderPath::from_stored(
                    candidate.folder_path.clone(),
                ),
            );
        }
        if !candidate.is_safe {
            unsafe_mod_names.push(candidate.actual_name.clone());
        }
        items.push(RandomizedLoadoutPreviewItem {
            object_id: candidate.object_id,
            object_name: candidate.object_name,
            object_type: candidate.object_type,
            mode,
            selected_mod_name: candidate.actual_name,
            selected_mod_id: candidate.id,
            active_mod_names,
            disable_count,
            is_vanilla: false,
            target_skin: candidate.target_skin,
        });
    }
    for vanilla_object in vanilla_objects {
        let active_mod_names =
            crate::modules::library::adapters::sqlite::mods::get_effectively_enabled_mod_names(
                pool,
                &input.game_id,
                &vanilla_object.object_id,
            )
            .await?;
        let disable_count = active_mod_names.len() as u32;
        let siblings = crate::modules::library::adapters::sqlite::mods::get_enabled_siblings_paths(
            pool,
            &vanilla_object.object_id,
            &input.game_id,
            None,
        )
        .await?;
        projected_paths.retain(|path| !siblings.iter().any(|sibling| sibling == path.as_stored()));
        fingerprint_parts.push(format!("vanilla:{}", vanilla_object.object_id));
        let selected_mod_id = format!("vanilla:{}", vanilla_object.object_id);
        items.push(RandomizedLoadoutPreviewItem {
            object_id: vanilla_object.object_id,
            object_name: vanilla_object.object_name,
            object_type: vanilla_object.object_type,
            mode: RandomizerLoadoutMode::Exclusive,
            selected_mod_name: "Vanilla".to_string(),
            selected_mod_id,
            active_mod_names,
            disable_count,
            is_vanilla: true,
            target_skin: None,
        });
    }
    fingerprint_parts.extend(planned.journal_steps().into_iter().map(
        |(sequence, old_path, new_path)| {
            format!(
                "{sequence}:{}:{}",
                old_path.to_string_lossy(),
                new_path.to_string_lossy()
            )
        },
    ));
    fingerprint_parts.push(format!("{:?}:{:?}", input.safety_filter, input.scope));
    fingerprint_parts.sort();
    let fingerprint = blake3::hash(fingerprint_parts.join("\u{1e}").as_bytes())
        .to_hex()
        .to_string();
    let runtime_conflicts = tokio::task::spawn_blocking(move || {
        conflicts_for_enabled_paths(Path::new(&mods_root), &projected_paths)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?;
    let enable_count = items.iter().filter(|item| !item.is_vanilla).count() as u32;
    let disable_count = items.iter().map(|item| item.disable_count).sum();
    Ok(RandomizedLoadoutPreview {
        fingerprint,
        enable_count,
        disable_count,
        items,
        unsafe_mod_names,
        runtime_conflicts,
    })
}

/// Re-resolves a browser proposal immediately before a randomizer mutation.
/// Client-owned ids are never trusted as paths or as proof of eligibility.
#[cfg(test)]
pub async fn validate_randomized_loadout(
    pool: &SqlitePool,
    input: &ApplyRandomizedLoadoutInput,
) -> Result<Vec<String>, AppError> {
    validate_randomized_loadout_for_mode(pool, input, false).await
}

pub async fn validate_randomized_loadout_for_mode(
    pool: &SqlitePool,
    input: &ApplyRandomizedLoadoutInput,
    safe_mode_active: bool,
) -> Result<Vec<String>, AppError> {
    let candidates = validated_randomizer_candidates(
        pool,
        &input.game_id,
        &input.mod_ids,
        input.safety_filter,
        &input.scope,
        safe_mode_active,
        !input.vanilla_object_ids.is_empty(),
    )
    .await?;
    validated_vanilla_objects(
        pool,
        &input.game_id,
        &input.vanilla_object_ids,
        &candidates,
        &input.scope,
    )
    .await?;
    Ok(candidates
        .into_iter()
        .map(|candidate| candidate.folder_path)
        .collect())
}
