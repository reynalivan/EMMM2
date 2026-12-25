use super::RuntimeRenamePlan;
use crate::shared::errors::AppError;
use std::collections::HashSet;
use std::path::Path;
pub(super) fn validate_plans(plans: &[RuntimeRenamePlan]) -> Result<(), AppError> {
    let mut old_paths = HashSet::new();
    let mut new_paths = HashSet::new();

    for plan in plans {
        if !old_paths.insert(normalize_for_collision(plan.old_path())) {
            return Err(AppError::Internal(format!(
                "Duplicate mutation source path detected: {}",
                plan.old_path().display()
            )));
        }

        if !new_paths.insert(normalize_for_collision(plan.new_path())) {
            return Err(AppError::Internal(format!(
                "Duplicate mutation target path detected: {}",
                plan.new_path().display()
            )));
        }
    }

    Ok(())
}

fn normalize_for_collision(path: &Path) -> String {
    crate::shared::path_key::exact_location_key_for_path(path)
}

pub(super) fn validate_relative_path(path: &str) -> Result<(), AppError> {
    crate::platform::fs::guard::validate_relative_path(path)
}
