use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use tauri::Manager;

pub async fn resolve_mod_inbox_root(
    app: &tauri::AppHandle,
    db: &SqlitePool,
    game_id: &str,
    path_override: Option<&str>,
) -> Result<PathBuf, AppError> {
    let (game_name, configured_path) =
        crate::modules::games::api::sqlite::game::get_ready_to_move_config(db, game_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}'")))?;
    Ok(
        match path_override
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(path) => PathBuf::from(path),
            None => match configured_path {
                Some(path) if !path.trim().is_empty() => PathBuf::from(path),
                _ => app
                    .path()
                    .download_dir()
                    .map_err(AppError::from)?
                    .join("mods")
                    .join(sanitize_game_name(&game_name)),
            },
        },
    )
}

pub async fn validate_mod_inbox_root(
    db: &SqlitePool,
    game_id: &str,
    root: &Path,
) -> Result<(), AppError> {
    use sqlx::Row;

    let rows = sqlx::query("SELECT id, path, NULLIF(mods_path, '') AS mods_path FROM games")
        .fetch_all(db)
        .await?;
    let mut workspaces = Vec::<(bool, String)>::new();
    for row in rows {
        let row_game_id: String = row.try_get("id")?;
        let game_path: Option<String> = row.try_get("path")?;
        let mods_path: Option<String> = row.try_get("mods_path")?;
        let is_target_game = row_game_id == game_id;
        for candidate in [mods_path, game_path].into_iter().flatten() {
            if !candidate.trim().is_empty() {
                workspaces.push((is_target_game, candidate));
            }
        }
    }
    if workspaces.is_empty() {
        return Ok(());
    }
    let root_owned = root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let ready_root = canonicalize_future_path(&root_owned)?;
        for (is_target_game, candidate) in workspaces {
            let workspace_root = match Path::new(&candidate).canonicalize() {
                Ok(path) => path,
                Err(error) if is_target_game => {
                    return Err(AppError::Validation(format!(
                        "Configured mods path is unavailable: {error}"
                    )));
                }
                Err(_) => continue,
            };
            if ready_root.starts_with(&workspace_root) || workspace_root.starts_with(&ready_root) {
                return Err(AppError::Validation(
                    "Mod Inbox must be outside all configured game workspaces".to_string(),
                ));
            }
        }
        Ok(())
    })
    .await?
}

fn canonicalize_future_path(path: &Path) -> Result<PathBuf, AppError> {
    if path.exists() {
        return Ok(path.canonicalize()?);
    }
    let mut existing = path;
    let mut suffix = Vec::new();
    while !existing.exists() {
        let name = existing.file_name().ok_or_else(|| {
            AppError::Validation(format!(
                "Mod Inbox path has no existing ancestor: {}",
                path.display()
            ))
        })?;
        suffix.push(name.to_os_string());
        existing = existing.parent().ok_or_else(|| {
            AppError::Validation(format!(
                "Mod Inbox path has no existing ancestor: {}",
                path.display()
            ))
        })?;
    }
    let mut canonical = existing.canonicalize()?;
    for segment in suffix.into_iter().rev() {
        canonical.push(segment);
    }
    Ok(canonical)
}

fn sanitize_game_name(name: &str) -> String {
    let mut output = String::new();
    let mut separator_pending = false;
    for character in name.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            if separator_pending && !output.is_empty() {
                output.push('-');
            }
            separator_pending = false;
            output.push(character);
        } else {
            separator_pending = true;
        }
    }
    if output.is_empty() {
        "game".to_string()
    } else {
        output
    }
}

#[cfg(test)]
mod tests {
    use super::validate_mod_inbox_root;
    use crate::modules::games::api::domain::models::GameType;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    #[tokio::test]
    async fn validate_mod_inbox_root_rejects_overlap_with_any_configured_game_workspace() {
        let context = init_test_db().await;
        let temp = tempfile::tempdir().unwrap();
        let gimi_mods = temp.path().join("gimi/Mods");
        let hsr_mods = temp.path().join("hsr/Mods");
        let external_inbox = temp.path().join("Downloads/Inbox");
        std::fs::create_dir_all(&gimi_mods).unwrap();
        std::fs::create_dir_all(&hsr_mods).unwrap();
        std::fs::create_dir_all(&external_inbox).unwrap();

        insert_test_game(
            &context.pool,
            &TestGameFixture {
                id: "gimi",
                name: "Genshin",
                game_type: GameType::Gimi,
                path: gimi_mods.parent().unwrap().to_str().unwrap(),
                mods_path: Some(gimi_mods.to_str().unwrap()),
            },
        )
        .await
        .unwrap();
        insert_test_game(
            &context.pool,
            &TestGameFixture {
                id: "hsr",
                name: "Star Rail",
                game_type: GameType::Srmi,
                path: hsr_mods.parent().unwrap().to_str().unwrap(),
                mods_path: Some(hsr_mods.to_str().unwrap()),
            },
        )
        .await
        .unwrap();

        assert!(
            validate_mod_inbox_root(&context.pool, "gimi", &gimi_mods.join("Sub"))
                .await
                .is_err()
        );
        assert!(
            validate_mod_inbox_root(&context.pool, "gimi", &hsr_mods.join("Sub"))
                .await
                .is_err()
        );
        assert!(validate_mod_inbox_root(&context.pool, "gimi", temp.path())
            .await
            .is_err());
        assert!(
            validate_mod_inbox_root(&context.pool, "gimi", &external_inbox)
                .await
                .is_ok()
        );
    }
}
