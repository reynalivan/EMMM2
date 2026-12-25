mod active_walk;
pub mod framework_detect;
pub mod framework_version;
pub mod ini_repair;
pub mod library_rules;
pub mod namespace_rename;
pub mod service;
pub mod types;
mod workspace_file_checks;
pub mod workspace_perf_scan;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
