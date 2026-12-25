use std::collections::{HashMap, HashSet};

use crate::modules::matching::application::deep_matcher::analysis::indexes::MatcherIndexes;
use crate::modules::matching::application::deep_matcher::models::types::{DbEntry, EntryKind};
use crate::modules::workspace::api::domain::normalizer;
use crate::modules::workspace::api::scanner::sync::helpers::canonical_entry_key;
use crate::shared::errors::ScannerError;

/// The Master DB containing all known objects for matching.
#[derive(Debug, Clone)]
pub struct MasterDb {
    pub entries: Vec<DbEntry>,
    /// Pre-computed name, declared/skin alias and catalog-tag tokens per entry.
    pub(crate) keywords: Vec<(usize, HashSet<String>)>,
    /// Pre-computed separately so direct-name support does not normalize every
    /// candidate's name and aliases during matching.
    pub(crate) direct_name_tokens: Vec<HashSet<String>>,
    pub(crate) direct_alias_tokens: Vec<HashSet<String>>,
    /// Pre-computed (alias, normalized_tokens) pairs for zero-allocation AliasStrict matching.
    pub(crate) strict_skin_aliases: Vec<Vec<(String, HashSet<String>)>>,
    pub(crate) strict_entry_aliases: Vec<Vec<(String, HashSet<String>)>>,
    /// Deterministic indexes and document-frequency maps for staged matcher.
    pub(crate) indexes: MatcherIndexes,
    pub(crate) canonical_key_index: HashMap<String, usize>,
}

impl MasterDb {
    /// Build a MasterDb from raw entries, pre-computing keyword sets.
    pub fn new(entries: Vec<DbEntry>) -> Self {
        let direct_name_tokens: Vec<HashSet<String>> = entries
            .iter()
            .map(|entry| normalizer::preprocess_text(&entry.name))
            .collect();
        let direct_alias_tokens: Vec<HashSet<String>> = entries
            .iter()
            .map(|entry| {
                entry
                    .aliases
                    .iter()
                    .chain(
                        entry
                            .custom_skins
                            .iter()
                            .flat_map(|skin| skin.aliases.iter()),
                    )
                    .flat_map(|alias| normalizer::preprocess_text(alias))
                    .collect()
            })
            .collect();
        let collect_alias_pairs = |aliases: Vec<&String>| -> Vec<(String, HashSet<String>)> {
            let mut seen = HashSet::new();
            aliases
                .into_iter()
                .filter_map(|alias| {
                    let tokens = normalizer::preprocess_text(alias);
                    if tokens.is_empty() || !seen.insert(alias.as_str()) {
                        return None;
                    }
                    Some((alias.clone(), tokens))
                })
                .collect()
        };
        let strict_skin_aliases: Vec<Vec<(String, HashSet<String>)>> = entries
            .iter()
            .map(|entry| {
                collect_alias_pairs(
                    entry
                        .custom_skins
                        .iter()
                        .flat_map(|skin| skin.aliases.iter())
                        .collect(),
                )
            })
            .collect();
        let strict_entry_aliases: Vec<Vec<(String, HashSet<String>)>> = entries
            .iter()
            .map(|entry| collect_alias_pairs(entry.aliases.iter().collect()))
            .collect();
        let keywords: Vec<(usize, HashSet<String>)> = entries
            .iter()
            .zip(&direct_name_tokens)
            .zip(&direct_alias_tokens)
            .enumerate()
            .map(|(index, ((entry, name_tokens), alias_tokens))| {
                let tag_tokens = catalog_tags(entry)
                    .into_iter()
                    .flat_map(normalizer::preprocess_text)
                    .collect::<HashSet<_>>();
                let keywords = name_tokens
                    .union(alias_tokens)
                    .cloned()
                    .collect::<HashSet<_>>();
                (index, keywords.union(&tag_tokens).cloned().collect())
            })
            .collect();

        let indexes = MatcherIndexes::build(&entries, &keywords);
        let mut canonical_key_index = HashMap::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            if entry.entry_kind == EntryKind::Canonical {
                canonical_key_index
                    .entry(canonical_entry_key(&entry.name))
                    .or_insert(index);
            }
        }

