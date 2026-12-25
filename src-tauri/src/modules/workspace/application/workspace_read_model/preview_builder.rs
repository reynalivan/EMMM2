use std::path::{Component, Path, PathBuf};

use crate::modules::library::api::mods::info_json::{read_info_json, ModInfo};
use crate::modules::workspace::application::explorer::listing::{
    build_mod_folder_from_path, enrich_mod_folder_for_game, find_disabled_ancestor,
};
use crate::modules::workspace::application::workspace_read_model::common::{
    build_folder_warning, build_inactive_warning,
};
use crate::modules::workspace::application::workspace_read_model::explorer_mapper::map_workspace_node;
use crate::modules::workspace::application::workspace_read_model::selection::{
    resolve_existing_dir, resolve_existing_dir_under,
};
use crate::modules::workspace::domain::workspace::{
    WorkspaceExplorerNode, WorkspaceModInfoSummary, WorkspaceNode, WorkspacePreview,
    WorkspacePreviewContextStatus, WorkspacePreviewInput, WorkspacePreviewSelection,
    WorkspaceSelectionReconciliationReason, WorkspaceSelectionReconciliationStatus,
    WorkspaceWarning, WorkspaceWarningState, WorkspaceWarningSummary,
};
use crate::shared::errors::AppError;
use crate::shared::path_key::{path_starts_with_key, strip_path_prefix_preserve_display};

fn load_preview_mod_info_summary_fields(
    node_path: &str,
    display_name: &str,
    has_info_json: bool,
) -> WorkspaceModInfoSummary {
    let fallback = ModInfo::from_folder_name(display_name);
    let info = read_info_json(Path::new(node_path))
        .ok()
        .flatten()
        .unwrap_or(fallback);

    WorkspaceModInfoSummary {
        actual_name: if info.actual_name.trim().is_empty() {
            display_name.to_string()
        } else {
            info.actual_name
        },
        author: info.author,
        version: info.version,
        description: info.description,
        is_safe: info.is_safe,
        is_favorite: info.is_favorite,
        has_info_json,
    }
}

fn build_warning_summary(node: Option<&WorkspaceExplorerNode>) -> WorkspaceWarningSummary {
    let Some(node) = node else {
        return WorkspaceWarningSummary {
            state: WorkspaceWarningState::None,
            messages: Vec::new(),
        };
    };

    let mut messages: Vec<WorkspaceWarning> = node
        .warnings
        .iter()
        .map(|message| build_folder_warning(message))
        .collect();

    if let Some(reason) = node.inactive_reason.clone() {
        messages.push(build_inactive_warning(&reason));
    }

    let state = if messages.is_empty() {
        WorkspaceWarningState::None
    } else {
        WorkspaceWarningState::Warning
    };

    WorkspaceWarningSummary { state, messages }
}

fn build_display_subtitle(summary: &WorkspaceModInfoSummary) -> Option<String> {
    let author = summary.author.trim();
    let version = summary.version.trim();
    if author.is_empty() && version.is_empty() {
        return None;
    }

    if author.is_empty() {
        return Some(format!("v{version}"));
    }

    if version.is_empty() {
        return Some(author.to_string());
    }

    Some(format!("{author} • v{version}"))
}

pub(crate) fn empty_workspace_preview() -> WorkspacePreview {
    WorkspacePreview {
        selected_path: None,
        selected_node: None,
        is_flat_mod_root: false,
        display_title: None,
        display_subtitle: None,
        mod_info_summary: None,
        ini_summary: None,
        image_summary: None,
        warning_summary: WorkspaceWarningSummary {
            state: WorkspaceWarningState::None,
            messages: Vec::new(),
        },
    }
}

pub(crate) struct PreviewRead {
    pub context_status: WorkspacePreviewContextStatus,
    pub preview: WorkspacePreview,
    pub selection: WorkspacePreviewSelection,
}

