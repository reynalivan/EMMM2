//! Optional GameBanana provenance enrichment for Discover-originated imports.

use super::types::{ImportItem, MatchEvidence, StableCategory};
use crate::modules::browser::api::{BrowserGameBananaProvenance, DiscoverDownloadMeta};
use crate::modules::matching::api::GameBananaResult;
use sqlx::SqlitePool;
use std::str::FromStr;

const GAMEBANANA_METADATA_KEY: &str = "gamebanana";

/// Keep local source analysis authoritative. A missing, stale, or unreachable
/// remote source never prevents analysis or placement.
pub(crate) async fn enrich_source_metadata(
    db: &SqlitePool,
    game_id: &str,
    item: &ImportItem,
) -> serde_json::Value {
    if item.source_metadata.get(GAMEBANANA_METADATA_KEY).is_some() {
        return item.source_metadata.clone();
    }

    let provenance = match crate::modules::browser::api::gamebanana_provenance_for_source_path(
        db,
        game_id,
        &item.source_path,
    )
    .await
    {
        Ok(Some(provenance)) => provenance,
        Ok(None) => return item.source_metadata.clone(),
        Err(error) => {
            log::debug!(
                "GameBanana provenance lookup skipped for '{}': {error}",
                item.source_path
            );
            return item.source_metadata.clone();
        }
    };

    let item_type = provenance.item_type.clone();
    let item_id = provenance.item_id;
    let metadata = match tokio::task::spawn_blocking(move || {
        crate::modules::matching::api::enrich_gamebanana_item(item_type, item_id)
    })
    .await
    {
        Ok(metadata) => metadata,
        Err(error) => {
            log::warn!(
                "GameBanana enrichment worker stopped for '{}': {error}",
                item.source_path
            );
            GameBananaResult::default()
        }
    };

    merge_gamebanana_metadata(&item.source_metadata, &provenance, &metadata)
}

