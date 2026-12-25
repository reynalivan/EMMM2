use super::super::types::{
    ModAssetEntry, ModAssetManifest, ModAssetManifestCounts, ModHealthIssue, ModHealthSeverity,
};
use super::{
    issue, path_key, relative_path, resource_identity, ParsedIni, ReferencedAsset, ScannedFile,
};
use crate::shared::errors::AppError;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn build_asset_manifest(
    mod_root: &Path,
    files: &[ScannedFile],
    parsed: &ParsedIni,
    issues: &mut Vec<ModHealthIssue>,
) -> Result<ModAssetManifest, AppError> {
    let mut referenced_assets: BTreeMap<String, ReferencedAsset> = BTreeMap::new();
    let mut external_references: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let file_index = files
        .iter()
        .map(|file| (path_key(&file.relative_path), file))
        .collect::<HashMap<_, _>>();

    for reference in &parsed.resource_files {
        let Some(relative_resource) =
            resource_relative_path(&reference.source_file, &reference.resource_path)
        else {
            issues.push(issue(
                ModHealthSeverity::Error,
                "resource_path_unsafe",
                "Resource filename must stay inside the mod folder",
                &reference.source_file,
                Some(&reference.section),
                Some(reference.line),
            ));
            external_references
                .entry(reference.resource_path.clone())
                .or_default()
                .insert(reference.source_file.clone());
            continue;
        };

        let candidate = mod_root.join(relative_resource);
        let Ok(metadata) = fs::symlink_metadata(&candidate) else {
            issues.push(issue(
                ModHealthSeverity::Error,
                "resource_missing",
                "Referenced resource file is missing",
                &reference.source_file,
                Some(&reference.section),
                Some(reference.line),
            ));
            continue;
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            issues.push(issue(
                ModHealthSeverity::Error,
                "resource_path_unsafe",
                "Referenced resource must be a regular file inside the mod folder",
                &reference.source_file,
                Some(&reference.section),
                Some(reference.line),
            ));
            continue;
        }
        let canonical_candidate = candidate.canonicalize()?;
        if !canonical_candidate.starts_with(mod_root) {
            issues.push(issue(
                ModHealthSeverity::Error,
                "resource_path_unsafe",
                "Referenced resource resolves outside the mod folder",
                &reference.source_file,
                Some(&reference.section),
                Some(reference.line),
            ));
            continue;
        }
        let relative = relative_path(mod_root, &canonical_candidate)?;
        let Some(_) = file_index.get(&path_key(&relative)) else {
            issues.push(issue(
                ModHealthSeverity::Error,
                "resource_missing",
                "Referenced resource file is unavailable for analysis",
                &reference.source_file,
                Some(&reference.section),
                Some(reference.line),
            ));
            continue;
        };
        let asset = referenced_assets.entry(path_key(&relative)).or_default();
        if reference.inactive {
            asset.inactive_sources.insert(reference.source_file.clone());
        } else {
            asset.active_sources.insert(reference.source_file.clone());
        }
    }

    for reference in &parsed.resource_symbols {
        let active = resource_identity(&reference.resource_name, &reference.namespace, false);
        let global = resource_identity(&reference.resource_name, "", false);
        let inactive = resource_identity(&reference.resource_name, &reference.namespace, true);
        if parsed.declared_resources.contains(&active)
            || parsed.declared_resources.contains(&global)
            || (reference.inactive && parsed.declared_resources.contains(&inactive))
        {
            continue;
        }
        if reference.resource_name.contains('\\') {
            external_references
                .entry(reference.resource_name.clone())
                .or_default()
                .insert(reference.source_file.clone());
            continue;
        }
        issues.push(issue(
            ModHealthSeverity::Error,
            "resource_undeclared",
            "Referenced resource has no matching [Resource...] declaration",
            &reference.source_file,
            Some(&reference.section),
            Some(reference.line),
        ));
    }

    let mut manifest = ModAssetManifest::default();
    for file in files
        .iter()
        .filter(|file| !excluded_from_assets(&file.relative_path))
    {
        let Some(reference) = referenced_assets.get(&path_key(&file.relative_path)) else {
            manifest.orphan.push(asset_entry(file, BTreeSet::new()));
            continue;
        };
        let mut sources = reference.active_sources.clone();
        sources.extend(reference.inactive_sources.iter().cloned());
        if reference.active_sources.is_empty() {
            manifest.inactive_only.push(asset_entry(file, sources));
        } else {
            manifest.referenced.push(asset_entry(file, sources));
        }
    }
    manifest.external_reference = external_references
        .into_iter()
        .map(|(resource_path, source_files)| ModAssetEntry {
            asset_role: None,
            relative_path: resource_path,
            size_bytes: 0,
            source_files: source_files.into_iter().collect(),
        })
        .collect();
    manifest.counts = ModAssetManifestCounts {
        referenced: manifest.referenced.len() as u64,
        inactive_only: manifest.inactive_only.len() as u64,
        orphan: manifest.orphan.len() as u64,
        external_reference: manifest.external_reference.len() as u64,
    };
    Ok(manifest)
}

