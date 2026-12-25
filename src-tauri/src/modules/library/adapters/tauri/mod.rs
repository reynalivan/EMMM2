pub mod bisect_cmds;
pub mod body_shape_cmds;
pub mod conflict_cmds;
pub mod export_cmds;
pub mod glossy_skin_cmds;
pub mod mod3d_cmds;
pub mod mod_bulk_cmds;
pub mod mod_core_cmds;
pub mod mod_health_cmds;
pub mod mod_meta_cmds;
pub mod mod_thumbnail_cmds;
pub mod mod_tooling_cmds;
pub mod preview_cmds;
pub mod resource_dedupe_cmds;
pub mod shaderfixes_cmds;
pub mod texture_tools_cmds;
pub mod thumbnail_cmds;
pub mod trash_cmds;

use crate::modules::games::api::domain::models::GameType;
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;

pub(super) fn resolve_game_type(
    config: &ConfigService,
    game_id: &str,
) -> Result<GameType, AppError> {
    config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| g.game_type)
            .ok_or_else(|| AppError::NotFound(format!("Game not found: {game_id}")))
    })
}
