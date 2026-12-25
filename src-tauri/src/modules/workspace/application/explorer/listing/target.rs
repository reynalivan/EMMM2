use std::path::{Path, PathBuf};

use crate::shared::errors::AppError;
use crate::shared::path_key::resolve_relative_dir_with_disabled_fallback;

pub(super) struct ResolvedListingTarget {
    pub base: PathBuf,
    pub target: PathBuf,
    pub is_root_disabled: bool,
}

pub(super) fn resolve_listing_target(
    mods_path: &str,
    sub_path: Option<&str>,
) -> Result<ResolvedListingTarget, AppError> {
    let mut base = Path::new(mods_path).to_path_buf();
    let mut is_root_disabled = false;

    if !base.exists() {
        if let (Some(parent), Some(name)) = (base.parent(), base.file_name()) {
            let disabled_name = format!("{}{}", crate::DISABLED_PREFIX, name.to_string_lossy());
            let disabled_base = parent.join(disabled_name);
            if disabled_base.exists() {
                base = disabled_base;
                is_root_disabled = true;
            }
        }
    }

    if !base.exists() {
        return Err(AppError::Internal(format!(
            "Mods path does not exist: {mods_path}"
        )));
    }
    if !base.is_dir() {
        return Err(AppError::Internal(format!(
            "Mods path is not a directory: {mods_path}"
        )));
    }

    if let Some(sp) = sub_path {
        let requested = Path::new(sp);
        if requested.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        }) {
            return Err(AppError::Internal(
                "PathEscapeError: sub_path resolves outside of mods_path".to_string(),
            ));
        }
    }

    let target = match sub_path {
        Some(sp) if !sp.is_empty() => {
            resolve_relative_dir_with_disabled_fallback(&base, sp).unwrap_or_else(|| base.join(sp))
        }
        _ => base.clone(),
    };

    let canonical_base = base.canonicalize()?;
    let canonical_target = if target.exists() {
        target.canonicalize().unwrap_or_else(|_| target.clone())
    } else if let Some(sp) = sub_path.filter(|value| !value.is_empty()) {
        canonical_base.join(sp)
    } else {
        canonical_base.clone()
    };
    if !canonical_target.starts_with(&canonical_base) {
        return Err(AppError::Internal(
            "PathEscapeError: sub_path resolves outside of mods_path".to_string(),
        ));
    }

    Ok(ResolvedListingTarget {
        base,
        target,
        is_root_disabled,
    })
}
