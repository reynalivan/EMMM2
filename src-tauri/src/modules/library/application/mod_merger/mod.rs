pub mod animation;
pub mod repair;
mod rewrite;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use self::rewrite::{deduplicate_shared_assets, rewrite_variant_inis};
use crate::modules::library::application::ini::document::{
    decode_ini_source, MAX_PARSEABLE_INI_BYTES,
};
use crate::modules::library::application::ini::syntax::strip_3dmigoto_comment;
use crate::modules::library::application::mod_health::library_rules::{
    effective_path_char_len, WINDOWS_SAFE_PATH_WARN_LEN,
};
use crate::platform::fs::atomic_file::{atomic_write, create_staging_directory};
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::platform::fs::recycle_bin::move_path_to_recycle_bin;
use crate::shared::errors::AppError;

const MERGE_JOURNAL_FILE: &str = ".emmm_merge_journal.json";
const MAX_MERGE_SOURCES: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct MergeVariantPreviewDto {
    pub index: u32,
    pub source_folder: String,
    pub variant_dir: String,
    pub namespace: String,
    pub ini_count: u32,
    pub hashes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ModMergePreviewDto {
    pub output_folder: String,
    pub cycle_key: String,
    pub variants: Vec<MergeVariantPreviewDto>,
    pub shared_hashes: Vec<String>,
    pub warnings: Vec<String>,
    pub preview_ini: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ModMergeResultDto {
    pub output_folder: String,
    pub disabled_sources: Vec<String>,
    pub warnings: Vec<String>,
    pub deduplicated_files: u32,
    #[specta(type = f64)]
    pub saved_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ModMergeRollbackResultDto {
    pub restored_sources: Vec<String>,
    pub removed_merged_folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MergeJournal {
    output_folder: String,
    disabled_sources: Vec<(String, String)>, // (original_relative, disabled_relative)
}

fn validate_safe_relative_with_root(
    canonical_root: &Path,
    root: &Path,
    relative: &str,
) -> Result<PathBuf, AppError> {
    let trimmed = relative.trim();
    let rel = Path::new(trimmed);
    if trimmed.is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::Security(format!(
            "Invalid mod-relative path: {relative}"
        )));
    }
    let full = root.join(rel);
    let meta = fs::symlink_metadata(&full)
        .map_err(|err| AppError::NotFound(format!("Source mod unavailable ({relative}): {err}")))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(AppError::Security(format!(
            "Refusing symlink or non-directory mod source: {relative}"
        )));
    }
    let canonical = full.canonicalize()?;
    if !canonical.starts_with(canonical_root) {
        return Err(AppError::Security(format!(
            "Mod source escapes mods root: {relative}"
        )));
    }
    Ok(canonical)
}

fn validate_safe_relative(root: &Path, relative: &str) -> Result<PathBuf, AppError> {
    let canonical_root = root
        .canonicalize()
        .map_err(|err| AppError::NotFound(format!("Mods root unavailable: {err}")))?;
    validate_safe_relative_with_root(&canonical_root, root, relative)
}

fn sanitize_slug(input: &str) -> String {
    let slug: String = input
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        "MergedMod".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn validate_output_name(output_name: &str) -> Result<String, AppError> {
    let trimmed = output_name.trim();
    if trimmed.is_empty()
        || trimmed.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || trimmed == "."
        || trimmed == ".."
    {
        return Err(AppError::Validation(format!(
            "Invalid merged output folder name: {output_name}"
        )));
    }
    Ok(trimmed.to_string())
}

fn extract_hashes_from_ini(content: &str) -> Vec<String> {
    let mut hashes = BTreeSet::new();
    for line in content.lines() {
        let code = strip_3dmigoto_comment(line);
        if let Some((key, value)) = code.split_once('=') {
            if key.trim().eq_ignore_ascii_case("hash") {
                let raw = value
                    .trim()
                    .trim_start_matches("0x")
                    .trim_start_matches("0X");
                if raw.len() == 8 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
                    hashes.insert(raw.to_ascii_lowercase());
                }
            }
        }
    }
    hashes.into_iter().collect()
}

fn render_merged_controller_ini(
    slug: &str,
    cycle_key: &str,
    variants: &[MergeVariantPreviewDto],
) -> String {
    let values = (0..variants.len())
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let mut lines = vec![
        "; merged.ini — generated non-destructively by EMMM Mod Merger".to_string(),
        format!("namespace = EMMM\\Merged\\{slug}"),
        String::new(),
        "[Constants]".to_string(),
        "global persist $swapvar = 0".to_string(),
        "global $active = 0".to_string(),
        String::new(),
        "[Present]".to_string(),
        "post $active = 0".to_string(),
        String::new(),
        "[KeySwap]".to_string(),
        "condition = $active == 1".to_string(),
        format!("key = {}", cycle_key.trim().to_ascii_uppercase()),
        "type = cycle".to_string(),
        format!("$swapvar = {values}"),
        String::new(),
        "; Variant mapping (variant copies are namespace-isolated & gated by $swapvar):"
            .to_string(),
    ];
    for variant in variants {
        lines.push(format!(
            ";   $swapvar == {} -> {} ({})",
            variant.index, variant.variant_dir, variant.source_folder
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

fn copy_dir_recursive_no_symlinks(src: &Path, dst: &Path) -> Result<(), AppError> {
    fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src).follow_links(false) {
        let entry =
            entry.map_err(|err| AppError::Io(format!("Failed walking source mod: {err}")))?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|err| AppError::Io(format!("Path strip failed: {err}")))?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        if entry.file_type().is_symlink() {
            return Err(AppError::Security(format!(
                "Refusing to copy symlink inside mod folder: {}",
                entry.path().display()
            )));
        }
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn preview_mod_merge(
    mods_root: &Path,
    source_folders: &[String],
    output_name: &str,
    cycle_key: &str,
) -> Result<ModMergePreviewDto, AppError> {
    if source_folders.len() < 2 {
        return Err(AppError::Validation(
            "Select at least 2 mod folders to merge".to_string(),
        ));
    }
    if source_folders.len() > MAX_MERGE_SOURCES {
        return Err(AppError::Validation(format!(
            "Cannot merge more than {MAX_MERGE_SOURCES} mods at once"
        )));
    }
    let clean_output = validate_output_name(output_name)?;
    let validated_key =
        crate::modules::automation::api::hotkeys::validate_3dmigoto_binding(cycle_key)?;
    let slug = sanitize_slug(&clean_output);
    let output_path = mods_root.join(&clean_output);
    let mut warnings = Vec::new();
    if output_path.exists() {
        warnings.push(format!(
            "Output folder '{clean_output}' already exists; choose a different name before executing."
        ));
    }

    let canonical_mods = mods_root
        .canonicalize()
        .map_err(|err| AppError::NotFound(format!("Mods root unavailable: {err}")))?;
    let mut seen_sources = BTreeSet::new();
    let mut hash_owners: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut variants = Vec::new();

    for (idx, source) in source_folders.iter().enumerate() {
        let normalized = source.replace('\\', "/");
        if !seen_sources.insert(normalized.to_ascii_lowercase()) {
            return Err(AppError::Validation(format!(
                "Duplicate source mod selected: {source}"
            )));
        }
        let abs = validate_safe_relative_with_root(&canonical_mods, mods_root, source)?;
        let variant_dir = format!("Variant{:02}", idx + 1);
        let mut ini_count = 0u32;
        let mut variant_hashes = BTreeSet::new();

        for entry in WalkDir::new(&abs).follow_links(false).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let rel = entry.path().strip_prefix(&abs).unwrap_or(entry.path());
            let projected_dest = output_path.join(&variant_dir).join(rel);
            if effective_path_char_len(&projected_dest) >= WINDOWS_SAFE_PATH_WARN_LEN {
                warnings.push(format!(
                    "Projected path length >= {WINDOWS_SAFE_PATH_WARN_LEN} chars: {variant_dir}/{}",
                    rel.to_string_lossy().replace('\\', "/")
                ));
            }
            if entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
            {
                ini_count += 1;
                if let Ok(meta) = entry.metadata() {
                    if meta.len() > MAX_PARSEABLE_INI_BYTES {
                        warnings.push(format!(
                            "Oversized INI skipped for hash scan: {}/{}",
                            normalized,
                            rel.to_string_lossy().replace('\\', "/")
                        ));
                        continue;
                    }
                }
                let bytes = fs::read(entry.path())?;
                let decoded = decode_ini_source(&bytes);
                if !decoded.clean {
                    warnings.push(format!(
                        "Non-UTF-8/lossy INI detected in {}/{}; verify encoding manually.",
                        normalized,
                        rel.to_string_lossy().replace('\\', "/")
                    ));
                }
                for h in extract_hashes_from_ini(&decoded.text) {
                    variant_hashes.insert(h);
                }
            }
        }

        for h in &variant_hashes {
            hash_owners.entry(h.clone()).or_default().push(idx);
        }
        variants.push(MergeVariantPreviewDto {
            index: idx as u32,
            source_folder: normalized,
            variant_dir,
            namespace: format!("EMMM\\Merged\\{slug}\\{:02}", idx + 1),
            ini_count,
            hashes: variant_hashes.into_iter().collect(),
        });
    }

    let shared_hashes: Vec<String> = hash_owners
        .into_iter()
        .filter(|(_, owners)| owners.len() > 1)
        .map(|(hash, _)| hash)
        .collect();
    if shared_hashes.is_empty() {
        warnings.push(
            "No overlapping resource hashes detected between selected mods; confirm they target the same object."
                .to_string(),
        );
    }

    let preview_ini = render_merged_controller_ini(&slug, &validated_key, &variants);
    Ok(ModMergePreviewDto {
        output_folder: clean_output,
        cycle_key: validated_key,
        variants,
        shared_hashes,
        warnings,
        preview_ini,
    })
}

pub fn execute_mod_merge(
    mods_root: &Path,
    source_folders: &[String],
    output_name: &str,
    cycle_key: &str,
    disable_sources: bool,
) -> Result<ModMergeResultDto, AppError> {
    let canonical_mods = mods_root
        .canonicalize()
        .map_err(|err| AppError::NotFound(format!("Mods root unavailable: {err}")))?;
    let preview = preview_mod_merge(mods_root, source_folders, output_name, cycle_key)?;
    let output_path = mods_root.join(&preview.output_folder);
    if output_path.exists() {
        return Err(AppError::Validation(format!(
            "Output folder '{}' already exists",
            preview.output_folder
        )));
    }

    let mut disable_plan: Vec<(String, PathBuf, PathBuf, String)> = Vec::new();
    if disable_sources {
        for source in &preview.variants {
            let original = validate_safe_relative_with_root(
                &canonical_mods,
                mods_root,
                &source.source_folder,
            )?;
            let name = original
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| AppError::Validation("Invalid source folder name".to_string()))?;
            if crate::modules::workspace::api::domain::normalizer::is_disabled_folder(name) {
                continue;
            }
            let disabled = original
                .parent()
                .ok_or_else(|| AppError::Validation("Source folder has no parent".to_string()))?
                .join(format!("DISABLED {name}"));
            if disabled.exists() {
                return Err(AppError::Validation(format!(
                    "Cannot disable source '{name}': target '{}' already exists",
                    disabled.display()
                )));
            }
            let disabled_rel = disabled
                .strip_prefix(&canonical_mods)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| disabled.to_string_lossy().replace('\\', "/"));
            disable_plan.push((
                source.source_folder.clone(),
                original,
                disabled,
                disabled_rel,
            ));
        }
    }
    let disabled_journal: Vec<(String, String)> = disable_plan
        .iter()
        .map(|(orig_rel, _, _, dis_rel)| (orig_rel.clone(), dis_rel.clone()))
        .collect();
    let journal = MergeJournal {
        output_folder: preview.output_folder.clone(),
        disabled_sources: disabled_journal.clone(),
    };
    let journal_bytes = serde_json::to_vec_pretty(&journal)
        .map_err(|err| AppError::Internal(format!("Failed serializing merge journal: {err}")))?;

    let staging = create_staging_directory(&output_path)?;
    let merged_ns = format!("EMMM\\Merged\\{}", sanitize_slug(&preview.output_folder));
    let shared_hash_set: BTreeSet<String> = preview.shared_hashes.iter().cloned().collect();
    let variant_dirs: Vec<String> = preview
        .variants
        .iter()
        .map(|v| v.variant_dir.clone())
        .collect();
    let mut deduplicated_files = 0u32;
    let mut saved_bytes = 0u64;
    let build_res: Result<(), AppError> = (|| {
        for variant in &preview.variants {
            let src = validate_safe_relative_with_root(
                &canonical_mods,
                mods_root,
                &variant.source_folder,
            )?;
            let dst = staging.join(&variant.variant_dir);
            copy_dir_recursive_no_symlinks(&src, &dst)?;
        }
        let dedup = deduplicate_shared_assets(&staging, &variant_dirs)?;
        deduplicated_files = dedup.deduplicated_files;
        saved_bytes = dedup.saved_bytes;
        for variant in &preview.variants {
            let dst = staging.join(&variant.variant_dir);
            rewrite_variant_inis(
                &dst,
                &merged_ns,
                &variant.namespace,
                variant.index,
                &shared_hash_set,
                dedup.rewrites_by_variant.get(&variant.variant_dir),
            )?;
        }
        atomic_write(&staging.join("merged.ini"), preview.preview_ini.as_bytes())?;
        atomic_write(&staging.join(MERGE_JOURNAL_FILE), &journal_bytes)?;
        Ok(())
    })();
    if let Err(err) = build_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    if let Err(err) = fs::rename(&staging, &output_path) {
        let _ = fs::remove_dir_all(&staging);
        return Err(err.into());
    }

    let mut renamed_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
    if !disable_plan.is_empty() {
        let disable_res: Result<(), AppError> = (|| {
            for (_, original, disabled, _) in &disable_plan {
                if disabled.exists() {
                    return Err(AppError::Validation(format!(
                        "Cannot disable source: target '{}' already exists",
                        disabled.display()
                    )));
                }
                fs::rename(original, disabled)?;
                renamed_pairs.push((original.clone(), disabled.clone()));
            }
            Ok(())
        })();
        if let Err(err) = disable_res {
            for (original, disabled) in renamed_pairs.into_iter().rev() {
                let _ = fs::rename(&disabled, &original);
            }
            let _ = fs::remove_dir_all(&output_path);
            return Err(err);
        }
    }

    Ok(ModMergeResultDto {
        output_folder: preview.output_folder,
        disabled_sources: disabled_journal.into_iter().map(|(_, d)| d).collect(),
        warnings: preview.warnings,
        deduplicated_files,
        saved_bytes,
    })
}

fn validate_restore_destination(mods_root: &Path, relative: &str) -> Result<PathBuf, AppError> {
    let trimmed = relative.trim();
    let rel = Path::new(trimmed);
    if trimmed.is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::Security(format!(
            "Invalid rollback destination path in merge journal: {relative}"
        )));
    }
    let canonical_mods = mods_root
        .canonicalize()
        .map_err(|err| AppError::NotFound(format!("Mods root unavailable: {err}")))?;
    let target = canonical_mods.join(rel);
    if let Some(parent) = target.parent() {
        let verified_parent = ensure_non_symlink_within(&canonical_mods, parent)?;
        if !verified_parent.starts_with(&canonical_mods) {
            return Err(AppError::Security(format!(
                "Rollback destination escapes mods root: {relative}"
            )));
        }
    }
    Ok(target)
}