fn unchanged_preview_selection(selected_mod_path: Option<String>) -> WorkspacePreviewSelection {
    WorkspacePreviewSelection {
        selected_mod_path,
        reconciliation_status: WorkspaceSelectionReconciliationStatus::Unchanged,
        reconciliation_reason: None,
        affected_paths: Vec::new(),
    }
}

fn cleared_preview_selection(selected_mod_path: Option<String>) -> WorkspacePreviewSelection {
    let affected_paths = selected_mod_path.into_iter().collect();
    WorkspacePreviewSelection {
        selected_mod_path: None,
        reconciliation_status: WorkspaceSelectionReconciliationStatus::Cleared,
        reconciliation_reason: Some(WorkspaceSelectionReconciliationReason::MissingModPath),
        affected_paths,
    }
}

fn paths_match_display(left: &str, right: &str) -> bool {
    left.replace('\\', "/") == right.replace('\\', "/")
}

fn resolved_preview_selection(
    requested_path: Option<String>,
    selected_mod_path: Option<String>,
) -> WorkspacePreviewSelection {
    let Some(requested_path) = requested_path else {
        return unchanged_preview_selection(selected_mod_path);
    };
    if selected_mod_path
        .as_deref()
        .is_none_or(|selected_path| !paths_match_display(selected_path, &requested_path))
    {
        return WorkspacePreviewSelection {
            selected_mod_path,
            reconciliation_status: WorkspaceSelectionReconciliationStatus::Fallback,
            reconciliation_reason: Some(WorkspaceSelectionReconciliationReason::MissingModPath),
            affected_paths: vec![requested_path],
        };
    }
    unchanged_preview_selection(selected_mod_path)
}

fn checked_relative_context(mods_path: &Path, sub_path: Option<&str>) -> Result<PathBuf, AppError> {
    let Some(sub_path) = sub_path.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(mods_path.to_path_buf());
    };
    let relative = Path::new(sub_path);
    if relative.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(AppError::Security(
            "Preview explorer path resolves outside of mods_path".to_string(),
        ));
    }
    Ok(mods_path.join(relative))
}

fn canonical_path_within(path: &Path, root: &Path) -> Result<Option<PathBuf>, AppError> {
    let Ok(canonical) = path.canonicalize() else {
        return Ok(None);
    };
    if !canonical.starts_with(root) {
        return Err(AppError::Security(
            "Preview path resolves outside of mods_path".to_string(),
        ));
    }
    Ok(Some(canonical))
}

fn is_direct_child(path: &Path, parent: &Path) -> bool {
    path.parent().is_some_and(|candidate| candidate == parent)
}

async fn preview_from_node(
    node: WorkspaceExplorerNode,
    is_flat_mod_root: bool,
) -> Result<WorkspacePreview, AppError> {
    let node_path = node.path.clone();
    let display_name = node.display_name.clone();
    let has_info_json = node.has_info_json;
    let warning_summary = build_warning_summary(Some(&node));
    let mod_info_summary = tokio::task::spawn_blocking(move || {
        load_preview_mod_info_summary_fields(&node_path, &display_name, has_info_json)
    })
    .await?;
    let display_title = Some(mod_info_summary.actual_name.clone());
    let display_subtitle = build_display_subtitle(&mod_info_summary);

    Ok(WorkspacePreview {
        selected_path: Some(node.path.clone()),
        selected_node: Some(WorkspaceNode::Explorer(node)),
        is_flat_mod_root,
        display_title,
        display_subtitle,
        mod_info_summary: Some(mod_info_summary),
        ini_summary: None,
        image_summary: None,
        warning_summary,
    })
}

#[allow(clippy::large_enum_variant)]
enum SelectedPreviewTargetDisk {
    None,
    MatchSelf,
    ResolvedChild(crate::modules::workspace::application::explorer::types::ModFolder),
}

struct PreviewDiskResolution {
    context_stale: bool,
    ancestor: Option<(String, String)>,
    self_node_disk: Option<crate::modules::workspace::application::explorer::types::ModFolder>,
    self_is_mod: bool,
    selected_target: SelectedPreviewTargetDisk,
}