        Self {
            entries,
            keywords,
            direct_name_tokens,
            direct_alias_tokens,
            strict_skin_aliases,
            strict_entry_aliases,
            indexes,
            canonical_key_index,
        }
    }

    pub fn find_canonical_by_key(&self, key: &str) -> Option<&DbEntry> {
        self.canonical_key_index
            .get(key)
            .and_then(|&index| self.entries.get(index))
    }

    /// Load from JSON string.
    /// Supports new object format `{"entries": [...], "hash_db": {...}}`.
    /// When hash_db is present, merges hashes into matching entries by name.
    pub fn from_json(json: &str) -> Result<Self, ScannerError> {
        let mut value: serde_json::Value = serde_json::from_str(json)?;

        let (mut entries, hash_db) = match value {
            serde_json::Value::Object(ref mut map) if map.contains_key("entries") => {
                let mut entries_json = map.remove("entries").unwrap_or_default();
                preserve_catalog_tags(&mut entries_json);
                let entries: Vec<DbEntry> = serde_json::from_value(entries_json)?;
                let hash_db: std::collections::HashMap<String, Vec<String>> = map
                    .remove("hash_db")
                    .and_then(|hash_value| serde_json::from_value(hash_value).ok())
                    .unwrap_or_default();
                (entries, hash_db)
            }
            _ => {
                return Err(ScannerError::Parse {
                    what: "MasterDB".to_string(),
                    detail: "expected an object with an 'entries' key".to_string(),
                });
            }
        };

        // Merge hash_db into matching entries
        if !hash_db.is_empty() {
            for entry in &mut entries {
                if let Some(hashes) = hash_db.get(&entry.name) {
                    entry
                        .hash_db
                        .entry("Default".to_string())
                        .or_default()
                        .extend(hashes.iter().cloned());
                }
            }
        }

        Ok(Self::new(entries))
    }

    pub fn token_idf(&self, token: &str) -> f32 {
        self.indexes.token_idf(token, self.entries.len())
    }

    pub fn hash_idf(&self, hash: &str) -> f32 {
        self.indexes.hash_idf(hash, self.entries.len())
    }
}

fn preserve_catalog_tags(entries: &mut serde_json::Value) {
    let Some(entries) = entries.as_array_mut() else {
        return;
    };
    for entry in entries {
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        let Some(tags) = object.remove("tags") else {
            continue;
        };
        let Some(tags) = tags.as_array() else {
            continue;
        };
        let tags = tags
            .iter()
            .filter_map(serde_json::Value::as_str)
            .filter(|tag| !tag.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if tags.is_empty() {
            continue;
        }
        let metadata = object
            .entry("metadata")
            .or_insert_with(|| serde_json::json!({}));
        let Some(metadata) = metadata.as_object_mut() else {
            continue;
        };
        metadata.insert("catalog_tags".to_string(), serde_json::json!(tags));
    }
}

fn catalog_tags(entry: &DbEntry) -> Vec<&str> {
    entry
        .metadata
        .as_ref()
        .and_then(serde_json::Value::as_object)
        .and_then(|metadata| metadata.get("catalog_tags"))
        .and_then(serde_json::Value::as_array)
        .map(|tags| tags.iter().filter_map(serde_json::Value::as_str).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::MasterDb;
    use crate::modules::workspace::api::domain::normalizer;

    #[test]
    fn direct_support_tokens_match_runtime_normalization() {
        let entries = serde_json::from_value(serde_json::json!([
            {"name": "Raiden Shogun", "aliases": ["Electro Archon", "Ei"]}
        ]))
        .expect("fixture entries should deserialize");
        let db = MasterDb::new(entries);

        assert_eq!(
            db.direct_name_tokens[0],
            normalizer::preprocess_text("Raiden Shogun")
        );
        assert_eq!(
            db.direct_alias_tokens[0],
            normalizer::preprocess_text("Electro Archon")
                .union(&normalizer::preprocess_text("Ei"))
                .cloned()
                .collect()
        );
    }

    #[test]
    fn catalog_tags_contribute_keywords_without_becoming_direct_aliases() {
        let db =
            MasterDb::from_json(r#"{"entries":[{"name":"March 7th","tags":["Astral Express"]}]}"#)
                .expect("catalog tags should parse");

        assert!(db.direct_alias_tokens[0].is_empty());
        assert!(db.keywords[0].1.contains("astral"));
        assert!(db.keywords[0].1.contains("express"));
    }
}