pub fn rollback_mod_merge(
    mods_root: &Path,
    merged_folder: &str,
) -> Result<ModMergeRollbackResultDto, AppError> {
    let output_path = validate_safe_relative(mods_root, merged_folder)?;
    let journal_path =
        ensure_non_symlink_within(&output_path, &output_path.join(MERGE_JOURNAL_FILE))?;
    if !journal_path.is_file() {
        return Err(AppError::NotFound(format!(
            "Merge rollback journal not found in {merged_folder}"
        )));
    }
    let journal: MergeJournal = serde_json::from_slice(&fs::read(&journal_path)?)
        .map_err(|err| AppError::Validation(format!("Invalid merge journal: {err}")))?;

    let mut restored_sources = Vec::new();
    for (original_rel, disabled_rel) in journal.disabled_sources {
        let orig_target = validate_restore_destination(mods_root, &original_rel)?;
        if let Ok(disabled_abs) = validate_safe_relative(mods_root, &disabled_rel) {
            if !orig_target.exists() {
                fs::rename(&disabled_abs, &orig_target)?;
                restored_sources.push(original_rel);
            }
        }
    }

    move_path_to_recycle_bin(&output_path)?;
    Ok(ModMergeRollbackResultDto {
        restored_sources,
        removed_merged_folder: merged_folder.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn previews_executes_and_rolls_back_non_destructive_mod_merge() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path();
        let a = mods.join("SkinA");
        let b = mods.join("SkinB");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(
            a.join("mod.ini"),
            "[TextureOverrideBody]\nhash = deadbeef\n",
        )
        .unwrap();
        fs::write(
            b.join("mod.ini"),
            "[TextureOverrideBody]\nhash = deadbeef\n",
        )
        .unwrap();

        let preview = preview_mod_merge(
            mods,
            &["SkinA".to_string(), "SkinB".to_string()],
            "MergedSkins",
            "F8",
        )
        .unwrap();
        assert_eq!(preview.shared_hashes, vec!["deadbeef".to_string()]);
        assert!(preview.preview_ini.contains("$swapvar = 0, 1"));

        let res = execute_mod_merge(
            mods,
            &["SkinA".to_string(), "SkinB".to_string()],
            "MergedSkins",
            "F8",
            true,
        )
        .unwrap();
        assert!(mods.join("MergedSkins/merged.ini").is_file());
        let v1_ini = fs::read_to_string(mods.join("MergedSkins/Variant01/mod.ini")).unwrap();
        let v2_ini = fs::read_to_string(mods.join("MergedSkins/Variant02/mod.ini")).unwrap();
        assert!(
            v1_ini.contains("namespace = EMMM\\Merged\\MergedSkins\\01"),
            "{v1_ini}"
        );
        assert!(
            v1_ini.contains("$\\EMMM\\Merged\\MergedSkins\\active = 1"),
            "{v1_ini}"
        );
        assert!(
            v2_ini.contains("namespace = EMMM\\Merged\\MergedSkins\\02"),
            "{v2_ini}"
        );
        assert!(mods.join("DISABLED SkinA").is_dir());
        assert!(mods.join("DISABLED SkinB").is_dir());
        assert_eq!(res.disabled_sources.len(), 2);
        let orig_a = fs::read_to_string(mods.join("DISABLED SkinA/mod.ini")).unwrap();
        assert!(!orig_a.contains("EMMM\\Merged"));

        let rolled = rollback_mod_merge(mods, "MergedSkins").unwrap();
        assert_eq!(rolled.restored_sources.len(), 2);
        assert!(mods.join("SkinA").is_dir());
        assert!(mods.join("SkinB").is_dir());
        assert!(!mods.join("MergedSkins").exists());
    }

    #[test]
    fn rewrites_keys_body_gates_namespaces_and_deduplicates_shared_assets() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path();
        let a = mods.join("AltA");
        let b = mods.join("AltB");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let shared_dds = vec![0x44u8; 64];
        fs::write(a.join("shared.dds"), &shared_dds).unwrap();
        fs::write(b.join("shared.dds"), &shared_dds).unwrap();
        fs::write(
            a.join("mod.ini"),
            "namespace = Custom\\A\n[TextureOverrideBody]\nhash = 11223344\nib = ResourceIB\nrun = CommandList\\Custom\\A\\Swap\n[CommandListSwap]\nps-t0 = ResourceTex\n[KeyToggle]\nkey = K\ntype = toggle\n$flag = 0,1\n[ResourceTex]\nfilename = shared.dds\n",
        )
        .unwrap();
        fs::write(
            b.join("mod.ini"),
            "namespace = Custom\\B\n[TextureOverrideBody]\nhash = 11223344\nib = ResourceIB\n[KeyToggle]\ncondition = $active == 1\nkey = K\n[ResourceTex]\nfilename = shared.dds\n",
        )
        .unwrap();

        let res = execute_mod_merge(
            mods,
            &["AltA".to_string(), "AltB".to_string()],
            "MergedCombo",
            "F8",
            false,
        )
        .unwrap();
        assert_eq!(res.deduplicated_files, 1);
        assert_eq!(res.saved_bytes, 64);

        let v1 = fs::read_to_string(mods.join("MergedCombo/Variant01/mod.ini")).unwrap();
        let v2 = fs::read_to_string(mods.join("MergedCombo/Variant02/mod.ini")).unwrap();
        assert!(
            v1.contains("namespace = EMMM\\Merged\\MergedCombo\\01\\A"),
            "{v1}"
        );
        assert!(
            v1.contains("run = CommandList\\EMMM\\Merged\\MergedCombo\\01\\A\\Swap"),
            "{v1}"
        );
        assert!(
            v1.contains("if $\\EMMM\\Merged\\MergedCombo\\swapvar == 0"),
            "{v1}"
        );
        assert!(
            v1.contains("condition = $\\EMMM\\Merged\\MergedCombo\\swapvar == 0"),
            "{v1}"
        );
        assert!(v1.contains("..\\SharedAssets\\"), "{v1}");
        assert!(
            v2.contains(
                "condition = ($\\EMMM\\Merged\\MergedCombo\\swapvar == 1) && ($active == 1)"
            ),
            "{v2}"
        );
        assert!(!mods.join("MergedCombo/Variant01/shared.dds").exists());
        assert!(!mods.join("MergedCombo/Variant02/shared.dds").exists());
    }

    #[test]
    fn rollback_rejects_traversal_original_rel_in_journal() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path().join("Mods");
        let merged = mods.join("Merged");
        let disabled = mods.join("DISABLED SkinA");
        fs::create_dir_all(&merged).unwrap();
        fs::create_dir_all(&disabled).unwrap();
        let crafted = serde_json::json!({
            "output_folder": "Merged",
            "disabled_sources": [["../escaped", "DISABLED SkinA"]]
        });
        fs::write(merged.join(MERGE_JOURNAL_FILE), crafted.to_string()).unwrap();

        assert!(rollback_mod_merge(&mods, "Merged").is_err());
        assert!(disabled.is_dir());
    }
}