pub(crate) fn source_metadata_evidence(metadata: &serde_json::Value) -> Option<MatchEvidence> {
    let gamebanana = metadata.get(GAMEBANANA_METADATA_KEY)?.as_object()?;
    let item_type = gamebanana.get("itemType")?.as_str()?;
    let item_id = gamebanana.get("itemId")?.as_u64()?;
    let value = gamebanana
        .get("modName")
        .and_then(serde_json::Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .map(|name| format!("{item_type} #{item_id}: {name}"))
        .unwrap_or_else(|| format!("{item_type} #{item_id}"));

    Some(MatchEvidence {
        source: GAMEBANANA_METADATA_KEY.to_string(),
        value,
        score: 0.0,
    })
}

pub(crate) fn discover_mapped_category(metadata: &serde_json::Value) -> Option<StableCategory> {
    let raw = metadata
        .get(GAMEBANANA_METADATA_KEY)?
        .get("mappedCategory")?
        .as_str()?;
    StableCategory::from_str(raw).ok()
}

pub(crate) fn discover_preferred_object_id(metadata: &serde_json::Value) -> Option<String> {
    metadata
        .get(GAMEBANANA_METADATA_KEY)?
        .get("preferredObjectId")?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn extract_gamebanana_result(metadata: &serde_json::Value) -> Option<GameBananaResult> {
    let gamebanana = metadata.get(GAMEBANANA_METADATA_KEY)?.as_object()?;
    let string_vec = |key: &str| {
        gamebanana
            .get(key)
            .and_then(serde_json::Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let mod_name = gamebanana
        .get("modName")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let root_category = gamebanana
        .get("rootCategory")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let file_stems = string_vec("fileStems");
    let description_keywords = string_vec("descriptionKeywords");
    if mod_name.is_none()
        && root_category.is_none()
        && file_stems.is_empty()
        && description_keywords.is_empty()
    {
        return None;
    }
    Some(GameBananaResult {
        file_stems,
        mod_name,
        root_category,
        description_keywords,
    })
}

fn merge_gamebanana_metadata(
    existing: &serde_json::Value,
    provenance: &BrowserGameBananaProvenance,
    metadata: &GameBananaResult,
) -> serde_json::Value {
    let mut merged = existing
        .as_object()
        .cloned()
        .unwrap_or_else(serde_json::Map::new);
    let discover_meta = provenance
        .discover_meta_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<DiscoverDownloadMeta>(raw).ok());

    let effective_mod_name = metadata
        .mod_name
        .clone()
        .or_else(|| discover_meta.as_ref().and_then(|m| m.mod_name.clone()));
    let effective_root_category = metadata.root_category.clone().or_else(|| {
        discover_meta
            .as_ref()
            .and_then(|m| m.gb_category_name.clone())
    });

    let status = if effective_mod_name.is_some()
        || effective_root_category.is_some()
        || !metadata.file_stems.is_empty()
        || !metadata.description_keywords.is_empty()
        || discover_meta.is_some()
    {
        "available"
    } else {
        "unavailable"
    };
    merged.insert(
        GAMEBANANA_METADATA_KEY.to_string(),
        serde_json::json!({
            "originUrl": provenance.origin_page_url,
            "itemType": provenance.item_type,
            "itemId": provenance.item_id,
            "modName": effective_mod_name,
            "rootCategory": effective_root_category,
            "author": discover_meta.as_ref().and_then(|m| m.author.as_deref()),
            "mappedCategory": discover_meta.as_ref().and_then(|m| m.mapped_category.as_deref()),
            "preferredObjectId": discover_meta.as_ref().and_then(|m| m.preferred_object_id.as_deref()),
            "localThumbnailPath": discover_meta.as_ref().and_then(|m| m.local_thumbnail_path.as_deref()),
            "fileId": discover_meta.as_ref().and_then(|m| m.gb_file_id),
            "fileMd5": discover_meta.as_ref().and_then(|m| m.gb_file_md5.as_deref()),
            "dateAdded": discover_meta.as_ref().and_then(|m| m.gb_date_added),
            "dateModified": discover_meta.as_ref().and_then(|m| m.gb_date_modified),
            "version": discover_meta.as_ref().and_then(|m| m.gb_version.as_deref()),
            "replacesModId": discover_meta.as_ref().and_then(|m| m.replaces_mod_id.as_deref()),
            "fileStems": metadata.file_stems,
            "descriptionKeywords": metadata.description_keywords,
            "status": status,
            "fetchedAt": chrono::Utc::now().to_rfc3339(),
        }),
    );
    serde_json::Value::Object(merged)
}

#[cfg(test)]
mod tests {
    use super::{merge_gamebanana_metadata, source_metadata_evidence};
    use crate::modules::browser::api::BrowserGameBananaProvenance;
    use crate::modules::matching::api::GameBananaResult;

    #[test]
    fn preserves_existing_source_metadata_and_records_verified_gamebanana_data() {
        let metadata = merge_gamebanana_metadata(
            &serde_json::json!({"otherSource": {"id": "local"}}),
            &BrowserGameBananaProvenance {
                origin_page_url: "https://gamebanana.com/mods/528562".to_string(),
                item_type: "Mod".to_string(),
                item_id: 528562,
                discover_meta_json: None,
            },
            &GameBananaResult {
                file_stems: vec!["ayaka_skin".to_string()],
                mod_name: Some("Ayaka Skin".to_string()),
                root_category: Some("Skins".to_string()),
                description_keywords: vec!["ayaka".to_string()],
            },
        );

        assert_eq!(metadata["otherSource"]["id"], "local");
        assert_eq!(metadata["gamebanana"]["itemId"], 528562);
        assert_eq!(metadata["gamebanana"]["status"], "available");
        assert_eq!(
            source_metadata_evidence(&metadata)
                .expect("GameBanana evidence")
                .value,
            "Mod #528562: Ayaka Skin"
        );
    }
}
