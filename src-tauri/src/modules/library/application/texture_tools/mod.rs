//! Pure Rust DDS batch resize/downscale planner & atomic executor with `.bak` safety.
//!
//! Extends read-only `mods::dds_inspector` without adding external image/CLI dependencies.

pub mod execute;
pub mod plan;

pub use execute::{
    delete_texture_backups, execute_texture_batch, inspect_texture_backups,
    restore_texture_backups, TextureBackupSummary, TextureBatchOptions, TextureBatchResult,
};
pub use plan::{preview_texture_batch, TextureBatchPlan, TexturePlanEntry};
