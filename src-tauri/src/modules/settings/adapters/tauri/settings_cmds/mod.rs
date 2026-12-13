use crate::modules::games::domain::models::GameType;
use crate::modules::mutation::coordinator::{
    MutationCoordinator, MutationExemption, MutationExemptionGuard,
};
use crate::modules::settings::api::SaveSettingsResult;
use crate::modules::settings::application::config::{AppSettings, ConfigService};
use crate::platform::fs::guard::{validate_path, ModFolderIdentityProof, ValidatedPath};
use crate::shared::errors::AppError;
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{Emitter, Manager, State};

mod activation_cmds;
mod ai_cmds;
mod config_cmds;
mod maintenance_cmds;
mod mod_viewer_cmds;

pub use activation_cmds::*;
pub use ai_cmds::*;
pub use config_cmds::*;
pub use maintenance_cmds::*;
pub use mod_viewer_cmds::*;

#[cfg(test)]
mod tests;
