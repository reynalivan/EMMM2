//! Pure INI hash to canonical skin classifier for sub-skin isolation (Phase-1 spike).

use crate::modules::games::api::domain::models::{CustomSkinsPayload, HashDbPayload};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetSkinSource {
    Auto,
    Manual,
}

fn build_canonical_skin_lookup(
    custom_skins: Option<&CustomSkinsPayload>,
) -> HashMap<String, String> {
    let mut lookup = HashMap::new();
    lookup.insert("default".to_string(), "Default".to_string());
    if let Some(payload) = custom_skins {
        for skin in &payload.0 {
            let trimmed_name = skin.name.trim();
            if trimmed_name.is_empty() {
                continue;
            }
            lookup
                .entry(trimmed_name.to_ascii_lowercase())
                .or_insert_with(|| trimmed_name.to_string());
            for alias in &skin.aliases {
                let trimmed_alias = alias.trim();
                if !trimmed_alias.is_empty() {
                    lookup
                        .entry(trimmed_alias.to_ascii_lowercase())
                        .or_insert_with(|| trimmed_name.to_string());
                }
            }
        }
    }
    lookup
}

fn canonicalize_skin_key(raw_key: &str, lookup: &HashMap<String, String>) -> Option<String> {
    let trimmed = raw_key.trim();
    if trimmed.is_empty() {
        return None;
    }
    lookup
        .get(&trimmed.to_ascii_lowercase())
        .cloned()
        .or_else(|| Some(trimmed.to_string()))
}

/// Infer an unambiguous target skin key by matching a mod's INI hashes against `objects.hash_db`.
///
/// Fold any `custom_skins[].aliases` keys in `hash_db` onto their canonical `custom_skins[].name`
/// so alias entries referencing the same hash do not trigger a false ambiguity tie.
/// Returns `None` when no hashes match or when hashes span multiple distinct canonical skins
/// (conservative fallback for shared/base texture or cross-skin packs).
pub fn infer_target_skin(
    ini_hashes: &[String],
    hash_db: &HashDbPayload,
    custom_skins: Option<&CustomSkinsPayload>,
) -> Option<String> {
    if ini_hashes.is_empty() || hash_db.0.is_empty() {
        return None;
    }

    let lookup = build_canonical_skin_lookup(custom_skins);
    let normalized_ini_hashes: BTreeSet<String> = ini_hashes
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    if normalized_ini_hashes.is_empty() {
        return None;
    }

    let mut matched_skins: BTreeSet<String> = BTreeSet::new();
    for (skin_key, hashes) in &hash_db.0 {
        let Some(canonical_skin) = canonicalize_skin_key(skin_key, &lookup) else {
            continue;
        };
        let has_hit = hashes
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .any(|h| !h.is_empty() && normalized_ini_hashes.contains(&h));
        if has_hit {
            matched_skins.insert(canonical_skin);
        }
    }

    if matched_skins.len() == 1 {
        matched_skins.into_iter().next()
    } else {
        None
    }
}

/// Resolve the effective `(target_skin, source)` respecting manual overrides over auto inference.
pub fn resolve_effective_target_skin(
    manual_override: Option<&str>,
    ini_hashes: &[String],
    hash_db: &HashDbPayload,
    custom_skins: Option<&CustomSkinsPayload>,
) -> (Option<String>, TargetSkinSource) {
    if let Some(manual) = manual_override.map(str::trim).filter(|s| !s.is_empty()) {
        return (Some(manual.to_string()), TargetSkinSource::Manual);
    }
    (
        infer_target_skin(ini_hashes, hash_db, custom_skins),
        TargetSkinSource::Auto,
    )
}

/// Canonical lowercase slot key for a mod's `target_skin`.
/// `None` or blank maps to `"__shared__"`.
/// Shared mods conflict with every concrete skin in `filter_sibling_paths_by_target_skin`,
/// so randomizer and sibling-isolation helpers must check this rule explicitly.
pub fn skin_slot_key(target_skin: Option<&str>) -> String {
    target_skin
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "__shared__".to_string())
}

const MAX_SKIN_INI_FILES: usize = 64;
const MAX_SKIN_INI_DEPTH: usize = 6;
const MAX_SKIN_INI_BYTES: usize = 512 * 1024;

/// Recursively collects INI texture/buffer hashes under `root` while skipping
/// dot-prefixed directories and symlinks/reparse points, reusing the bounded
/// `deep_matcher` decoder and hash extractor.
pub fn collect_ini_hashes_bounded(root: &std::path::Path) -> Vec<String> {
    let mut hashes = Vec::new();
    let mut files_seen = 0usize;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if files_seen >= MAX_SKIN_INI_FILES || depth > MAX_SKIN_INI_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if files_seen >= MAX_SKIN_INI_FILES {
                break;
            }
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
            }
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_type.is_dir() {
                if !file_name.starts_with('.') && depth < MAX_SKIN_INI_DEPTH {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let is_ini = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"));
            if !is_ini {
                continue;
            }
            files_seen += 1;
            if let Ok(decoded) = crate::modules::matching::api::deep_matcher::analysis::content::decode_ini_content_with_cap(&path, Some(MAX_SKIN_INI_BYTES)) {
                hashes.extend(
                    crate::modules::matching::api::deep_matcher::analysis::content::extract_hashes_from_ini_text(&decoded),
                );
            }
        }
    }
    hashes
}

