use crate::modules::library::application::mods::metadata;
use crate::shared::errors::AppError;

#[specta::specta]
#[tauri::command]
pub async fn get_active_mod_conflicts(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<Vec<crate::modules::workspace::api::scanner::conflict::ConflictInfo>, AppError> {
    metadata::get_active_mod_conflicts(pool.inner(), &game_id).await
}

#[specta::specta]
#[tauri::command]
pub async fn list_ignored_active_mod_conflict_group_keys(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<Vec<String>, AppError> {
    Ok(
        crate::modules::workspace::api::sqlite::conflict::list_ignored_active_mod_conflict_group_keys(
            pool.inner(),
            &game_id,
        )
        .await?,
    )
}

#[specta::specta]
#[tauri::command]
pub async fn set_active_mod_conflict_groups_ignored(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
    mod_path_groups: Vec<Vec<String>>,
    ignored: bool,
) -> Result<(), AppError> {
    let group_keys =
        crate::modules::workspace::api::sqlite::conflict::canonical_active_conflict_group_keys(
            &mod_path_groups,
        )
        .map_err(AppError::Validation)?;

    crate::modules::workspace::api::sqlite::conflict::set_ignored_active_mod_conflict_group_keys(
        pool.inner(),
        &game_id,
        &group_keys,
        ignored,
    )
    .await?;

    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Tooling,
            if ignored {
                "conflict-group-ignore"
            } else {
                "conflict-group-unignore"
            },
            format!(
                "{} {} active conflict group(s)",
                if ignored { "Ignored" } else { "Unignored" },
                group_keys.len()
            ),
        )
        .with_params(
            serde_json::json!({ "count": group_keys.len(), "ignored": ignored }).to_string(),
        ),
    )
    .await;

    Ok(())
}
