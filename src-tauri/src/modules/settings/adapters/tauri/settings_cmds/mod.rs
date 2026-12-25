use crate::modules::settings::api::SaveSettingsResult;
use crate::modules::settings::application::config::{AppSettings, ConfigService};
use crate::shared::errors::AppError;
use secrecy::ExposeSecret;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{Emitter, Manager, State};

mod activation_cmds;
mod ai_cmds;
mod config_cmds;
mod external_tools_cmds;
mod maintenance_cmds;

pub use activation_cmds::*;
pub use ai_cmds::*;
pub use config_cmds::*;
pub use external_tools_cmds::*;
pub use maintenance_cmds::*;

#[cfg(test)]
mod tests;
