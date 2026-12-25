use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::State;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct LearnedHashStatsDto {
    pub count: f64,
}

#[tauri::command]
#[specta::specta]
pub async fn get_learned_hash_stats_cmd(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<LearnedHashStatsDto, AppError> {
    let count = crate::modules::matching::adapters::sqlite::learned_hashes::count_learned_hashes(
        pool.inner(),
        &game_id,
    )
    .await?;
    Ok(LearnedHashStatsDto {
        count: count as f64,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn clear_learned_object_hashes_cmd(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<f64, AppError> {
    let deleted = crate::modules::matching::adapters::sqlite::learned_hashes::clear_learned_hashes(
        pool.inner(),
        &game_id,
    )
    .await?;
    if deleted > 0 {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "learned-hashes-clear",
                format!("Cleared {deleted} learned object hash(es)"),
            )
            .with_params(serde_json::json!({ "count": deleted }).to_string()),
        )
        .await;
    }
    Ok(deleted as f64)
}
