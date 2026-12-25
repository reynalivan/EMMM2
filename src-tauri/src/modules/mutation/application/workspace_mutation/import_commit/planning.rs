use super::*;

pub(super) fn physical_import_name(planned_name: &str, force_disabled: bool) -> String {
    crate::modules::library::api::mods::core_ops::standardize_prefix(planned_name, !force_disabled)
}

pub(super) fn validate_selected_items(
    items: &[ImportItem],
    item_ids: &[String],
) -> Result<BTreeSet<String>, AppError> {
    if item_ids.is_empty() {
        return Err(AppError::Validation(
            "Select at least one ready import item".to_string(),
        ));
    }
    let selected = item_ids.iter().cloned().collect::<BTreeSet<_>>();
    if selected.len() != item_ids.len() {
        return Err(AppError::Validation(
            "Import item IDs must be unique".to_string(),
        ));
    }
    for item_id in &selected {
        let Some(item) = items.iter().find(|item| &item.id == item_id) else {
            return Err(AppError::Validation(format!(
                "Import item '{item_id}' does not belong to this batch"
            )));
        };
        if !matches!(
            item.status,
            ImportItemStatus::Ready
                | ImportItemStatus::Committing
                | ImportItemStatus::Reconciling
                | ImportItemStatus::FinalizingMetadata
                | ImportItemStatus::Partial
                | ImportItemStatus::MetadataPending
        ) {
            return Err(AppError::Validation(format!(
                "Import item '{item_id}' is neither ready nor resumable"
            )));
        }
    }
    Ok(selected)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn resolve_plan(
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::api::import_batch::types::ImportBatch,
    item: &ImportItem,
    master_db: &MasterDb,
    mods_root: &Path,
    staging_root: &Path,
    ready_to_move_root: Option<&Path>,
    force_disabled: bool,
) -> Result<PlannedMove, AppError> {
    let source = Path::new(
        item.staging_path
            .as_deref()
            .unwrap_or(item.source_path.as_str()),
    )
    .canonicalize()
    .map_err(|error| {
        AppError::Validation(format!(
            "stale_preview: source '{}' is unavailable: {error}",
            item.source_path
        ))
    })?;
    let physical_name = physical_import_name(&item.planned_name, force_disabled);
    let source_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&source)?;
    let source_root_proof = if item.staging_path.is_some() {
        SourceRootProof::capture(staging_root, &source)?
    } else if batch.flow == ImportFlow::ReadyToMove {
        match ready_to_move_root {
            Some(root) => SourceRootProof::capture(root, &source)?,
            None => None,
        }
    } else {
        None
    };
    crate::modules::library::api::mods::core_ops::validate_folder_name_component(&physical_name)?;
    let (object_dir, creates_object) =
        resolve_object_dir(pool, batch, item, master_db, mods_root).await?;
    ensure_target_under_root(mods_root, &object_dir, creates_object)?;
    let placement_dir = append_target_subpath(&object_dir, batch.target_subpath.as_deref())?;
    let target = placement_dir.join(physical_name);
    ensure_target_under_root(mods_root, &target, true)?;
    let destination_proof = DestinationAncestryProof::capture(mods_root, &target)?;
    Ok(PlannedMove {
        source_proof,
        source_root_proof,
        destination_proof,
        item: item.clone(),
        source,
        object_dir,
        target,
        creates_object,
    })
}