fn resolve_preview_disk_state(
    mods_path: &str,
    explorer_sub_path: Option<&str>,
    requested_selection: Option<&str>,
) -> Result<PreviewDiskResolution, AppError> {
    let root = Path::new(mods_path);
    let Ok(canonical_root) = root.canonicalize() else {
        return Ok(PreviewDiskResolution {
            context_stale: true,
            ancestor: None,
            self_node_disk: None,
            self_is_mod: false,
            selected_target: SelectedPreviewTargetDisk::None,
        });
    };
    if !canonical_root.is_dir() {
        return Ok(PreviewDiskResolution {
            context_stale: true,
            ancestor: None,
            self_node_disk: None,
            self_is_mod: false,
            selected_target: SelectedPreviewTargetDisk::None,
        });
    }
    let requested_context = checked_relative_context(root, explorer_sub_path)?;
    let Some(canonical_context) = canonical_path_within(&requested_context, &canonical_root)?
    else {
        return Ok(PreviewDiskResolution {
            context_stale: true,
            ancestor: None,
            self_node_disk: None,
            self_is_mod: false,
            selected_target: SelectedPreviewTargetDisk::None,
        });
    };
    if !canonical_context.is_dir() {
        return Ok(PreviewDiskResolution {
            context_stale: true,
            ancestor: None,
            self_node_disk: None,
            self_is_mod: false,
            selected_target: SelectedPreviewTargetDisk::None,
        });
    }

    let root_lossy = root.to_string_lossy().to_string();
    let context_sub_path =
        strip_path_prefix_preserve_display(&requested_context.to_string_lossy(), &root_lossy, None);
    let ancestor = context_sub_path
        .as_deref()
        .and_then(|path| find_disabled_ancestor(&root_lossy, path));
    let self_node_disk = if canonical_context == canonical_root {
        None
    } else {
        build_mod_folder_from_path(&requested_context, context_sub_path.as_deref())
    };
    let self_is_mod = self_node_disk.as_ref().is_some_and(|folder| {
        matches!(
            folder.node_type.as_str(),
            "FlatModRoot" | "ModPackRoot" | "VariantContainer"
        )
    });

    let selected_target = match requested_selection {
        None => SelectedPreviewTargetDisk::MatchSelf,
        Some(selected_path) => {
            let selected = Path::new(selected_path);
            if !selected.is_absolute() {
                return Err(AppError::Security(
                    "Preview selected path must be absolute".to_string(),
                ));
            }
            if !path_starts_with_key(selected_path, mods_path, None) {
                return Err(AppError::Security(
                    "Preview selected path resolves outside of mods_path".to_string(),
                ));
            }
            let relative_selected =
                strip_path_prefix_preserve_display(selected_path, &root_lossy, None);
            let selected_on_disk = resolve_existing_dir(selected).or_else(|| {
                relative_selected
                    .as_deref()
                    .and_then(|rel| resolve_existing_dir_under(root, rel))
            });
            let canonical_selected = selected_on_disk
                .as_deref()
                .map(|path| canonical_path_within(path, &canonical_root))
                .transpose()?
                .flatten();
            let selected_is_existing_file =
                selected.is_file() && canonical_path_within(selected, &canonical_root)?.is_some();

            if canonical_selected.is_none()
                && self_is_mod
                && selected_is_existing_file
                && path_starts_with_key(selected_path, &requested_context.to_string_lossy(), None)
            {
                SelectedPreviewTargetDisk::MatchSelf
            } else if let Some(canonical_selected) = canonical_selected {
                if canonical_selected.is_dir()
                    && is_direct_child(&canonical_selected, &canonical_context)
                {
                    let disk_path =
                        selected_on_disk.expect("canonical selected path has a disk path");
                    let selected_sub_path = strip_path_prefix_preserve_display(
                        &disk_path.to_string_lossy(),
                        &root_lossy,
                        None,
                    );
                    match build_mod_folder_from_path(&disk_path, selected_sub_path.as_deref()) {
                        Some(disk_folder) => {
                            if self_is_mod
                                && disk_folder.node_type
                                    != crate::modules::workspace::domain::classifier::NodeType::ContainerFolder.as_str()
                            {
                                SelectedPreviewTargetDisk::MatchSelf
                            } else {
                                SelectedPreviewTargetDisk::ResolvedChild(disk_folder)
                            }
                        }
                        None => SelectedPreviewTargetDisk::None,
                    }
                } else if self_is_mod
                    && path_starts_with_key(
                        &canonical_selected.to_string_lossy(),
                        &canonical_context.to_string_lossy(),
                        None,
                    )
                {
                    SelectedPreviewTargetDisk::MatchSelf
                } else {
                    SelectedPreviewTargetDisk::None
                }
            } else {
                SelectedPreviewTargetDisk::None
            }
        }
    };

    Ok(PreviewDiskResolution {
        context_stale: false,
        ancestor,
        self_node_disk,
        self_is_mod,
        selected_target,
    })
}

