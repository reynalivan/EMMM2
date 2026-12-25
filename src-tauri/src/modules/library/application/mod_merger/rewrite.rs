//! Non-destructive variant INI rewriting (`namespace` isolation, `$swapvar` / `$active`
//! gating) and optional BLAKE3 shared binary asset deduplication for merged mods.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::modules::library::application::ini::document::{
    decode_ini_source, MAX_PARSEABLE_INI_BYTES,
};
use crate::modules::library::application::ini::syntax::{
    extract_section_header, strip_3dmigoto_comment,
};
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;

const SHARED_ASSETS_DIR: &str = "SharedAssets";
const DEDUP_IMAGE_EXTS: &[&str] = &["dds", "buf", "ib", "vb", "png", "jpg", "jpeg", "tga", "bmp"];
const HASH_BUFFER_BYTES: usize = 64 * 1024;

fn stream_blake3_file(path: &Path, buf: &mut [u8]) -> Result<(u64, String), AppError> {
    let mut file = fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut total = 0_u64;
    loop {
        let read = file.read(buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        total = total.saturating_add(read as u64);
    }
    Ok((total, hasher.finalize().to_hex().to_string()))
}

#[derive(Debug, Default)]
pub(super) struct DedupSummary {
    /// Maps `variant_dir_name` -> `(lowercased variant-relative POSIX path -> canonical SharedAssets path)`.
    pub(super) rewrites_by_variant: BTreeMap<String, BTreeMap<String, PathBuf>>,
    pub(super) deduplicated_files: u32,
    pub(super) saved_bytes: u64,
}

fn normalized_rel_key(root_canon: &Path, abs_or_rel: &Path) -> Option<String> {
    let rel = abs_or_rel.strip_prefix(root_canon).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                parts.pop()?;
            }
            std::path::Component::Normal(seg) => {
                parts.push(seg.to_string_lossy().to_ascii_lowercase());
            }
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn is_disabled_rel(rel: &Path) -> bool {
    rel.components().any(|c| {
        let name = c.as_os_str().to_string_lossy();
        name.starts_with('.') || is_disabled_folder(&name)
    })
}

fn is_active_ini_file(rel: &Path) -> bool {
    if is_disabled_rel(rel) {
        return false;
    }
    let Some(name) = rel.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !name.eq_ignore_ascii_case("desktop.ini")
        && rel
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
}

fn is_dedup_candidate_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    DEDUP_IMAGE_EXTS.contains(&lower.as_str())
        || lower
            .strip_prefix("vb")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn normalize_ns_slashes(raw: &str) -> String {
    raw.trim().replace('/', "\\").trim_matches('\\').to_string()
}

fn sanitize_ns_segment(input: &str) -> String {
    let out: String = input
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "mod".to_string()
    } else {
        trimmed.chars().take(36).collect()
    }
}

fn sanitize_asset_name(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "asset.bin".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn relative_windows_path(from_dir: &Path, target: &Path) -> Option<String> {
    let from_parts: Vec<_> = from_dir.components().collect();
    let target_parts: Vec<_> = target.components().collect();
    let mut common = 0usize;
    while common < from_parts.len()
        && common < target_parts.len()
        && from_parts[common] == target_parts[common]
    {
        common += 1;
    }
    let mut rel_parts = Vec::new();
    for _ in common..from_parts.len() {
        rel_parts.push("..".to_string());
    }
    for comp in &target_parts[common..] {
        rel_parts.push(comp.as_os_str().to_string_lossy().into_owned());
    }
    (!rel_parts.is_empty()).then(|| rel_parts.join("\\"))
}

fn collect_active_inis(variant_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in WalkDir::new(variant_dir)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(variant_dir) else {
            continue;
        };
        if is_active_ini_file(rel) {
            out.push(entry.path().to_path_buf());
        }
    }
    out.sort();
    out
}

fn extract_declared_ns(content: &str) -> Option<String> {
    for line in content.lines() {
        if extract_section_header(line).is_some() {
            break;
        }
        let code = strip_3dmigoto_comment(line);
        if let Some((k, v)) = code.split_once('=') {
            if k.trim().eq_ignore_ascii_case("namespace") {
                let ns = normalize_ns_slashes(v);
                if !ns.is_empty() {
                    return Some(ns);
                }
            }
        }
    }
    None
}