pub(super) async fn resolve_object_dir(
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::api::import_batch::types::ImportBatch,
    item: &ImportItem,
    master_db: &MasterDb,
    mods_root: &Path,
) -> Result<(PathBuf, bool), AppError> {
    if let Some(object_id) = &item.destination_object_id {
        if item.decision == ImportDecision::KeepSpecificTarget
            && batch.target_object_id.as_ref() != Some(object_id)
        {
            return Err(AppError::Validation(
                "Specific-target confirmation no longer points at its owning object".to_string(),
            ));
        }
        let resolved =
            resolve_existing_object_directory(pool, &batch.game_id, object_id, mods_root).await?;
        let canonical = resolved.canonicalize().map_err(|error| {
            AppError::Validation(format!("Destination object is unavailable: {error}"))
        })?;
        Ok((canonical, false))
    } else {
        let entry_key = item.selected_entry_key.as_deref().ok_or_else(|| {
            AppError::Validation("Create-folder decision has no canonical entry".to_string())
        })?;
        let entry = master_db
            .entries
            .iter()
            .find(|entry| {
                entry.entry_kind == EntryKind::Canonical
                    && crate::modules::workspace::api::scanner::sync::helpers::canonical_entry_key(
                        &entry.name,
                    ) == entry_key
            })
            .ok_or_else(|| {
                AppError::Validation(
                    "Create folder is allowed only for a canonical MasterDB entry".to_string(),
                )
            })?;
        if item.match_category.map(|category| category.as_str()) != Some(entry.object_type.as_str())
        {
            return Err(AppError::Validation(
                "Canonical entry no longer matches the confirmed category".to_string(),
            ));
        }
        crate::modules::library::api::mods::core_ops::validate_folder_name_component(&entry.name)?;
        Ok((mods_root.join(&entry.name), true))
    }
}

pub(super) fn ensure_target_under_root(
    root: &Path,
    target: &Path,
    may_not_exist: bool,
) -> Result<(), AppError> {
    let checked = if target.exists() {
        target.canonicalize()?
    } else if may_not_exist {
        let mut ancestor = target.parent();
        while let Some(path) = ancestor {
            if path.exists() {
                let canonical = path.canonicalize()?;
                if !canonical.starts_with(root) {
                    return Err(AppError::Security(format!(
                        "Import destination escapes the configured mods path: {}",
                        target.display()
                    )));
                }
                return Ok(());
            }
            ancestor = path.parent();
        }
        return Err(AppError::Security(
            "Import destination has no existing parent".to_string(),
        ));
    } else {
        return Err(AppError::Validation(format!(
            "Import destination is unavailable: {}",
            target.display()
        )));
    };
    if checked.starts_with(root) {
        Ok(())
    } else {
        Err(AppError::Security(format!(
            "Import destination escapes the configured mods path: {}",
            target.display()
        )))
    }
}

pub(super) fn validate_unique_targets(plans: &[PlannedMove]) -> Result<(), AppError> {
    let mut targets = BTreeSet::new();
    for plan in plans {
        let key = crate::shared::path_key::folder_path_key(&plan.target.to_string_lossy(), None);
        if !targets.insert(key) {
            return Err(AppError::Validation(format!(
                "Multiple import items resolve to the same destination: {}",
                plan.target.display()
            )));
        }
    }
    Ok(())
}

pub(super) fn validate_preview_fingerprint(plan: &PlannedMove) -> Result<(), AppError> {
    let expected = plan.item.fingerprint.as_ref().ok_or_else(|| {
        AppError::Validation(format!(
            "stale_preview: import item '{}' has no source fingerprint",
            plan.item.id
        ))
    })?;
    let current = crate::modules::catalog::api::match_engine::inspection::inspect_source(
        &crate::modules::catalog::api::match_engine::inspection::InspectionRequest {
            source_path: plan.source.clone(),
            planned_name: Some(plan.item.planned_name.clone()),
            match_extensions: vec![
                "ini".to_string(),
                "dds".to_string(),
                "buf".to_string(),
                "ib".to_string(),
            ],
        },
    )?
    .fingerprint;
    if fingerprint_matches(expected, &current) {
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "stale_preview: source changed after analysis for item '{}'",
            plan.item.id
        )))
    }
}

pub(super) fn precompute_plan_manifests(
    plans: &[PlannedMove],
) -> Result<
    std::collections::BTreeMap<
        String,
        crate::modules::ingestion::api::import_batch::payload_manifest::PayloadManifest,
    >,
    AppError,
