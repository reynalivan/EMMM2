//! Interactive binary-search conflict isolation for active mods or `.ini` files.
//!
//! Only toggles `DISABLED ` prefixes; never deletes or overwrites user content.

pub mod engine;
pub mod recovery;
pub mod state;

pub use engine::{
    abort_bisect_session, finalize_bisect_session, start_bisect_session, step_bisect_session,
    undo_bisect_step,
};
pub use recovery::{recover_orphaned_session, RecoveryConflict, RecoveryReport};
pub use state::{
    delete_session_file, load_session_file, save_session_file, session_file_path,
    BisectHistoryEntry, BisectScope, BisectSession, BisectStatus, StartBisectRequest,
};