fn replace_namespace_tokens(line: &str, ns_map: &[(String, String)]) -> String {
    let mut out = line.to_string();
    for (old_ns, new_ns) in ns_map {
        let needles = [format!("\\{old_ns}\\"), format!("/{old_ns}/")];
        for needle in &needles {
            let lower_needle = needle.to_ascii_lowercase();
            let mut rebuilt = String::with_capacity(out.len());
            let mut cursor = 0usize;
            while cursor < out.len() {
                let lower_rest = out[cursor..].to_ascii_lowercase();
                if let Some(pos) = lower_rest.find(&lower_needle) {
                    let abs = cursor + pos;
                    rebuilt.push_str(&out[cursor..abs]);
                    rebuilt.push('\\');
                    rebuilt.push_str(new_ns);
                    rebuilt.push('\\');
                    cursor = abs + needle.len();
                } else {
                    rebuilt.push_str(&out[cursor..]);
                    break;
                }
            }
            out = rebuilt;
        }
    }
    out
}

fn parse_filename_ref(line: &str) -> Option<(&str, String)> {
    let code = strip_3dmigoto_comment(line);
    let (lhs, rhs) = code.split_once('=')?;
    if !lhs.trim().eq_ignore_ascii_case("filename") {
        return None;
    }
    let val = rhs.trim().trim_matches(['"', '\'']).trim();
    (!val.is_empty()).then(|| (rhs.trim(), val.replace('\\', "/")))
}

/// Deduplicates binary asset files referenced via `filename =` across >=2 staged
/// variant directories into `<staging_root>/SharedAssets/`.
pub(super) fn deduplicate_shared_assets(
    staging_root: &Path,
    variant_dirs: &[String],
) -> Result<DedupSummary, AppError> {
    let mut referenced_by_variant: BTreeMap<String, BTreeSet<PathBuf>> = BTreeMap::new();
    let mut variant_roots_canon: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut owners_by_hash: BTreeMap<String, Vec<(String, PathBuf, u64)>> = BTreeMap::new();
    let mut canon_cache: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();

    for variant_dir_name in variant_dirs {
        let variant_root = staging_root.join(variant_dir_name);
        let Ok(root_canon) = variant_root.canonicalize() else {
            continue;
        };
        let mut refs = BTreeSet::new();
        let mut skip_variant = false;
        for ini_path in collect_active_inis(&variant_root) {
            let Ok(meta) = fs::metadata(&ini_path) else {
                skip_variant = true;
                break;
            };
            if meta.len() > MAX_PARSEABLE_INI_BYTES {
                skip_variant = true;
                break;
            }
            let Ok(bytes) = fs::read(&ini_path) else {
                skip_variant = true;
                break;
            };
            let decoded = decode_ini_source(&bytes);
            let Some(ini_parent) = ini_path.parent() else {
                continue;
            };
            for line in decoded.text.lines() {
                if let Some((_, rel_str)) = parse_filename_ref(line) {
                    let candidate = ini_parent.join(rel_str);
                    if candidate.is_file() && is_dedup_candidate_ext(&candidate) {
                        let canon_opt = canon_cache
                            .entry(candidate.clone())
                            .or_insert_with(|| candidate.canonicalize().ok())
                            .clone();
                        if let Some(canon) = canon_opt {
                            if canon.starts_with(&root_canon) {
                                refs.insert(canon);
                            }
                        }
                    }
                }
            }
        }
        if skip_variant {
            log::warn!(
                "Skipping asset deduplication for variant '{variant_dir_name}': oversized or unreadable INI detected"
            );
            continue;
        }
        variant_roots_canon.insert(variant_dir_name.clone(), root_canon);
        referenced_by_variant.insert(variant_dir_name.clone(), refs);
    }

    let mut hash_buf = vec![0_u8; HASH_BUFFER_BYTES];
    for (variant_dir_name, refs) in &referenced_by_variant {
        for abs_path in refs {
            let Ok((size, hash)) = stream_blake3_file(abs_path, &mut hash_buf) else {
                continue;
            };
            if size == 0 {
                continue;
            }
            owners_by_hash.entry(hash).or_default().push((
                variant_dir_name.clone(),
                abs_path.clone(),
                size,
            ));
        }
    }

    let shared_dir = staging_root.join(SHARED_ASSETS_DIR);
    let mut summary = DedupSummary::default();

    for (hash, entries) in owners_by_hash {
        let unique_variants: BTreeSet<&str> = entries.iter().map(|(v, _, _)| v.as_str()).collect();
        if unique_variants.len() < 2 {
            continue;
        }
        fs::create_dir_all(&shared_dir)?;
        let (_, first_path, file_size) = &entries[0];
        let orig_name = first_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("asset.bin");
        let shared_name = format!("{}_{}", &hash[..16], sanitize_asset_name(orig_name));
        let shared_path = shared_dir.join(&shared_name);
        if !shared_path.exists() {
            fs::copy(first_path, &shared_path)?;
        }
        let shared_canon = shared_path
            .canonicalize()
            .unwrap_or_else(|_| shared_path.clone());

        let mut removed_for_hash = 0u64;
        for (variant_dir_name, abs_path, _) in &entries {
            let fallback_root = staging_root.join(variant_dir_name);
            let variant_root_canon = variant_roots_canon
                .get(variant_dir_name)
                .map(PathBuf::as_path)
                .unwrap_or(fallback_root.as_path());
            if let Some(rel_key) = normalized_rel_key(variant_root_canon, abs_path) {
                summary
                    .rewrites_by_variant
                    .entry(variant_dir_name.clone())
                    .or_default()
                    .insert(rel_key, shared_canon.clone());
            }
            if abs_path.is_file() {
                fs::remove_file(abs_path)?;
                removed_for_hash += 1;
            }
        }
        if removed_for_hash > 1 {
            let saved_copies = removed_for_hash - 1;
            summary.deduplicated_files += saved_copies as u32;
            summary.saved_bytes = summary
                .saved_bytes
                .saturating_add(file_size.saturating_mul(saved_copies));
        }
    }

    Ok(summary)
}

