use std::collections::HashMap;

use crate::modules::catalog::api::domain::objects::ObjectRuntimeDescriptor;
use crate::modules::catalog::api::sqlite::object::get_runtime_descriptors_for_folder_path_keys;
use crate::modules::library::api::sqlite::mods::{
    get_safety_for_folder_subtree, SafetyClassification,
};
use crate::shared::errors::AppError;
use crate::shared::path_key::{folder_path_key, key_and_ancestors};

/// Owners pre-resolved into the canonical key space once per request. Matching
/// starts at the deepest folder key, then walks its ancestors. This preserves
/// nearest-owner precedence without scanning every owner for every folder.
pub(super) struct OwnerIndex {
    entries: HashMap<String, ObjectRuntimeDescriptor>,
}

impl OwnerIndex {
    pub(super) fn build(owners: Vec<ObjectRuntimeDescriptor>, mods_path: &str) -> Self {
        let mut entries = HashMap::with_capacity(owners.len());
        for owner in owners {
            let key = folder_path_key(&owner.folder_path, Some(mods_path));
            if !key.is_empty() {
                // The previous longest-match scan kept the first descriptor
                // for duplicate keys, so preserve that deterministic tie rule.
                entries.entry(key).or_insert(owner);
            }
        }
        Self { entries }
    }

    pub(super) fn resolve(&self, folder_key: &str) -> Option<&ObjectRuntimeDescriptor> {
        key_and_ancestors(folder_key).find_map(|candidate| self.entries.get(candidate))
    }
}

/// Folds each classified key into `(contains_safe, contains_unsafe)` for itself
/// and every ancestor, so parent navigation can show mixed-safety folders.
pub(super) fn aggregate_safety(
    known_safety: &HashMap<String, SafetyClassification>,
) -> HashMap<String, (bool, bool)> {
    let mut aggregate_safety = HashMap::<String, (bool, bool)>::new();
    for (key, classification) in known_safety {
        if !classification.is_classified {
            continue;
        }

        for ancestor in key_and_ancestors(key) {
            let aggregate = aggregate_safety.entry(ancestor.to_string()).or_default();
            if classification.is_safe {
                aggregate.0 = true;
            } else {
                aggregate.1 = true;
            }
        }
    }
    aggregate_safety
}

/// Adds the same owner and safety fields as a full listing, but scopes DB work
/// to one selected folder and its ancestor/subtree keys. Preview requests must
/// never load the game-wide owner or safety registries.
pub async fn enrich_mod_folder_for_game(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_path: &str,
    folder: &mut crate::modules::workspace::application::explorer::types::ModFolder,
) -> Result<(), AppError> {
    let folder_key = folder_path_key(&folder.path, Some(mods_path));
    if folder_key.is_empty() {
        return Ok(());
    }

    let owner_keys = key_and_ancestors(&folder_key)
        .map(str::to_string)
        .collect::<Vec<_>>();
    let (owners, safety) = tokio::try_join!(
        get_runtime_descriptors_for_folder_path_keys(pool, game_id, &owner_keys),
        get_safety_for_folder_subtree(pool, game_id, &folder_key),
    )?;

    let owner_index = OwnerIndex::build(owners, mods_path);
    if let Some(owner) = owner_index.resolve(&folder_key) {
        folder.owner_object_id = Some(owner.id.clone());
        folder.owner_object_folder_path = Some(owner.folder_path.clone());
    }

    if let Some(classification) = safety.get(&folder_key) {
        folder.is_safe = classification.is_safe;
        folder.is_safety_classified = classification.is_classified;
    }
    if let Some((contains_safe, contains_unsafe)) = aggregate_safety(&safety).get(&folder_key) {
        folder.contains_safe_mods = *contains_safe;
        folder.contains_unsafe_mods = *contains_unsafe;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{aggregate_safety, OwnerIndex};
    use crate::modules::catalog::api::domain::objects::ObjectRuntimeDescriptor;
    use crate::modules::library::api::sqlite::mods::SafetyClassification;
    use std::collections::HashMap;

    #[test]
    fn aggregates_mixed_descendant_safety_for_parent_navigation() {
        let known = HashMap::from([
            (
                "alice/variants/safe".to_string(),
                SafetyClassification {
                    is_safe: true,
                    is_classified: true,
                },
            ),
            (
                "alice/variants/unsafe".to_string(),
                SafetyClassification {
                    is_safe: false,
                    is_classified: true,
                },
            ),
            (
                "unknown".to_string(),
                SafetyClassification {
                    is_safe: true,
                    is_classified: false,
                },
            ),
        ]);

        let aggregate = aggregate_safety(&known);
        assert_eq!(aggregate.get("alice"), Some(&(true, true)));
        assert_eq!(aggregate.get("alice/variants"), Some(&(true, true)));
        assert_eq!(aggregate.get("unknown"), None);
    }

    fn owner(id: &str, folder_path: &str) -> ObjectRuntimeDescriptor {
        ObjectRuntimeDescriptor {
            id: id.to_string(),
            name: id.to_string(),
            folder_path: folder_path.to_string(),
            folder_path_key: folder_path.to_string(),
            matched_entry_key: None,
            matched_alias_name: None,
            object_type: "Character".to_string(),
            thumbnail_path: None,
        }
    }

    #[test]
    fn resolves_the_nearest_nested_owner_from_the_normalized_key_index() {
        let temp = tempfile::tempdir().expect("temp directory");
        let mods_path = temp.path().join("Mods");
        let mods_path = mods_path.to_string_lossy().to_string();
        let owners = vec![owner("alice", "Alice"), owner("variant", "Alice/Variant")];
        let index = OwnerIndex::build(owners, &mods_path);
        let folder_key = crate::shared::path_key::folder_path_key(
            &std::path::Path::new(&mods_path)
                .join("Alice")
                .join("Variant")
                .join("Blue")
                .to_string_lossy(),
            Some(&mods_path),
        );

        assert_eq!(
            index
                .resolve(&folder_key)
                .map(|descriptor| descriptor.id.as_str()),
            Some("variant")
        );
    }
}
