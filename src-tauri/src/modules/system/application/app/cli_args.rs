use crate::modules::games::api::domain::models::GameType;
use crate::modules::settings::api::config::{ConfigService, GameConfig};

/// Supported CLI arguments parsed for startup and warm single-instance game switching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliGameArgs {
    pub game_target: Option<String>,
    pub silent: bool,
    pub log_level: Option<log::LevelFilter>,
}

fn parse_log_level(value: &str) -> Option<log::LevelFilter> {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" | "none" => Some(log::LevelFilter::Off),
        "error" => Some(log::LevelFilter::Error),
        "warn" | "warning" => Some(log::LevelFilter::Warn),
        "info" => Some(log::LevelFilter::Info),
        "debug" => Some(log::LevelFilter::Debug),
        "trace" | "verbose" => Some(log::LevelFilter::Trace),
        _ => None,
    }
}

/// Resolve the effective startup log filter from CLI flags (`--silent` takes precedence).
pub fn resolve_startup_log_level(args: &[String]) -> log::LevelFilter {
    let parsed = parse_cli_args(args);
    if parsed.silent {
        return log::LevelFilter::Off;
    }
    parsed.log_level.unwrap_or(log::LevelFilter::Info)
}

/// Extract `--game <target>`, `--silent`, and `--log-level <level>` flags from process args.
pub fn parse_cli_args(args: &[String]) -> CliGameArgs {
    let mut game_target: Option<String> = None;
    let mut silent = false;
    let mut log_level: Option<log::LevelFilter> = None;
    let mut idx = 0;

    while idx < args.len() {
        let arg = args[idx].trim();
        if arg == "--silent" {
            silent = true;
            idx += 1;
            continue;
        }
        if arg == "--log-level" {
            if let Some(next) = args.get(idx + 1) {
                if let Some(level) = parse_log_level(next) {
                    log_level = Some(level);
                    idx += 2;
                    continue;
                }
            }
            idx += 1;
            continue;
        }
        if let Some(raw_level) = arg.strip_prefix("--log-level=") {
            if let Some(level) = parse_log_level(raw_level) {
                log_level = Some(level);
            }
            idx += 1;
            continue;
        }
        if arg == "--game" {
            if let Some(next) = args.get(idx + 1) {
                let candidate = next.trim();
                if !candidate.is_empty() && !candidate.starts_with('-') {
                    game_target = Some(candidate.to_string());
                    idx += 2;
                    continue;
                }
            }
            idx += 1;
            continue;
        }
        if let Some(raw_value) = arg.strip_prefix("--game=") {
            let candidate = raw_value.trim();
            if !candidate.is_empty() && !candidate.starts_with('-') {
                game_target = Some(candidate.to_string());
            }
        }
        idx += 1;
    }

    CliGameArgs {
        game_target,
        silent,
        log_level,
    }
}

/// Parse only the target `--game` specifier from CLI arguments.
pub fn parse_cli_game_target(args: &[String]) -> Option<String> {
    parse_cli_args(args).game_target
}

fn game_type_from_alias(target: &str) -> Option<GameType> {
    match target.trim().to_ascii_lowercase().as_str() {
        "gimi" | "genshin" | "genshin_impact" | "genshinimpact" => Some(GameType::Gimi),
        "srmi" | "honkai" | "hsr" | "starrail" | "honkaistarrail" => Some(GameType::Srmi),
        "zzmi" | "zzz" | "zenless" | "zenlesszonezero" => Some(GameType::Zzmi),
        "wwmi" | "wuwa" | "wuthering" | "wutheringwaves" => Some(GameType::Wwmi),
        "efmi" | "endfield" | "arknights_endfield" | "arknightsendfield" => Some(GameType::Efmi),
        _ => None,
    }
}

/// Resolve a CLI `--game` target against configured games by exact `id` first, then unique `GameType` alias.
pub fn resolve_cli_game_id(target: &str, games: &[GameConfig]) -> Option<String> {
    let normalized = target.trim();
    if normalized.is_empty() {
        return None;
    }

    if let Some(exact) = games.iter().find(|game| game.id == normalized) {
        return Some(exact.id.clone());
    }

    let Some(target_type) = game_type_from_alias(normalized) else {
        log::warn!("CLI --game target '{normalized}' did not match any game ID or alias");
        return None;
    };

    let mut matches = games
        .iter()
        .filter(|game| game.game_type == target_type)
        .map(|game| game.id.clone());
    let Some(first) = matches.next() else {
        log::warn!("CLI --game alias '{normalized}' ({target_type}) has no configured game");
        return None;
    };
    if matches.next().is_some() {
        log::warn!(
            "CLI --game alias '{normalized}' ({target_type}) is ambiguous across multiple configured games; use explicit game ID"
        );
        return None;
    }
    Some(first)
}