fn is_static_override_directive(code: &str) -> bool {
    let Some((lhs, _)) = code.split_once('=') else {
        return false;
    };
    let key = lhs.trim().to_ascii_lowercase();
    matches!(
        key.as_str(),
        "hash"
            | "filter_index"
            | "allow_duplicate_hash"
            | "override_byte_stride"
            | "override_vertex_count"
            | "uav_byte_stride"
            | "handling"
    ) || key.starts_with("match_")
}

fn extract_section_hash(lines: &[String]) -> Option<String> {
    for line in lines {
        let code = strip_3dmigoto_comment(line);
        if let Some((lhs, rhs)) = code.split_once('=') {
            if lhs.trim().eq_ignore_ascii_case("hash") {
                let raw = rhs.trim().trim_start_matches("0x").trim_start_matches("0X");
                if raw.len() == 8 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Some(raw.to_ascii_lowercase());
                }
            }
        }
    }
    None
}

fn is_gated_body_section(lower_name: &str) -> bool {
    lower_name.starts_with("textureoverride")
        || lower_name.starts_with("shaderoverride")
        || lower_name.starts_with("commandlist")
        || lower_name == "present"
}

fn rewrite_key_section(lines: &[String], gate_expr: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len() + 1);
    let mut saw_condition = false;
    for line in lines {
        let code = strip_3dmigoto_comment(line);
        if let Some((lhs, rhs)) = code.split_once('=') {
            if lhs.trim().eq_ignore_ascii_case("condition") {
                saw_condition = true;
                let existing = rhs.trim();
                if existing.is_empty() {
                    out.push(format!("condition = {gate_expr}"));
                } else {
                    out.push(format!("condition = ({gate_expr}) && ({existing})"));
                }
                continue;
            }
        }
        out.push(line.clone());
    }
    if !saw_condition {
        out.insert(0, format!("condition = {gate_expr}"));
    }
    out
}

fn rewrite_gated_body_section(
    lower_name: &str,
    lines: &[String],
    gate_expr: &str,
    active_var: &str,
    shared_hashes: &BTreeSet<String>,
) -> Vec<String> {
    let mut static_lines = Vec::new();
    let mut body_lines = Vec::new();
    let mut has_executable = false;

    for line in lines {
        let code = strip_3dmigoto_comment(line);
        if is_static_override_directive(code) {
            static_lines.push(line.clone());
        } else {
            if !code.is_empty() {
                has_executable = true;
            }
            body_lines.push(line.clone());
        }
    }

    let should_signal_active = lower_name.starts_with("textureoverride")
        && extract_section_hash(lines)
            .is_some_and(|h| shared_hashes.is_empty() || shared_hashes.contains(&h));

    let mut out = static_lines;
    if should_signal_active {
        out.push(format!("{active_var} = 1"));
    }
    if has_executable {
        out.push(format!("if {gate_expr}"));
        for line in body_lines {
            if line.trim().is_empty() {
                out.push(line);
            } else {
                out.push(format!("  {line}"));
            }
        }
        out.push("endif".to_string());
    } else {
        out.extend(body_lines);
    }
    out
}

