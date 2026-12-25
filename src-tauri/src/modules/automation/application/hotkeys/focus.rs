use crate::modules::settings::api::config::AppSettings;

pub fn is_active_game_focused(settings: &AppSettings) -> bool {
    let Some(active_game) = settings.active_game() else {
        return false;
    };
    is_configured_game_focused(active_game)
}

pub fn is_game_focused(settings: &AppSettings, game_id: &str) -> bool {
    settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .is_some_and(is_configured_game_focused)
}

fn is_configured_game_focused(game: &crate::modules::settings::api::config::GameConfig) -> bool {
    let process = crate::modules::games::api::executable_profiles::resolve_process_executable(
        game.game_type,
        game.game_exe.as_deref(),
    );
    crate::modules::system::api::game_detector::is_game_focused(process.as_deref())
}
