//! Collection business logic, split by concern. Public API is unchanged: every
//! item the rest of the crate used to import from `services::collection`
//! is re-exported here.

mod apply;
mod crud;
pub mod current_state;
pub mod ini_sync;
mod live_state;
mod path_transition;
mod preview;
mod projection;
mod references;
mod references_transitions;
pub(in crate::modules::collections) mod runtime;
mod safe_mode;
mod safe_mode_references;
mod safety_policy;

pub use apply::*;
pub use crud::*;
pub use current_state::*;
pub use ini_sync::*;
pub(crate) use live_state::*;
pub(crate) use path_transition::*;
pub use preview::*;
pub(crate) use projection::*;
pub use references::*;
pub use runtime::*;
pub(crate) use safe_mode::*;
pub(crate) use safety_policy::*;

#[cfg(test)]
mod tests;

pub mod preset_diff;
pub mod preview_tree;