/// Rewrites every active `.ini` inside one staged variant directory to isolate its
/// namespace and gate overrides/keys behind `$\\<merged_ns>\\swapvar == <variant_index>`.
pub(super) fn rewrite_variant_inis(
    variant_dir: &Path,
    merged_ns: &str,
    variant_ns_base: &str,
    variant_index: u32,
    shared_hashes: &BTreeSet<String>,
    asset_rewrites: Option<&BTreeMap<String, PathBuf>>,
) -> Result<(), AppError> {
    let variant_root_canon = variant_dir
        .canonicalize()
        .unwrap_or_else(|_| variant_dir.to_path_buf());
    let ini_paths = collect_active_inis(variant_dir);
    let mut old_to_new_ns: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut assigned_ns_per_file: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut decoded_files: Vec<(PathBuf, String)> = Vec::new();

    for ini_path in &ini_paths {
        let meta = fs::metadata(ini_path)?;
        if meta.len() > MAX_PARSEABLE_INI_BYTES {
            continue;
        }
        let bytes = fs::read(ini_path)?;
        let decoded = decode_ini_source(&bytes);
        if let Some(old_ns) = extract_declared_ns(&decoded.text) {
            let key = old_ns.to_ascii_lowercase();
            let entry = old_to_new_ns.entry(key).or_insert_with(|| {
                let tail = old_ns
                    .rsplit(['\\', '/'])
                    .next()
                    .map(sanitize_ns_segment)
                    .unwrap_or_else(|| "mod".to_string());
                (old_ns.clone(), format!("{variant_ns_base}\\{tail}"))
            });
            assigned_ns_per_file.insert(ini_path.clone(), entry.1.clone());
        } else {
            assigned_ns_per_file.insert(ini_path.clone(), variant_ns_base.to_string());
        }
        decoded_files.push((ini_path.clone(), decoded.text));
    }

    let mut ns_replacements: Vec<(String, String)> = old_to_new_ns.into_values().collect();
    ns_replacements.sort_by_key(|item| std::cmp::Reverse(item.0.len()));

    let gate_expr = format!("$\\{merged_ns}\\swapvar == {variant_index}");
    let active_var = format!("$\\{merged_ns}\\active");
    let mut parent_canon_cache: HashMap<PathBuf, PathBuf> = HashMap::new();

    for (ini_path, content) in decoded_files {
        let target_ns = assigned_ns_per_file
            .get(&ini_path)
            .cloned()
            .unwrap_or_else(|| variant_ns_base.to_string());
        let line_ending = if content.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let ini_parent = ini_path.parent().unwrap_or(variant_dir);
        let ini_parent_canon = parent_canon_cache
            .entry(ini_parent.to_path_buf())
            .or_insert_with(|| {
                ini_parent
                    .canonicalize()
                    .unwrap_or_else(|_| ini_parent.to_path_buf())
            })
            .clone();

        let mut header_lines = Vec::new();
        let mut saw_first_section = false;
        let mut wrote_namespace = false;
        let mut sections: Vec<(String, String, Vec<String>)> = Vec::new();
        let mut current: Option<(String, String, Vec<String>)> = None;

        for raw in content.split('\n') {
            let mut line = raw.strip_suffix('\r').unwrap_or(raw).to_string();
            line = replace_namespace_tokens(&line, &ns_replacements);
            if let Some(rewrites) = asset_rewrites {
                if let Some((raw_rhs, rel_str)) = parse_filename_ref(&line) {
                    let candidate = ini_parent_canon.join(&rel_str);
                    if let Some(rel_key) = normalized_rel_key(&variant_root_canon, &candidate) {
                        if let Some(shared_target) = rewrites.get(&rel_key) {
                            if let Some(new_rel) =
                                relative_windows_path(&ini_parent_canon, shared_target)
                            {
                                line = line.replacen(raw_rhs, &new_rel, 1);
                            }
                        }
                    }
                }
            }

            if let Some(section_name) = extract_section_header(&line) {
                let section_lower = section_name.to_ascii_lowercase();
                saw_first_section = true;
                if let Some(prev) = current.take() {
                    sections.push(prev);
                }
                current = Some((line, section_lower, Vec::new()));
                continue;
            }

            if !saw_first_section {
                let code = strip_3dmigoto_comment(&line);
                if let Some((lhs, _)) = code.split_once('=') {
                    if lhs.trim().eq_ignore_ascii_case("namespace") {
                        header_lines.push(format!("namespace = {target_ns}"));
                        wrote_namespace = true;
                        continue;
                    }
                }
                header_lines.push(line);
            } else if let Some((_, _, ref mut body)) = current {
                body.push(line);
            }
        }
        if let Some(prev) = current.take() {
            sections.push(prev);
        }

        let mut out_lines = Vec::new();
        if !wrote_namespace {
            out_lines.push(format!("namespace = {target_ns}"));
        }
        out_lines.extend(header_lines);

        for (header_raw, lower_name, body) in sections {
            out_lines.push(header_raw);
            if lower_name.starts_with("key") {
                out_lines.extend(rewrite_key_section(&body, &gate_expr));
            } else if is_gated_body_section(&lower_name) {
                out_lines.extend(rewrite_gated_body_section(
                    &lower_name,
                    &body,
                    &gate_expr,
                    &active_var,
                    shared_hashes,
                ));
            } else {
                out_lines.extend(body);
            }
        }

        let mut rendered = out_lines.join(line_ending);
        if content.ends_with('\n') && !rendered.ends_with('\n') {
            rendered.push_str(line_ending);
        }
        atomic_write(&ini_path, rendered.as_bytes())?;
    }

    Ok(())
}
