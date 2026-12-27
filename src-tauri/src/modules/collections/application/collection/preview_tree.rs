use crate::modules::collections::domain::collection::{CollectionMod, CollectionObject};
use crate::modules::workspace::api::domain::classifier::{NodeType, TerminalFolderResolver};
use crate::shared::path_key::resolve_collection_path;

#[derive(Debug, Clone)]
pub struct PreviewTerminalMetadata {
    pub preview_path: Option<String>,
    pub node_type: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
struct PreviewDescriptor {
    display_path: String,
    node_type: NodeType,
    warnings: Vec<String>,
}

pub fn resolve_preview_terminal_metadata(
    object: Option<&CollectionObject>,
    member: &CollectionMod,
    mods_path: Option<&str>,
) -> PreviewTerminalMetadata {
    let mut resolver = TerminalFolderResolver::default();
    resolve_preview_terminal_metadata_with_resolver(object, member, mods_path, &mut resolver)
}

pub fn resolve_preview_terminal_metadata_with_resolver(
    object: Option<&CollectionObject>,
    member: &CollectionMod,
    mods_path: Option<&str>,
    resolver: &mut TerminalFolderResolver,
) -> PreviewTerminalMetadata {
    let descriptor = build_preview_descriptor(object, member, mods_path, resolver);
    PreviewTerminalMetadata {
        preview_path: Some(descriptor.display_path),
        node_type: Some(descriptor.node_type.as_str().to_string()),
        warnings: descriptor.warnings,
    }
}

fn build_preview_descriptor(
    object: Option<&CollectionObject>,
    member: &CollectionMod,
    mods_path: Option<&str>,
    resolver: &mut TerminalFolderResolver,
) -> PreviewDescriptor {
    if let Some(descriptor) = descriptor_from_stored_metadata(member) {
        return descriptor;
    }

    let fallback_name = member.display_name.as_deref().unwrap_or("mod");
    let mut anchors = Vec::with_capacity(2);
    if let Some(object) = object {
        if let Some(path_key) = object.path_key.as_deref() {
            anchors.push(path_key);
        }
        if let Some(display_name) = object.display_name.as_deref() {
            anchors.push(display_name);
        }
    }
    let relative_segments = TerminalFolderResolver::relative_segments_for_anchors(
        &anchors,
        &member.mod_path,
        fallback_name,
    );
    let terminal_path = resolve_collection_path(&member.mod_path, mods_path);
    if terminal_path.as_ref().is_some_and(|path| !path.exists()) {
        return PreviewDescriptor {
            display_path: member.mod_path.clone(),
            node_type: NodeType::FlatModRoot,
            warnings: Vec::new(),
        };
    }

    let candidate_paths =
        TerminalFolderResolver::cumulative_candidate_paths(&terminal_path, relative_segments.len());
    for candidate_path in candidate_paths {
        let Some((node_type, warnings)) =
            resolver.classify_terminal_with_warnings(candidate_path.as_deref())
        else {
            continue;
        };

        let display_path = candidate_path
            .as_ref()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| member.mod_path.clone());

        return PreviewDescriptor {
            display_path,
            node_type,
            warnings,
        };
    }

    let (terminal_type, warnings) = terminal_path
        .as_deref()
        .map(|path| resolver.classify_with_warnings(path))
        .unwrap_or((NodeType::FlatModRoot, Vec::new()));

    PreviewDescriptor {
        display_path: terminal_path
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| member.mod_path.clone()),
        node_type: terminal_type,
        warnings,
    }
}

fn descriptor_from_stored_metadata(member: &CollectionMod) -> Option<PreviewDescriptor> {
    let stored_path = member.preview_path.clone()?;
    let stored_type = NodeType::from_str_label(member.node_type.as_deref()?)?;
    Some(PreviewDescriptor {
        display_path: stored_path,
        node_type: stored_type,
        warnings: member.warnings.clone(),
    })
}