fn resource_relative_path(source_file: &str, raw_path: &str) -> Option<PathBuf> {
    let path = raw_path.trim();
    if path.starts_with("\\\\")
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains(':')
    {
        return None;
    }
    let mut relative = Path::new(source_file).parent()?.to_path_buf();
    for component in path.replace('\\', "/").split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if !relative.pop() {
                    return None;
                }
            }
            name => relative.push(name),
        }
    }
    Some(relative)
}

pub(super) fn excluded_from_assets(relative_path: &str) -> bool {
    let file_name = Path::new(relative_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let extension = Path::new(relative_path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    extension == "ini"
        || extension == "bak"
        || file_name == "info.json"
        || file_name == ".mod_viewer.json"
        || file_name.starts_with("preview.")
}

fn split_stem_tokens(stem: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = stem.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        let prev = idx.checked_sub(1).and_then(|i| chars.get(i)).copied();
        let next = chars.get(idx + 1).copied();
        let split_camel = ch.is_ascii_uppercase()
            && (prev.is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
                || (prev.is_some_and(|p| p.is_ascii_uppercase())
                    && next.is_some_and(|n| n.is_ascii_lowercase())));
        if split_camel && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        current.push(ch.to_ascii_lowercase());
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn infer_asset_role(relative_path: &str) -> Option<&'static str> {
    let path = Path::new(relative_path);
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension == "ib" {
        return Some("IndexBuffer");
    }
    if extension == "buf" {
        return Some("VertexBuffer");
    }

    let raw_stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if raw_stem.is_empty() {
        return None;
    }
    let stem = raw_stem.to_ascii_lowercase();
    let tokens = split_stem_tokens(raw_stem);

    const ROLE_RULES: &[(&str, &[&str], &[&str])] = &[
        ("NormalMap", &["normalmap"], &["normal"]),
        ("LightMap", &["lightmap"], &[]),
        ("ShadowRamp", &["shadowramp"], &["shadow"]),
        ("Specular", &["specular"], &["spec"]),
        ("Emissive", &["emissive"], &["glow"]),
        ("Mask", &["alphamask"], &["mask"]),
        ("Diffuse", &["diffuse", "albedo"], &["color"]),
    ];

    for (role, substrings, exact_tokens) in ROLE_RULES {
        if substrings.iter().any(|needle| stem.contains(needle))
            || exact_tokens
                .iter()
                .any(|token| tokens.iter().any(|candidate| candidate == token))
        {
            return Some(role);
        }
    }
    None
}

fn asset_entry(file: &ScannedFile, source_files: BTreeSet<String>) -> ModAssetEntry {
    ModAssetEntry {
        asset_role: infer_asset_role(&file.relative_path).map(str::to_string),
        relative_path: file.relative_path.clone(),
        size_bytes: file.size_bytes,
        source_files: source_files.into_iter().collect(),
    }
}
