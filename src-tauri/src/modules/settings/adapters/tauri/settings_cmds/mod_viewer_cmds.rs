use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "status", content = "data", rename_all = "snake_case")]
pub enum ModViewerLaunchOutcome {
    Started {
        receipt: crate::modules::library::api::mod_health::types::ModViewerLaunchReceipt,
    },
    CompatibilityRequired {
        plan: crate::modules::library::api::mod_health::types::ModViewerCompatibilityPlan,
    },
}

#[specta::specta]
#[tauri::command]
pub async fn set_mod_viewer_executable(
    path: Option<String>,
    state: State<'_, ConfigService>,
) -> Result<AppSettings, AppError> {
    tokio::task::block_in_place(|| state.set_mod_viewer_executable(path.map(PathBuf::from)))
}

#[specta::specta]
#[tauri::command]
pub async fn launch_mod_viewer(
    game_id: String,
    mod_folder: String,
    compatibility_plan: Option<
        crate::modules::library::api::mod_health::types::ModViewerCompatibilityPlan,
    >,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
) -> Result<ModViewerLaunchOutcome, AppError> {
    let (executable, game_type) = mod_viewer_launch_inputs(&config, &game_id)?;
    ensure_mod_viewer_supports(game_type)?;
    ensure_configured_mod_viewer_executable(&executable)?;

    let target_folder = validate_mod_viewer_folder(&config, &game_id, &mod_folder)?;
    let detected_plan = crate::modules::library::api::mod_health::viewer_compatibility::
        inspect_mod_viewer_compatibility(&target_folder)?;
    match (&compatibility_plan, &detected_plan) {
        (None, Some(plan)) => {
            return Ok(ModViewerLaunchOutcome::CompatibilityRequired { plan: plan.clone() });
        }
        (Some(expected), Some(current)) if expected == current => {}
        (Some(_), _) => {
            return Err(AppError::Validation(
                "The mod changed after the viewer compatibility prompt; try opening it again"
                    .to_string(),
            ));
        }
        (None, None) => {}
    }

    let prepared = prepare_mod_viewer_launch(
        &config,
        &op_lock,
        &game_id,
        &mod_folder,
        compatibility_plan.as_ref(),
    )
    .await?;
    let disabled_ini = should_pass_disabled_ini(&prepared.folder)?;
    let mut command = build_mod_viewer_command(&executable, &prepared.folder, disabled_ini);
    command.spawn().map_err(|error| {
        AppError::Io(format!(
            "Failed to start 3DMigoto Mod Viewer: {error}. Check Settings > Integrations."
        ))
    })?;
    Ok(ModViewerLaunchOutcome::Started {
        receipt: prepared.receipt,
    })
}

pub(super) struct PreparedModViewerLaunch {
    pub(super) folder: ValidatedPath,
    pub(super) receipt: crate::modules::library::api::mod_health::types::ModViewerLaunchReceipt,
    pub(super) _lease: MutationExemptionGuard,
}

pub(super) async fn prepare_mod_viewer_launch(
    config: &ConfigService,
    op_lock: &MutationCoordinator,
    game_id: &str,
    requested_mod_folder: &str,
    compatibility_plan: Option<
        &crate::modules::library::api::mod_health::types::ModViewerCompatibilityPlan,
    >,
) -> Result<PreparedModViewerLaunch, AppError> {
    let mod_folder = validate_mod_viewer_folder(config, game_id, requested_mod_folder)?;
    let folder_proof = ModFolderIdentityProof::capture(config, &mod_folder)?;
    let lease = op_lock
        .acquire_exempt(MutationExemption::ExternalToolLaunch)
        .await?;
    folder_proof.validate(config)?;
    if let Some(plan) = compatibility_plan {
        crate::modules::library::api::mod_health::viewer_compatibility::
            apply_mod_viewer_compatibility(&mod_folder, plan)?;
        folder_proof.validate(config)?;
    }
    let receipt_game_id = game_id.to_string();
    let receipt_folder = requested_mod_folder.to_string();
    let receipt_root = mod_folder.clone();
    let receipt = tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mod_health::service::create_mod_viewer_launch_receipt(
            receipt_game_id,
            receipt_folder,
            &receipt_root,
        )
    })
    .await??;

    folder_proof.validate(config)?;
    Ok(PreparedModViewerLaunch {
        folder: mod_folder,
        receipt,
        _lease: lease,
    })
}

pub(super) fn build_mod_viewer_command(
    executable: &Path,
    mod_folder: &Path,
    disabled_ini: bool,
) -> std::process::Command {
    let mut command = std::process::Command::new(executable);
    command.arg(mod_folder);
    if disabled_ini {
        command.arg("--disabled-ini");
    }
    command
}

pub(super) fn validate_mod_viewer_folder(
    config: &ConfigService,
    game_id: &str,
    mod_folder: &str,
) -> Result<ValidatedPath, AppError> {
    let mod_folder = validate_path(config, game_id, mod_folder)?;
    if !mod_folder.is_dir() {
        return Err(AppError::Validation(
            "3DMigoto Mod Viewer target must be a mod folder".to_string(),
        ));
    }
    Ok(mod_folder)
}

fn mod_viewer_launch_inputs(
    config: &ConfigService,
    game_id: &str,
) -> Result<(PathBuf, GameType), AppError> {
    config.with_settings(|settings| {
        let executable = settings
            .external_tools
            .mod_viewer_executable
            .clone()
            .ok_or_else(|| {
                AppError::Validation(
                    "3DMigoto Mod Viewer is not configured. Select its executable in Settings > Integrations."
                        .to_string(),
                )
            })?;
        let game_type = settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .map(|game| game.game_type)
            .ok_or_else(|| AppError::NotFound(format!("Game not found: {game_id}")))?;
        Ok((executable, game_type))
    })
}

pub(super) fn ensure_mod_viewer_supports(game_type: GameType) -> Result<(), AppError> {
    match game_type {
        GameType::Gimi | GameType::Zzmi | GameType::Wwmi | GameType::Srmi => Ok(()),
        GameType::Efmi => Err(AppError::Validation(
            "3DMigoto Mod Viewer is not available for EFMI".to_string(),
        )),
    }
}

fn ensure_configured_mod_viewer_executable(executable: &Path) -> Result<(), AppError> {
    crate::modules::settings::application::config::validate_mod_viewer_executable(executable)
        .map_err(|error| {
            AppError::Validation(format!(
                "Configured 3DMigoto Mod Viewer executable is no longer valid ({error}). Select it again in Settings > Integrations."
            ))
        })
}

pub(super) fn should_pass_disabled_ini(mod_folder: &Path) -> Result<bool, AppError> {
    let mut has_disabled_ini = false;
    for entry in std::fs::read_dir(mod_folder)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
        {
            continue;
        }

        let name = entry.file_name();
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("DISABLED")
        {
            has_disabled_ini = true;
        } else {
            return Ok(false);
        }
    }
    Ok(has_disabled_ini)
}
