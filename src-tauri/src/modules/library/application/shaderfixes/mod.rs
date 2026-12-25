//! Ownership-tracked ShaderFixes lifecycle (detect, preview conflicts, install, safe uninstall).

pub mod service;

pub use service::{
    detect_mod_shaderfixes, install_mod_shaderfixes, uninstall_mod_shaderfixes, ShaderFixCandidate,
    ShaderFixInstallReport, ShaderFixUninstallReport,
};