/// Re-infers `target_skin` for every `'auto'` mod owned by `object_id` (or a single
/// subset when `mod_ids` is provided), preserving all `'manual'` overrides.
pub async fn reinfer_auto_target_skins_for_object(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_id: &str,
    mods_root: &std::path::Path,
    only_mod_ids: Option<&[String]>,
) -> usize {
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT hash_db, custom_skins FROM objects WHERE game_id = ? AND id = ?")
            .bind(game_id)
            .bind(object_id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let Some((hash_db_raw, custom_skins_raw)) = row else {
        return 0;
    };
    let Some(hash_db) = hash_db_raw
        .as_deref()
        .and_then(|raw| serde_json::from_str::<HashDbPayload>(raw).ok())
    else {
        return 0;
    };
    if hash_db.0.is_empty() {
        return 0;
    }
    let custom_skins: Option<CustomSkinsPayload> = custom_skins_raw
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok());

    let mods: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, folder_path FROM mods WHERE game_id = ? AND object_id = ? AND target_skin_source = 'auto'",
    )
    .bind(game_id)
    .bind(object_id)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let mut updated = 0usize;
    for (mod_id, folder_path) in mods {
        if let Some(filter) = only_mod_ids {
            if !filter.iter().any(|id| id == &mod_id) {
                continue;
            }
        }
        let mod_dir = {
            let p = std::path::Path::new(&folder_path);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                mods_root.join(p)
            }
        };
        if !mod_dir.is_dir() {
            continue;
        }
        let ini_hashes = tokio::task::spawn_blocking(move || collect_ini_hashes_bounded(&mod_dir))
            .await
            .unwrap_or_default();
        let inferred = infer_target_skin(&ini_hashes, &hash_db, custom_skins.as_ref());
        if sqlx::query(
            "UPDATE mods SET target_skin = ?, target_skin_source = 'auto' WHERE game_id = ? AND id = ? AND target_skin_source = 'auto'",
        )
        .bind(&inferred)
        .bind(game_id)
        .bind(&mod_id)
        .execute(pool)
        .await
        .is_ok()
        {
            updated += 1;
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::games::api::domain::models::StoredCustomSkin;

    fn amber_fixture() -> (HashDbPayload, CustomSkinsPayload) {
        let mut map = HashMap::new();
        map.insert("Default".to_string(), vec!["a2ea4b2d".to_string()]);
        map.insert("100% Outrider".to_string(), vec!["557b2eff".to_string()]);
        map.insert("Amber2".to_string(), vec!["557b2eff".to_string()]);
        let skins = CustomSkinsPayload(vec![StoredCustomSkin {
            name: "100% Outrider".to_string(),
            aliases: vec!["AmberCN".to_string(), "Amber2".to_string()],
            thumbnail_skin_path: None,
            rarity: Some("4".to_string()),
        }]);
        (HashDbPayload(map), skins)
    }

    #[test]
    fn folds_skin_aliases_to_canonical_name_without_ambiguity() {
        let (hash_db, skins) = amber_fixture();
        assert_eq!(
            infer_target_skin(&["557B2EFF".to_string()], &hash_db, Some(&skins)),
            Some("100% Outrider".to_string())
        );
        assert_eq!(
            infer_target_skin(&["a2ea4b2d".to_string()], &hash_db, Some(&skins)),
            Some("Default".to_string())
        );
    }

    #[test]
    fn shared_or_cross_skin_hashes_return_none_for_safety() {
        let (hash_db, skins) = amber_fixture();
        assert_eq!(
            infer_target_skin(
                &["a2ea4b2d".to_string(), "557b2eff".to_string()],
                &hash_db,
                Some(&skins)
            ),
            None
        );
        assert_eq!(
            infer_target_skin(&["deadbeef".to_string()], &hash_db, Some(&skins)),
            None
        );
        assert_eq!(
            infer_target_skin(&["557b2eff".to_string()], &HashDbPayload::default(), None),
            None
        );
    }

    #[test]
    fn manual_override_is_preserved_over_auto_inference() {
        let (hash_db, skins) = amber_fixture();
        let (skin, source) = resolve_effective_target_skin(
            Some("Default"),
            &["557b2eff".to_string()],
            &hash_db,
            Some(&skins),
        );
        assert_eq!(skin.as_deref(), Some("Default"));
        assert_eq!(source, TargetSkinSource::Manual);
    }

    #[test]
    fn collect_ini_hashes_bounded_recurses_and_skips_dot_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("Sub");
        let hidden = dir.path().join(".hidden");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&hidden).unwrap();
        std::fs::write(
            nested.join("skin.ini"),
            "[TextureOverrideBody]\nhash = 557b2eff\n",
        )
        .unwrap();
        std::fs::write(
            hidden.join("ignored.ini"),
            "[TextureOverrideHidden]\nhash = deadbeef\n",
        )
        .unwrap();

        let hashes = collect_ini_hashes_bounded(dir.path());
        assert!(hashes.iter().any(|h| h.eq_ignore_ascii_case("557b2eff")));
        assert!(!hashes.iter().any(|h| h.eq_ignore_ascii_case("deadbeef")));
    }
}