/// Apply `--game` target to `ConfigService` during cold boot before `run_startup_reconcile` starts.
pub fn apply_startup_cli_game_override(args: &[String], config: &ConfigService) -> Option<String> {
    let target = parse_cli_game_target(args)?;
    let settings = config.get_settings();
    let resolved_id = resolve_cli_game_id(&target, &settings.games)?;
    if settings.active_game_id.as_deref() == Some(resolved_id.as_str()) {
        return Some(resolved_id);
    }
    if let Err(error) = config.set_active_game(Some(resolved_id.clone())) {
        log::warn!("Failed to apply CLI startup game '{resolved_id}': {error}");
        return None;
    }
    Some(resolved_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::games::api::domain::models::LaunchMode;
    use std::path::PathBuf;

    fn sample_game(id: &str, name: &str, game_type: GameType) -> GameConfig {
        GameConfig {
            id: id.to_string(),
            name: name.to_string(),
            game_type,
            instance_path: PathBuf::from(format!("C:/Games/{id}")),
            mod_path: PathBuf::from(format!("C:/Games/{id}/Mods")),
            ready_to_move_path: None,
            launch_mode: LaunchMode::Standalone,
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }
    }

    #[test]
    fn parses_space_and_equals_game_flags() {
        let args = vec![
            "EMMM.exe".to_string(),
            "--game".to_string(),
            "wwmi".to_string(),
        ];
        assert_eq!(
            parse_cli_args(&args),
            CliGameArgs {
                game_target: Some("wwmi".to_string()),
                silent: false,
                log_level: None,
            }
        );

        let eq_args = vec!["EMMM.exe".to_string(), "--game=game-123".to_string()];
        assert_eq!(
            parse_cli_game_target(&eq_args),
            Some("game-123".to_string())
        );
    }

    #[test]
    fn parses_silent_and_log_level_flags() {
        let debug_args = vec![
            "EMMM.exe".to_string(),
            "--log-level".to_string(),
            "debug".to_string(),
        ];
        assert_eq!(
            resolve_startup_log_level(&debug_args),
            log::LevelFilter::Debug
        );

        let eq_args = vec!["EMMM.exe".to_string(), "--log-level=warning".to_string()];
        assert_eq!(resolve_startup_log_level(&eq_args), log::LevelFilter::Warn);

        let silent_args = vec![
            "EMMM.exe".to_string(),
            "--log-level=trace".to_string(),
            "--silent".to_string(),
        ];
        assert_eq!(
            resolve_startup_log_level(&silent_args),
            log::LevelFilter::Off
        );

        let invalid_args = vec!["EMMM.exe".to_string(), "--log-level=loud".to_string()];
        assert_eq!(
            resolve_startup_log_level(&invalid_args),
            log::LevelFilter::Info
        );
    }

    #[test]
    fn rejects_missing_or_flag_values_safely() {
        assert_eq!(parse_cli_game_target(&["--game".to_string()]), None);
        assert_eq!(
            parse_cli_game_target(&["--game".to_string(), "--switch".to_string()]),
            None
        );
        assert_eq!(parse_cli_game_target(&["--game=".to_string()]), None);
    }

    #[test]
    fn resolves_exact_id_before_type_aliases() {
        let games = vec![
            sample_game("gimi-main", "Genshin Main", GameType::Gimi),
            sample_game("wwmi-main", "Wuthering Waves", GameType::Wwmi),
            sample_game("zzmi-main", "Zenless Zone Zero", GameType::Zzmi),
            sample_game("srmi-main", "Honkai Star Rail", GameType::Srmi),
            sample_game("efmi-main", "Arknights Endfield", GameType::Efmi),
        ];

        assert_eq!(
            resolve_cli_game_id("zzmi-main", &games),
            Some("zzmi-main".to_string())
        );
        assert_eq!(
            resolve_cli_game_id("wuwa", &games),
            Some("wwmi-main".to_string())
        );
        assert_eq!(
            resolve_cli_game_id("GENSHIN", &games),
            Some("gimi-main".to_string())
        );
        assert_eq!(
            resolve_cli_game_id("hsr", &games),
            Some("srmi-main".to_string())
        );
        assert_eq!(
            resolve_cli_game_id("zzz", &games),
            Some("zzmi-main".to_string())
        );
        assert_eq!(
            resolve_cli_game_id("endfield", &games),
            Some("efmi-main".to_string())
        );
        assert_eq!(resolve_cli_game_id("unknown", &games), None);
    }

    #[test]
    fn rejects_ambiguous_game_type_alias() {
        let games = vec![
            sample_game("gimi-asia", "Genshin Asia", GameType::Gimi),
            sample_game("gimi-na", "Genshin NA", GameType::Gimi),
        ];

        assert_eq!(resolve_cli_game_id("gimi", &games), None);
        assert_eq!(
            resolve_cli_game_id("gimi-na", &games),
            Some("gimi-na".to_string())
        );
    }
}