/// Builds one preview directly from disk. It deliberately avoids the explorer
/// listing and object read-model so selecting a mod cannot retraverse siblings.
pub(crate) async fn read_preview(
    pool: &sqlx::SqlitePool,
    input: &WorkspacePreviewInput,
    mods_path: &str,
) -> Result<PreviewRead, AppError> {
    let requested_selection = input
        .selected_mod_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string);
    let mods_path_owned = mods_path.to_string();
    let explorer_sub_path = input.explorer_sub_path.clone();
    let requested_selection_clone = requested_selection.clone();
    let disk = tokio::task::spawn_blocking(move || {
        resolve_preview_disk_state(
            &mods_path_owned,
            explorer_sub_path.as_deref(),
            requested_selection_clone.as_deref(),
        )
    })
    .await??;

    if disk.context_stale {
        return Ok(PreviewRead {
            context_status: WorkspacePreviewContextStatus::ContextStale,
            preview: empty_workspace_preview(),
            selection: unchanged_preview_selection(requested_selection),
        });
    }

    let ancestor_disabled_by = disk.ancestor.as_ref().map(|(name, _)| name.as_str());
    let selected_path = requested_selection.as_deref();
    let self_is_flat_mod = disk.self_node_disk.as_ref().is_some_and(|folder| {
        folder.node_type
            == crate::modules::workspace::domain::classifier::NodeType::FlatModRoot.as_str()
            || disk.self_is_mod
    });

    let target_node = match disk.selected_target {
        SelectedPreviewTargetDisk::None => None,
        SelectedPreviewTargetDisk::MatchSelf => {
            if let Some(mut folder) = disk.self_node_disk {
                enrich_mod_folder_for_game(pool, &input.game_id, mods_path, &mut folder).await?;
                Some(map_workspace_node(folder, ancestor_disabled_by))
            } else {
                None
            }
        }
        SelectedPreviewTargetDisk::ResolvedChild(mut disk_folder) => {
            enrich_mod_folder_for_game(pool, &input.game_id, mods_path, &mut disk_folder).await?;
            Some(map_workspace_node(disk_folder, ancestor_disabled_by))
        }
    };

    let Some(target_node) = target_node else {
        if selected_path.is_none() {
            return Ok(PreviewRead {
                context_status: WorkspacePreviewContextStatus::Ready,
                preview: empty_workspace_preview(),
                selection: unchanged_preview_selection(requested_selection),
            });
        }
        return Ok(PreviewRead {
            context_status: WorkspacePreviewContextStatus::Ready,
            preview: empty_workspace_preview(),
            selection: cleared_preview_selection(requested_selection),
        });
    };
    let preview = preview_from_node(target_node, self_is_flat_mod).await?;
    Ok(PreviewRead {
        context_status: WorkspacePreviewContextStatus::Ready,
        selection: resolved_preview_selection(requested_selection, preview.selected_path.clone()),
        preview,
    })
}
