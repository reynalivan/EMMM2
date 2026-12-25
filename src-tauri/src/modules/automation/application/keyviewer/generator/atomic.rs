use crate::shared::errors::AppError;
use std::path::{Path, PathBuf};

pub fn atomic_write(path: &Path, content: &str) -> Result<(), AppError> {
    crate::platform::fs::atomic_file::atomic_write(path, content.as_bytes())
}

pub fn atomic_write_bytes(path: &Path, content: &[u8]) -> Result<(), AppError> {
    crate::platform::fs::atomic_file::atomic_write(path, content)
}

pub fn recover_atomic_write(path: &Path) -> Result<bool, AppError> {
    crate::platform::fs::atomic_file::recover_atomic_write(path)
}

pub fn create_staging_directory(active: &Path) -> Result<PathBuf, AppError> {
    crate::platform::fs::atomic_file::create_staging_directory(active)
}

#[cfg(test)]
pub fn replace_directory(staging: &Path, active: &Path) -> Result<(), AppError> {
    crate::platform::fs::atomic_file::replace_directory(staging, active)
}
