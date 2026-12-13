use super::types::{DestinationSuggestion, StableCategory};
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::path::Path;
use std::str::FromStr;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRelocationBatchInput {
    pub game_id: String,
    pub source_paths: Vec<String>,
    pub current_object_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RelocationPreviewItem {
    pub source_path: String,
    pub source_name: String,
    pub category: StableCategory,
    pub suggestions: Vec<DestinationSuggestion>,
}

pub async fn preview_relocation_batch(
    db: &SqlitePool,
    input: PreviewRelocationBatchInput,
) -> Result<Vec<RelocationPreviewItem>, AppError> {
    if input.source_paths.is_empty() {
        return Err(AppError::Validation(
            "Select at least one folder to relocate".to_string(),
        ));
    }
    let mods_root = crate::modules::games::adapters::sqlite::game::get_mod_path(db, &input.game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game '{}'", input.game_id)))?;
    let page = crate::modules::catalog::adapters::sqlite::object::get_filtered_objects(
        db,
        &crate::modules::catalog::domain::objects::ObjectFilter {
            game_id: input.game_id.clone(),
            search_query: None,
            object_type: None,
            meta_filters: None,
            sort_by: None,
            status_filter: None,
        },
    )
    .await?;
    let category = input
        .current_object_id
        .as_ref()
        .and_then(|id| page.objects.iter().find(|object| &object.id == id))
        .and_then(|object| StableCategory::from_str(&object.object_type).ok())
        .unwrap_or(StableCategory::Other);
    let existing = page
        .objects
        .into_iter()
        .filter(|object| input.current_object_id.as_ref() != Some(&object.id))
        .map(|object| {
            let object_category =
                StableCategory::from_str(&object.object_type).unwrap_or(StableCategory::Other);
            let folder_name = Path::new(&object.folder_path)
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| object.name.clone());
            crate::modules::catalog::application::match_engine::destination::ExistingDestination {
                object_id: object.id,
                name: object.name,
                folder_name,
                folder_path: object.folder_path,
                canonical_entry_key: object.matched_entry_key,
                aliases: object.matched_alias_name.into_iter().collect(),
                category: object_category,
            }
        })
        .collect::<Vec<_>>();
    Ok(input
        .source_paths
        .into_iter()
        .map(|source_path| {
            let source_name = Path::new(&source_path)
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| source_path.clone());
            let suggestions =
                crate::modules::catalog::application::match_engine::destination::resolve_destination_candidates(
                    crate::modules::catalog::application::match_engine::destination::DestinationContext {
                        source_name: &source_name,
                        category,
                        specific_target: None,
                        existing: &existing,
                        canonical: None,
                        mods_root: &mods_root,
                        enforce_category: false,
                    },
                );
            RelocationPreviewItem {
                source_path,
                source_name,
                category,
                suggestions,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::games::adapters::sqlite::game::{upsert_game, GameRow};
    use crate::modules::games::domain::models::GameType;
    use crate::test_utils::init_test_db;

    #[tokio::test]
    async fn preview_relocation_batch_rejects_empty_sources() {
        let pool = init_test_db().await.pool;
        let result = preview_relocation_batch(
            &pool,
            PreviewRelocationBatchInput {
                game_id: "g1".into(),
                source_paths: Vec::new(),
                current_object_id: None,
            },
        )
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn preview_relocation_batch_excludes_current_object_and_inherits_category() {
        let pool = init_test_db().await.pool;
        upsert_game(
            &pool,
            &GameRow {
                id: "g1".into(),
                name: "GIMI".into(),
                game_type: GameType::Gimi,
                path: "C:/Game".into(),
                mods_path: Some("C:/Mods".into()),
                ready_to_move_path: None,
                game_exe: None,
                launcher_path: None,
                loader_exe: None,
                launch_mode: "standalone".into(),
                xxmi_launcher_exe: None,
                launch_args: None,
            },
        )
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO objects (id, game_id, name, object_type, folder_path, folder_path_key, status)
             VALUES ('obj-1', 'g1', 'Amber', 'Character', 'C:/Mods/Amber', 'c:/mods/amber', 1),
                    ('obj-2', 'g1', 'Kaeya', 'Character', 'C:/Mods/Kaeya', 'c:/mods/kaeya', 1)",
        )
        .execute(&pool)
        .await
        .unwrap();

        let items = preview_relocation_batch(
            &pool,
            PreviewRelocationBatchInput {
                game_id: "g1".into(),
                source_paths: vec!["C:/Mods/Amber/KaeyaSkin".into()],
                current_object_id: Some("obj-1".into()),
            },
        )
        .await
        .unwrap();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].category, StableCategory::Character);
        assert!(items[0]
            .suggestions
            .iter()
            .all(|s| s.object_id.as_deref() != Some("obj-1")));
    }
}
