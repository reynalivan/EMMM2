//! Execution helpers and switch-impact builders for prepared workspace switches.

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;

use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::modules::workspace::domain::workspace::{
    WorkspaceImpact, WorkspacePathRewrite, WorkspaceRefreshScope, WorkspaceSwitchResult,
    WorkspaceSwitchStatus,
};

use super::{PreparedModSwitch, PreparedWorkspaceExecutionError};

pub(super) fn base_switch_result(
    status: WorkspaceSwitchStatus,
    primary_path: Option<String>,
    changed_folder_paths: Vec<String>,
    changed_object_ids: Vec<String>,
    impact: WorkspaceImpact,
) -> WorkspaceSwitchResult {
    WorkspaceSwitchResult {
        status,
        primary_path,
        changed_folder_paths,
        changed_object_ids,
        duplicates: Vec::new(),
        parent_enable_requirement: None,
        impact,
        sync_warning: None,
        runtime_sync_generation: None,
        source_epoch: None,
        disk_revision: None,
    }
}

pub(super) fn default_switch_refresh_scopes() -> Vec<WorkspaceRefreshScope> {
    vec![
        WorkspaceRefreshScope::Workspace,
        WorkspaceRefreshScope::FolderStructure,
        WorkspaceRefreshScope::ObjectRows,
        WorkspaceRefreshScope::RuntimeState,
        WorkspaceRefreshScope::Collections,
        WorkspaceRefreshScope::Dashboard,
        WorkspaceRefreshScope::ActiveKeybindings,
        WorkspaceRefreshScope::Preview,
        WorkspaceRefreshScope::Conflicts,
    ]
}

pub(super) fn build_switch_impact(
    original_path: Option<&str>,
    primary_path: Option<&str>,
    changed_folder_paths: &[String],
    changed_object_ids: &[String],
) -> WorkspaceImpact {
    let rewrites = match (original_path, primary_path) {
        (Some(old_path), Some(new_path)) if old_path != new_path => {
            vec![WorkspacePathRewrite {
                old_path: old_path.to_string(),
                new_path: new_path.to_string(),
            }]
        }
        _ => Vec::new(),
    };

    WorkspaceImpact {
        rewrites,
        changed_object_ids: changed_object_ids.to_vec(),
        changed_folder_paths: changed_folder_paths.to_vec(),
        refresh_scopes: default_switch_refresh_scopes(),
        warnings: Vec::new(),
    }
}

impl PreparedModSwitch {
    pub(crate) async fn execute_batches(
        &self,
        app: Option<&tauri::AppHandle>,
        watcher: &WatcherState,
    ) -> Result<WorkspaceSwitchResult, PreparedWorkspaceExecutionError> {
        let cancel = AtomicBool::new(false);
        let mut executions: Vec<(
            &crate::modules::library::api::mods::bulk::PreparedBulkToggle,
            Vec<u32>,
        )> = Vec::new();
        let mut success = Vec::new();
        let mut rewrites = Vec::new();
        for batch in &self.batches {
            let execution =
                crate::modules::library::api::mods::bulk::execute_prepared_bulk_toggle_maybe_app(
                    app,
                    watcher,
                    batch,
                    &cancel,
                    "workspace-switch",
                    false,
                )
                .await;
            if !execution.result.failures.is_empty() {
                if let Err(error) =
                    crate::modules::library::api::mods::bulk::rollback_prepared_bulk_toggle(
                        watcher,
                        batch,
                        &execution.applied_sequences,
                    )
                    .await
                {
                    return Err(PreparedWorkspaceExecutionError::Compensation(error));
                }
                for (rollback_batch, rollback_sequences) in executions.iter().rev() {
                    if let Err(error) =
                        crate::modules::library::api::mods::bulk::rollback_prepared_bulk_toggle(
                            watcher,
                            rollback_batch,
                            rollback_sequences,
                        )
                        .await
                    {
                        return Err(PreparedWorkspaceExecutionError::Compensation(error));
                    }
                }
                return Err(PreparedWorkspaceExecutionError::Apply(
                    execution.result.failures[0].error.clone(),
                ));
            }
            success.extend(execution.result.success.iter().cloned());
            rewrites.extend(execution.result.path_rewrites.iter().cloned());
            executions.push((batch, execution.applied_sequences));
        }

        rewrites.extend(self.logical_rewrites.iter().cloned());
        let primary_path = Some(self.final_target_path.clone());
        let changed_folder_paths = collect_changed_folder_paths(&rewrites, &success);
        let status = if rewrites.is_empty() {
            WorkspaceSwitchStatus::Noop
        } else {
            WorkspaceSwitchStatus::Applied
        };
        let mut impact = build_switch_impact(
            Some(&self.target_path),
            primary_path.as_deref(),
            &changed_folder_paths,
            &self.changed_object_ids,
        );
        impact.rewrites = rewrites;
        Ok(WorkspaceSwitchResult {
            status,
            primary_path,
            changed_folder_paths,
            changed_object_ids: self.changed_object_ids.clone(),
            duplicates: self.duplicates.clone(),
            parent_enable_requirement: None,
            impact,
            sync_warning: None,
            runtime_sync_generation: None,
            source_epoch: None,
            disk_revision: None,
        })
    }
}

/// Collect one final physical path per changed folder (deduplicated by
/// normalized folder identity) so downstream toast/counters never double-count
/// both `old_path` and `new_path` of a single rename. Exact `(old, new)` pairs
/// remain in `impact.rewrites`.
fn collect_changed_folder_paths(
    rewrites: &[WorkspacePathRewrite],
    success: &[String],
) -> Vec<String> {
    let mut seen = HashSet::new();
    rewrites
        .iter()
        .map(|rewrite| rewrite.new_path.clone())
        .chain(success.iter().cloned())
        .filter(|path| seen.insert(crate::shared::path_key::folder_path_key(path, None)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_mod_toggle_reports_one_changed_folder_path_not_two() {
        let rewrites = vec![WorkspacePathRewrite {
            old_path: r"E:\Mods\Amber\DISABLED Blue".to_string(),
            new_path: r"E:\Mods\Amber\Blue".to_string(),
        }];
        let success = vec![r"E:\Mods\Amber\Blue".to_string()];

        let changed = collect_changed_folder_paths(&rewrites, &success);
        assert_eq!(changed, vec![r"E:\Mods\Amber\Blue".to_string()]);
    }

    #[test]
    fn multiple_mod_toggles_report_exact_count() {
        let rewrites = vec![
            WorkspacePathRewrite {
                old_path: r"E:\Mods\Amber\DISABLED Blue".to_string(),
                new_path: r"E:\Mods\Amber\Blue".to_string(),
            },
            WorkspacePathRewrite {
                old_path: r"E:\Mods\Amber\Red".to_string(),
                new_path: r"E:\Mods\Amber\DISABLED Red".to_string(),
            },
        ];
        let success = vec![
            r"E:\Mods\Amber\Blue".to_string(),
            r"E:\Mods\Amber\DISABLED Red".to_string(),
        ];

        let changed = collect_changed_folder_paths(&rewrites, &success);
        assert_eq!(changed.len(), 2);
    }
}