> {
    let mut manifests = std::collections::BTreeMap::new();
    for plan in plans {
        let expected_manifest = plan.item.payload_manifest.as_ref().ok_or_else(|| {
            AppError::Validation(format!(
                "stale_preview: import item '{}' has no payload manifest",
                plan.item.id
            ))
        })?;
        let current_manifest = crate::modules::ingestion::api::import_batch::payload_manifest::build_validated_import_payload_manifest(
            &plan.source,
            None,
        )?;
        if current_manifest.version != expected_manifest.version
            || current_manifest.content_sha256 != expected_manifest.content_sha256
        {
            return Err(AppError::Validation(format!(
                "stale_preview: payload changed after analysis for item '{}'",
                plan.item.id
            )));
        }
        manifests.insert(plan.item.id.clone(), current_manifest);
    }
    Ok(manifests)
}

pub(super) fn validate_targets_still_available_with_manifests(
    plans: &[PlannedMove],
    manifests: &std::collections::BTreeMap<
        String,
        crate::modules::ingestion::api::import_batch::payload_manifest::PayloadManifest,
    >,
    snapshot: &crate::modules::ingestion::api::import_batch::target_manifest_index::ObservedModRootsSnapshot,
    target_manifest_index: &crate::modules::ingestion::api::import_batch::target_manifest_index::TargetManifestIndexState,
) -> Result<(), AppError> {
    for plan in plans {
        let expected_manifest = plan.item.payload_manifest.as_ref().ok_or_else(|| {
            AppError::Validation(format!(
                "stale_preview: import item '{}' has no payload manifest",
                plan.item.id
            ))
        })?;
        let current_manifest = manifests.get(&plan.item.id).ok_or_else(|| {
            AppError::Validation(format!(
                "stale_preview: import item '{}' lost its precomputed manifest",
                plan.item.id
            ))
        })?;
        let quick_meta = crate::modules::ingestion::api::import_batch::payload_manifest::payload_manifest_metadata(
            &plan.source,
            None,
        )?;
        if quick_meta.file_count != expected_manifest.file_count
            || quick_meta.total_size_bytes != expected_manifest.total_size_bytes
        {
            return Err(AppError::Validation(format!(
                "stale_preview: payload changed after analysis for item '{}'",
                plan.item.id
            )));
        }
        validate_no_new_installed_duplicate(
            &plan.item.id,
            target_manifest_index
                .find_existing_payload_match_in_snapshot(snapshot, current_manifest),
        )?;
        let Some(parent) = plan.target.parent() else {
            return Err(AppError::Validation(
                "Import destination has no parent".to_string(),
            ));
        };
        if !parent.exists() {
            continue;
        }
        let Some(target_name) = plan.target.file_name().and_then(|name| name.to_str()) else {
            return Err(AppError::Validation(format!(
                "Import destination has an invalid folder name: {}",
                plan.target.display()
            )));
        };
        if let Some(existing) =
            crate::modules::library::api::mods::core_ops::find_sibling_identity_collision(
                parent,
                target_name,
                None,
            )
        {
            return Err(AppError::Validation(format!(
                "target_changed: destination '{}' is now occupied by '{}'; refresh this item before committing",
                plan.target.display(),
                existing.display()
            )));
        }
    }
    Ok(())
}

pub(super) fn validate_no_new_installed_duplicate(
    item_id: &str,
    installed_match: Result<Option<PathBuf>, AppError>,
) -> Result<(), AppError> {
    match installed_match {
        Ok(Some(existing)) => Err(AppError::Validation(format!(
            "target_changed: an identical payload is now installed at '{}'; refresh this item before committing",
            existing.display()
        ))),
        Ok(None) => Ok(()),
        Err(error) => {
            log::warn!(
                "Skipping installed-payload duplicate verification while committing '{}'; exact destination collision checks will still run: {error}",
                item_id
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::physical_import_name;

    #[test]
    fn physical_import_name_enforces_disabled_prefix_under_safe_mode() {
        assert_eq!(physical_import_name("MyMod", true), "DISABLED MyMod");
        assert_eq!(
            physical_import_name("DISABLED MyMod", true),
            "DISABLED MyMod"
        );
        assert_eq!(physical_import_name("DISABLED MyMod", false), "MyMod");
        assert_eq!(physical_import_name("MyMod", false), "MyMod");
    }
}
