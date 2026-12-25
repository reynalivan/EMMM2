use super::types::{
    Mod3dBufferRef, Mod3dManifest, Mod3dMeshDraw, Mod3dProfileId, Mod3dTextureBinding,
    Mod3dTextureRole, Mod3dToggleOption,
};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::ini::document::{list_ini_files, read_ini_document};
use crate::shared::errors::AppError;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_BUFFER_SLICE_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const MAX_COMMAND_LIST_DEPTH: usize = 5;
const SUPPORTED_TEXTURE_EXTS: &[&str] = &["dds", "png", "jpg", "jpeg", "webp"];
const IGNORED_TEXTURE_DIR_TOKENS: &[&str] = &["/toggles/", "/res_gui/", "/buttonui/", "/ui_icons/"];

fn find_letter_or_dress_fallback_textures(
    candidates: &[Mod3dTextureBinding],
    section_name: &str,
    ib_stem: &str,
) -> Vec<Mod3dTextureBinding> {
    let raw = if !ib_stem.is_empty() {
        ib_stem.to_string()
    } else {
        normalize_part_stem(section_name)
    };
    let lower = raw.to_ascii_lowercase();
    let letters = "abcdefghijklmnopqrstuvwxyz";
    // Step backward across component letters (e.g. bodyc -> bodyb -> bodya).
    if lower.len() >= 2 {
        let last_ch = lower.chars().last().unwrap_or('\0');
        if let Some(pos) = letters.find(last_ch) {
            let prefix = &lower[..lower.len() - 1];
            for idx in (0..pos).rev() {
                let target_stem = format!("{prefix}{}", letters.as_bytes()[idx] as char);
                let matched: Vec<Mod3dTextureBinding> = candidates
                    .iter()
                    .filter(|tex| {
                        tex.role == Mod3dTextureRole::Diffuse
                            && !is_ignored_ui_texture(&tex.rel_path)
                            && normalize_part_stem(&tex.rel_path).contains(&target_stem)
                    })
                    .cloned()
                    .collect();
                if !matched.is_empty() {
                    return matched;
                }
            }
        }
    }
    // Fallback Dress* draws to matching Body* diffuse textures.
    if let Some(dress_idx) = lower.find("dress") {
        let char_prefix = &lower[..dress_idx];
        let body_key = format!("{char_prefix}body");
        let matched: Vec<Mod3dTextureBinding> = candidates
            .iter()
            .filter(|tex| {
                tex.role == Mod3dTextureRole::Diffuse
                    && !is_ignored_ui_texture(&tex.rel_path)
                    && normalize_part_stem(&tex.rel_path).contains(&body_key)
            })
            .cloned()
            .collect();
        if !matched.is_empty() {
            return matched;
        }
    }
    Vec::new()
}

fn is_ignored_ui_texture(rel_path: &str) -> bool {
    let normalized = format!("/{}", rel_path.replace('\\', "/").to_ascii_lowercase());
    IGNORED_TEXTURE_DIR_TOKENS
        .iter()
        .any(|token| normalized.contains(token))
}

fn deduce_sibling_textures(
    canonical_root: &Path,
    bound: &[Mod3dTextureBinding],
    game_type: GameType,
    seen: &mut BTreeSet<String>,
) -> Vec<Mod3dTextureBinding> {
    let mut extras = Vec::new();
    let candidates: &[(Mod3dTextureRole, &[&str])] = &[
        (Mod3dTextureRole::LightMap, &["LightMap", "lightmap"]),
        (
            if game_type == GameType::Wwmi {
                Mod3dTextureRole::NormalData
            } else {
                Mod3dTextureRole::NormalMap
            },
            &["NormalMap", "NormalData", "normalmap"],
        ),
        (
            Mod3dTextureRole::MaterialMap,
            &["MaterialMap", "materialmap"],
        ),
    ];
    for tex in bound {
        if tex.role != Mod3dTextureRole::Diffuse {
            continue;
        }
        let path = Path::new(&tex.rel_path);
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let base_stem = [
            "Diffuse",
            "diffuse",
            "Albedo",
            "albedo",
            "BaseColor",
            "basecolor",
        ]
        .iter()
        .find_map(|suffix| stem.strip_suffix(suffix));
        let Some(prefix) = base_stem else {
            continue;
        };
        let parent = path.parent().unwrap_or_else(|| Path::new(""));
        for (role, suffixes) in candidates {
            if bound.iter().any(|existing| existing.role == *role) {
                continue;
            }
            for suffix in *suffixes {
                let sibling_name = format!("{prefix}{suffix}.{ext}");
                let sibling_rel = if parent.as_os_str().is_empty() {
                    sibling_name
                } else {
                    parent
                        .join(sibling_name)
                        .to_string_lossy()
                        .replace('\\', "/")
                };
                if is_ignored_ui_texture(&sibling_rel) {
                    continue;
                }
                if let Some((abs, rel, _)) =
                    resolve_contained_file(canonical_root, canonical_root, &sibling_rel)
                {
                    let key = format!("{role:?}:{rel}");
                    if seen.insert(key) {
                        extras.push(Mod3dTextureBinding {
                            role: *role,
                            rel_path: rel,
                            abs_path: abs.to_string_lossy().to_string(),
                        });
                    }
                    break;
                }
            }
        }
    }
    extras
}

pub fn profile_for_game(game_type: GameType) -> Mod3dProfileId {
    match game_type {
        GameType::Gimi => Mod3dProfileId::GimiToon,
        GameType::Srmi => Mod3dProfileId::SrmiToon,
        GameType::Zzmi => Mod3dProfileId::ZzmiPacked,
        GameType::Wwmi => Mod3dProfileId::WwmiNormalData,
        GameType::Efmi | GameType::Himi => Mod3dProfileId::GenericUnlit,
    }
}

fn prettify_key_label(section_name: &str, var_name: &str) -> String {
    let mut trimmed = section_name.trim();
    for prefix in ["KeySwap", "KeyToggle", "Key"] {
        if let Some(rest) = trimmed
            .get(..prefix.len())
            .filter(|p| p.eq_ignore_ascii_case(prefix))
            .map(|_| &trimmed[prefix.len()..])
        {
            if !rest.is_empty() {
                trimmed = rest;
                break;
            }
        }
    }
    let candidate = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(section_name.trim()) {
        var_name.trim_start_matches('$')
    } else {
        trimmed.trim_start_matches(['_', '-'])
    };
    if candidate.is_empty() {
        var_name.to_string()
    } else {
        candidate.replace('_', " ")
    }
}

fn format_key_combo(combo: &str) -> Option<String> {
    let mut mods: Vec<&'static str> = Vec::new();
    let mut main_key: Option<String> = None;
    for tok in combo.split_whitespace() {
        let lower = tok.to_ascii_lowercase();
        if lower.starts_with("no_") {
            continue;
        }
        match lower.as_str() {
            "ctrl" => mods.push("Ctrl"),
            "shift" => mods.push("Shift"),
            "alt" => mods.push("Alt"),
            _ => {
                main_key = Some(if tok.len() == 1 {
                    tok.to_ascii_uppercase()
                } else {
                    tok.to_string()
                });
            }
        }
    }
    let key_part = main_key.unwrap_or_else(|| combo.trim().to_string());
    if key_part.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = mods.into_iter().map(str::to_string).collect();
    parts.push(key_part);
    Some(parts.join("+"))
}

fn extract_constants_and_toggles(
    sections: &[ParsedSection<'_>],
) -> (
    BTreeMap<String, f64>,
    Vec<Mod3dToggleOption>,
    BTreeSet<String>,
) {
    let mut constants: BTreeMap<String, f64> = BTreeMap::new();
    for section in sections {
        if !section.name.eq_ignore_ascii_case("Constants") {
            continue;
        }
        for line in &section.lines {
            let clean = strip_comment(line);
            let Some((lhs, rhs)) = clean.split_once('=') else {
                continue;
            };
            let Some(dollar_idx) = lhs.find('$') else {
                continue;
            };
            let var = lhs[dollar_idx..].trim().to_ascii_lowercase();
            if let Ok(val) = rhs.trim().parse::<f64>() {
                constants.insert(var, val);
            }
        }
    }

    let mut toggles: Vec<Mod3dToggleOption> = Vec::new();
    let mut toggle_vars: BTreeSet<String> = BTreeSet::new();
    let mut seen_vars: BTreeSet<String> = BTreeSet::new();

    for section in sections {
        let is_key = section
            .name
            .get(..3)
            .is_some_and(|p| p.eq_ignore_ascii_case("key"));
        if !is_key {
            continue;
        }
        let mut bound_key: Option<String> = None;
        for line in &section.lines {
            let clean = strip_comment(line);
            let Some((lhs, rhs)) = clean.split_once('=') else {
                continue;
            };
            if lhs.trim().eq_ignore_ascii_case("key") {
                if let Some(formatted) = format_key_combo(rhs.trim()) {
                    bound_key = Some(formatted);
                }
            }
        }
        for line in &section.lines {
            let clean = strip_comment(line);
            let Some((lhs, rhs)) = clean.split_once('=') else {
                continue;
            };
            let lhs_trim = lhs.trim();
            if !lhs_trim.starts_with('$') {
                continue;
            }
            let var_name = lhs_trim.to_ascii_lowercase();
            let values: Vec<f64> = rhs
                .split(',')
                .filter_map(|p| p.trim().parse::<f64>().ok())
                .collect();
            if values.is_empty() {
                continue;
            }
            toggle_vars.insert(var_name.clone());
            if seen_vars.insert(var_name.clone()) {
                let default_value = constants
                    .get(&var_name)
                    .copied()
                    .filter(|v| values.iter().any(|cand| (*cand - *v).abs() < 1e-6))
                    .unwrap_or(values[0]);
                toggles.push(Mod3dToggleOption {
                    label: prettify_key_label(&section.name, &var_name),
                    key: bound_key.clone(),
                    default_value,
                    values,
                    var_name,
                });
            }
        }
    }

    (constants, toggles, toggle_vars)
}

fn prop_value_conditioned<'a>(lines: &[&ConditionedLine<'a>], key: &str) -> Option<&'a str> {
    lines.iter().find_map(|cl| {
        let clean = strip_comment(cl.line);
        let (name, value) = clean.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then_some(value.trim().trim_matches(['"', '\'']))
    })
}

fn prop_value<'a>(lines: &[&'a str], key: &str) -> Option<&'a str> {
    lines.iter().find_map(|line| {
        let clean = strip_comment(line);
        let (name, value) = clean.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then_some(value.trim().trim_matches(['"', '\'']))
    })
}

pub(crate) fn resolve_contained_file(
    canonical_root: &Path,
    ini_dir: &Path,
    raw_filename: &str,
) -> Option<(PathBuf, String, u64)> {
    let normalized = raw_filename
        .trim()
        .replace(['\\', '/'], std::path::MAIN_SEPARATOR_STR);
    if normalized.is_empty() {
        return None;
    }
    let candidate = Path::new(&normalized);
    if candidate.is_absolute() {
        return None;
    }
    let joined = ini_dir.join(candidate);
    let metadata = std::fs::symlink_metadata(&joined).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return None;
    }
    let canonical = joined.canonicalize().ok()?;
    if !canonical.starts_with(canonical_root) {
        return None;
    }
    let rel = canonical
        .strip_prefix(canonical_root)
        .ok()?
        .to_string_lossy()
        .replace('\\', "/");
    Some((canonical, rel, metadata.len()))
}

fn strip_texture_format_tokens(filename: &str) -> String {
    const FORMAT_TOKENS: &[&str] = &[
        "bc7", "bc6h", "bc6", "bc5", "bc4", "bc3", "bc2", "bc1", "unorm", "snorm", "srgb", "uint",
        "sint", "dxt5", "dxt3", "dxt1",
    ];
    let mut cleaned = filename.to_string();
    for tok in FORMAT_TOKENS {
        cleaned = cleaned.replace(tok, "");
    }
    cleaned
}

fn infer_texture_role_from_dds_header(
    path: &Path,
    game_type: GameType,
) -> Option<Mod3dTextureRole> {
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dds"))
    {
        return None;
    }
    match super::texture_cache::probe_dds_dxgi_format(path)? {
        // BC5_UNORM / BC5_SNORM: two-channel tangent-space normal map.
        83 | 84 => Some(if game_type == GameType::Wwmi {
            Mod3dTextureRole::NormalData
        } else {
            Mod3dTextureRole::NormalMap
        }),
        // R8 / R8G8 / BC4_UNORM / BC4_SNORM: single/dual-channel mask, never diffuse.
        61 | 49 | 80 | 81 => Some(Mod3dTextureRole::MaterialMap),
        _ => None,
    }
}

fn infer_texture_role_from_name(rel_path: &str, game_type: GameType) -> Option<Mod3dTextureRole> {
    let lowered = rel_path.to_ascii_lowercase();
    let raw_filename = lowered.rsplit('/').next().unwrap_or(&lowered);
    let filename = strip_texture_format_tokens(raw_filename);
    if filename.contains("normalmap") || filename.contains("normal_map") {
        return Some(if game_type == GameType::Wwmi {
            Mod3dTextureRole::NormalData
        } else {
            Mod3dTextureRole::NormalMap
        });
    }
    if filename.contains("normaldata") || filename.contains("normal") {
        return Some(if game_type == GameType::Wwmi {
            Mod3dTextureRole::NormalData
        } else {
            Mod3dTextureRole::NormalMap
        });
    }
    if filename.contains("lightmap") || filename.contains("light_map") {
        return Some(Mod3dTextureRole::LightMap);
    }
    if filename.contains("materialmap") || filename.contains("material_map") {
        return Some(Mod3dTextureRole::MaterialMap);
    }
    if filename.contains("emission")
        || filename.contains("glowmap")
        || filename.contains("emissive")
    {
        return Some(Mod3dTextureRole::EmissionMap);
    }
    if filename.contains("opacity") || filename.contains("alphamask") {
        return Some(Mod3dTextureRole::OpacityMap);
    }
    if filename.contains("diffuse") || filename.contains("albedo") || filename.contains("basecolor")
    {
        return Some(Mod3dTextureRole::Diffuse);
    }
    if filename.contains("mask") || filename.contains("ao_") || filename.ends_with("_ao.dds") {
        return Some(Mod3dTextureRole::MaterialMap);
    }
    if filename.contains("fx_") || filename.contains("_fx.") {
        return Some(Mod3dTextureRole::EmissionMap);
    }
    None
}

fn is_supported_texture_file(rel_path: &str) -> bool {
    Path::new(rel_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            SUPPORTED_TEXTURE_EXTS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

fn parse_drawindexed(line: &str) -> Option<(Option<u32>, u32, i32, bool)> {
    let clean = strip_comment(line);
    let (key, value) = clean.split_once('=')?;
    if !key.trim().eq_ignore_ascii_case("drawindexed") {
        return None;
    }
    let val = value.trim();
    if val.eq_ignore_ascii_case("auto") {
        return Some((None, 0, 0, true));
    }
    let parts: Vec<&str> = val.split(',').map(|p| p.trim()).collect();
    if parts.is_empty() {
        return None;
    }
    let count = parts.first()?.parse::<u32>().ok()?;
    let start = parts
        .get(1)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let base = parts
        .get(2)
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0);
    Some((Some(count), start, base, false))
}

fn build_buffer_ref(
    canonical_root: &Path,
    ini_dir: &Path,
    sections: &BTreeMap<String, &ParsedSection<'_>>,
    resource_name: &str,
) -> Option<Mod3dBufferRef> {
    let res = sections.get(&resource_name.to_ascii_lowercase())?;
    let kind = prop_value(&res.lines, "type")?;
    if !kind.eq_ignore_ascii_case("buffer") {
        return None;
    }
    let filename = prop_value(&res.lines, "filename")?;
    let (_, rel_path, size_bytes) = resolve_contained_file(canonical_root, ini_dir, filename)?;
    let stride = prop_value(&res.lines, "stride").and_then(|v| v.parse::<u32>().ok());
    let format = prop_value(&res.lines, "format").map(|v| v.to_string());
    Some(Mod3dBufferRef {
        resource_name: res.name.clone(),
        rel_path,
        size_bytes,
        stride,
        format,
    })
}

fn collect_section_textures(
    canonical_root: &Path,
    ini_dir: &Path,
    sections: &BTreeMap<String, &ParsedSection<'_>>,
    override_lines: &[&str],
    game_type: GameType,
) -> Vec<Mod3dTextureBinding> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for line in override_lines {
        let clean = strip_comment(line);
        let Some((key, value)) = clean.split_once('=') else {
            continue;
        };
        let key_lower = key.trim().to_ascii_lowercase();
        if !key_lower.starts_with("ps-t") && !key_lower.contains("this") {
            continue;
        }
        let target_name = value.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
        if target_name.is_empty() || target_name == "null" {
            continue;
        }
        let Some(res) = sections.get(&target_name) else {
            continue;
        };
        let Some(filename) = prop_value(&res.lines, "filename") else {
            continue;
        };
        let Some((abs, rel, _)) = resolve_contained_file(canonical_root, ini_dir, filename) else {
            continue;
        };
        if !is_supported_texture_file(&rel) || is_ignored_ui_texture(&rel) {
            continue;
        }
        let role = infer_texture_role_from_name(&rel, game_type)
            .or_else(|| infer_texture_role_from_name(&res.name, game_type))
            .or_else(|| infer_texture_role_from_dds_header(&abs, game_type))
            .unwrap_or(Mod3dTextureRole::Diffuse);
        let dedup_key = format!("{role:?}:{rel}");
        if seen.insert(dedup_key) {
            found.push(Mod3dTextureBinding {
                role,
                rel_path: rel,
                abs_path: abs.to_string_lossy().to_string(),
            });
        }
    }
    let siblings = deduce_sibling_textures(canonical_root, &found, game_type, &mut seen);
    found.extend(siblings);
    found
}

fn is_blend_binding(section_name: &str, resource_name: &str) -> bool {
    let sec = section_name.to_ascii_lowercase();
    let res = resource_name.to_ascii_lowercase();
    if sec.contains("texcoord") || res.contains("texcoord") {
        return false;
    }
    sec.contains("blend") || res.contains("blend")
}

fn normalize_part_stem(raw: &str) -> String {
    let mut s = raw.to_ascii_lowercase();
    if let Some((base, suffix)) = s.rsplit_once('.') {
        if suffix.chars().all(|c| c.is_ascii_digit()) {
            s = base.to_string();
        }
    }
    for prefix in ["textureoverride", "resource", "commandlist"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
            break;
        }
    }
    for suffix in ["position", "texcoord", "blend", "vertexlimitraise", "ib"] {
        if let Some(rest) = s.strip_suffix(suffix) {
            if !rest.is_empty() {
                s = rest.to_string();
            }
        }
    }
    s
}

#[derive(Clone)]
struct PeerBufferBinding {
    stem: String,
    condition: Option<String>,
    buffer: Mod3dBufferRef,
}

fn conditions_compatible(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, _) | (_, None) => true,
        (Some(x), Some(y)) => x == y,
    }
}

fn stem_similarity(draw_section_stem: &str, ib_stem: &str, peer_stem: &str) -> usize {
    let mut best = 0usize;
    for target in [draw_section_stem, ib_stem] {
        if target.is_empty() || peer_stem.is_empty() {
            continue;
        }
        if target == peer_stem {
            best = best.max(1000 + peer_stem.len());
        } else if target.starts_with(peer_stem) || peer_stem.starts_with(target) {
            let shared = target.len().min(peer_stem.len());
            best = best.max(500 + shared);
        } else {
            let lcp = target
                .bytes()
                .zip(peer_stem.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            best = best.max(lcp);
        }
    }
    best
}

fn find_best_peer_buffer(
    peers: &[PeerBufferBinding],
    draw_section_stem: &str,
    ib_stem: &str,
    target_cond: Option<&str>,
) -> Option<(Mod3dBufferRef, Option<String>)> {
    if peers.is_empty() {
        return None;
    }
    let mut ranked: Vec<(bool, bool, usize, &PeerBufferBinding)> = peers
        .iter()
        .filter(|peer| conditions_compatible(target_cond, peer.condition.as_deref()))
        .map(|peer| {
            let exact_cond = target_cond.is_some() && peer.condition.as_deref() == target_cond;
            let stem_score = stem_similarity(draw_section_stem, ib_stem, &peer.stem);
            let good_prefix = stem_score >= 4;
            (exact_cond, good_prefix, stem_score, peer)
        })
        .collect();

    if ranked.is_empty() {
        return None;
    }
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });

    let best = ranked[0];
    // Allow fallback when there is only 1 distinct peer resource stem in the INI,
    // or when the stem shares at least a short prefix (>= 3 chars).
    let single_stem = peers
        .iter()
        .map(|p| p.stem.as_str())
        .collect::<BTreeSet<_>>()
        .len()
        == 1;
    if best.2 >= 3 || single_stem {
        Some((best.3.buffer.clone(), best.3.condition.clone()))
    } else {
        None
    }
}

/// Resolves a read-only 3DMigoto mesh & texture manifest for a mod folder.
/// Never decodes texture pixels or executes any script inside the mod folder.
pub fn resolve_mod_3d_manifest(
    mod_root: &Path,
    game_type: GameType,
) -> Result<Mod3dManifest, AppError> {
    let canonical_root = mod_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mod folder unavailable: {e}")))?;
    let ini_files = list_ini_files(&canonical_root)?;
    let mut warnings = Vec::new();
    let mut draws = Vec::new();
    let mut all_textures = Vec::new();
    let mut seen_textures = BTreeSet::new();
    let mut all_toggles: Vec<Mod3dToggleOption> = Vec::new();
    let mut seen_toggle_vars = BTreeSet::new();
    let mut fingerprint_hasher = blake3::Hasher::new();
    fingerprint_hasher.update(b"mod3d-fp-v2");

    for ini_path in ini_files {
        let ini_rel = ini_path
            .strip_prefix(&canonical_root)
            .unwrap_or(&ini_path)
            .to_string_lossy()
            .replace('\\', "/");
        let is_disabled_ini = ini_rel
            .split('/')
            .any(|segment| segment.to_ascii_lowercase().starts_with("disabled"));
        if is_disabled_ini {
            continue;
        }
        let doc = match read_ini_document(&ini_path) {
            Ok(doc) => doc,
            Err(err) => {
                warnings.push(format!("Skipped unreadable INI {ini_rel}: {err}"));
                continue;
            }
        };
        let sections = parse_sections(&doc.raw_lines);
        if sections.is_empty() {
            continue;
        }
        fingerprint_hasher.update(ini_rel.as_bytes());
        fingerprint_hasher.update(doc.source_hash.as_bytes());

        let ini_dir = ini_path.parent().unwrap_or(&canonical_root);
        let section_map: BTreeMap<String, &ParsedSection<'_>> = sections
            .iter()
            .map(|s| (s.name.to_ascii_lowercase(), s))
            .collect();
        let (_constants, ini_toggles, toggle_vars) = extract_constants_and_toggles(&sections);
        for toggle in ini_toggles {
            if seen_toggle_vars.insert(toggle.var_name.clone()) {
                all_toggles.push(toggle);
            }
        }

        // First pass: collect peer `vb0` (Position) and non-blend `vb1`/`vb2` (Texcoord) bindings,
        // plus fallback diffuse/lighting textures from standalone TextureOverride sections.
        let mut vb0_peers: Vec<PeerBufferBinding> = Vec::new();
        let mut tc_peers: Vec<PeerBufferBinding> = Vec::new();
        let mut ini_fallback_textures: Vec<Mod3dTextureBinding> = Vec::new();

        let expanded_by_section: Vec<(&ParsedSection<'_>, Vec<ConditionedLine<'_>>)> = sections
            .iter()
            .filter(|s| {
                s.name
                    .get(.."TextureOverride".len())
                    .is_some_and(|p| p.eq_ignore_ascii_case("TextureOverride"))
            })
            .map(|section| {
                let mut visited = BTreeSet::new();
                visited.insert(section.name.to_ascii_lowercase());
                let lines = expand_section_lines_conditioned(
                    section,
                    &section_map,
                    &mut visited,
                    0,
                    &toggle_vars,
                    None,
                );
                (section, lines)
            })
            .collect();

        for (section, expanded) in &expanded_by_section {
            let sec_stem = normalize_part_stem(&section.name);
            let raw_lines: Vec<&str> = expanded.iter().map(|cl| cl.line).collect();
            for tex in collect_section_textures(
                &canonical_root,
                ini_dir,
                &section_map,
                &raw_lines,
                game_type,
            ) {
                let key = format!("{:?}:{}", tex.role, tex.rel_path);
                if seen_textures.insert(key) {
                    all_textures.push(tex.clone());
                }
                if !ini_fallback_textures
                    .iter()
                    .any(|t| t.rel_path == tex.rel_path && t.role == tex.role)
                {
                    ini_fallback_textures.push(tex);
                }
            }

            for cl in expanded {
                let clean = strip_comment(cl.line);
                let Some((key, value)) = clean.split_once('=') else {
                    continue;
                };
                let key_trim = key.trim();
                let res_name = value.trim().trim_matches(['"', '\'']);
                if res_name.is_empty() || res_name.eq_ignore_ascii_case("null") {
                    continue;
                }
                if key_trim.eq_ignore_ascii_case("vb0") {
                    if let Some(buf) =
                        build_buffer_ref(&canonical_root, ini_dir, &section_map, res_name)
                    {
                        if buf.stride.unwrap_or(0) >= 12 {
                            vb0_peers.push(PeerBufferBinding {
                                stem: normalize_part_stem(res_name),
                                condition: cl.condition.clone(),
                                buffer: buf,
                            });
                        }
                    }
                } else if key_trim.eq_ignore_ascii_case("vb2") {
                    if let Some(buf) =
                        build_buffer_ref(&canonical_root, ini_dir, &section_map, res_name)
                    {
                        tc_peers.push(PeerBufferBinding {
                            stem: normalize_part_stem(res_name),
                            condition: cl.condition.clone(),
                            buffer: buf,
                        });
                    }
                } else if key_trim.eq_ignore_ascii_case("vb1")
                    && !is_blend_binding(&section.name, res_name)
                {
                    if let Some(buf) =
                        build_buffer_ref(&canonical_root, ini_dir, &section_map, res_name)
                    {
                        if buf.stride.unwrap_or(0) >= 4 {
                            let peer_stem = normalize_part_stem(res_name);
                            tc_peers.push(PeerBufferBinding {
                                stem: if peer_stem.is_empty() {
                                    sec_stem.clone()
                                } else {
                                    peer_stem
                                },
                                condition: cl.condition.clone(),
                                buffer: buf,
                            });
                        }
                    }
                }
            }
        }

        // Second pass: resolve every TextureOverride section binding `ib = ...` (or self-contained vb0+drawindexed).
        for (section, expanded) in &expanded_by_section {
            let sec_stem = normalize_part_stem(&section.name);
            let mut ib_branches: Vec<(Option<String>, Mod3dBufferRef)> = Vec::new();
            for cl in expanded {
                let clean = strip_comment(cl.line);
                let Some((key, value)) = clean.split_once('=') else {
                    continue;
                };
                if key.trim().eq_ignore_ascii_case("ib") {
                    let res_name = value.trim().trim_matches(['"', '\'']);
                    if let Some(ib_ref) =
                        build_buffer_ref(&canonical_root, ini_dir, &section_map, res_name)
                    {
                        ib_branches.push((cl.condition.clone(), ib_ref));
                    }
                }
            }

            if ib_branches.is_empty() {
                continue;
            }

            for (ib_cond, ib_ref) in ib_branches {
                let ib_stem = normalize_part_stem(&ib_ref.resource_name);
                let matching_lines: Vec<&ConditionedLine<'_>> = expanded
                    .iter()
                    .filter(|cl| conditions_compatible(ib_cond.as_deref(), cl.condition.as_deref()))
                    .collect();

                type DrawSpecTuple = (Option<String>, Option<u32>, u32, i32, bool);
                let draw_specs: Vec<DrawSpecTuple> = matching_lines
                    .iter()
                    .filter_map(|cl| {
                        let (count, start, base, auto) = parse_drawindexed(cl.line)?;
                        Some((
                            combine_conditions(ib_cond.as_deref(), cl.condition.as_deref()),
                            count,
                            start,
                            base,
                            auto,
                        ))
                    })
                    .collect();

                let effective_draws = if draw_specs.is_empty() {
                    vec![(ib_cond.clone(), None, 0, 0, true)]
                } else {
                    draw_specs
                };

                for (draw_idx, (draw_cond, index_count, start_index, base_vertex, is_auto_draw)) in
                    effective_draws.into_iter().enumerate()
                {
                    let cond_lines: Vec<&ConditionedLine<'_>> = expanded
                        .iter()
                        .filter(|cl| {
                            conditions_compatible(draw_cond.as_deref(), cl.condition.as_deref())
                        })
                        .collect();

                    let local_vb0 = prop_value_conditioned(&cond_lines, "vb0").and_then(|name| {
                        build_buffer_ref(&canonical_root, ini_dir, &section_map, name)
                    });
                    let (vertex_buffer, vb_cond) = if let Some(vb) = local_vb0 {
                        (Some(vb), None)
                    } else if let Some((vb, c)) =
                        find_best_peer_buffer(&vb0_peers, &sec_stem, &ib_stem, draw_cond.as_deref())
                    {
                        (Some(vb), c)
                    } else {
                        (None, None)
                    };

                    let local_blend = prop_value_conditioned(&cond_lines, "vb1")
                        .filter(|name| is_blend_binding(&section.name, name))
                        .and_then(|name| {
                            build_buffer_ref(&canonical_root, ini_dir, &section_map, name)
                        });

                    let local_tc = prop_value_conditioned(&cond_lines, "vb2")
                        .and_then(|name| {
                            build_buffer_ref(&canonical_root, ini_dir, &section_map, name)
                        })
                        .or_else(|| {
                            prop_value_conditioned(&cond_lines, "vb1")
                                .filter(|name| !is_blend_binding(&section.name, name))
                                .and_then(|name| {
                                    build_buffer_ref(&canonical_root, ini_dir, &section_map, name)
                                })
                        });
                    let texcoord_buffer = local_tc.or_else(|| {
                        find_best_peer_buffer(&tc_peers, &sec_stem, &ib_stem, draw_cond.as_deref())
                            .map(|(buf, _)| buf)
                    });

                    let raw_draw_lines: Vec<&str> = cond_lines.iter().map(|cl| cl.line).collect();
                    let mut draw_textures = collect_section_textures(
                        &canonical_root,
                        ini_dir,
                        &section_map,
                        &raw_draw_lines,
                        game_type,
                    );
                    if draw_textures.is_empty() && !ini_fallback_textures.is_empty() {
                        draw_textures = ini_fallback_textures
                            .iter()
                            .filter(|tex| {
                                let t_stem = normalize_part_stem(&tex.rel_path);
                                t_stem.contains(&ib_stem) || t_stem.contains(&sec_stem)
                            })
                            .cloned()
                            .collect();
                    }
                    if draw_textures.is_empty() && !ini_fallback_textures.is_empty() {
                        draw_textures = find_letter_or_dress_fallback_textures(
                            &ini_fallback_textures,
                            &section.name,
                            &ib_stem,
                        );
                    }
                    for tex in &draw_textures {
                        let key = format!("{:?}:{}", tex.role, tex.rel_path);
                        if seen_textures.insert(key) {
                            all_textures.push(tex.clone());
                        }
                    }

                    let combined_condition =
                        combine_conditions(draw_cond.as_deref(), vb_cond.as_deref());
                    let branch_suffix = combined_condition
                        .as_deref()
                        .map(|c| format!("::{c}"))
                        .unwrap_or_default();

                    draws.push(Mod3dMeshDraw {
                        id: format!("{ini_rel}::{}::{draw_idx}{branch_suffix}", section.name),
                        ini_rel_path: ini_rel.clone(),
                        section_name: section.name.clone(),
                        vertex_buffer,
                        texcoord_buffer,
                        blend_buffer: local_blend,
                        index_buffer: Some(ib_ref.clone()),
                        index_count,
                        start_index,
                        base_vertex,
                        is_auto_draw,
                        textures: draw_textures,
                        condition: combined_condition,
                    });
                }
            }
        }
    }

    // Include referenced texture/buffer size+mtime so Mods Studio edits
    // (DDS glossy/body-shape `.buf` mutations) invalidate cached 3D snapshots.
    let mut asset_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for tex in &all_textures {
        asset_paths.insert(PathBuf::from(&tex.abs_path));
    }
    for draw in &draws {
        if let Some(vb) = &draw.vertex_buffer {
            asset_paths.insert(canonical_root.join(&vb.rel_path));
            fingerprint_hasher.update(vb.rel_path.as_bytes());
            fingerprint_hasher.update(&vb.size_bytes.to_le_bytes());
        }
        if let Some(tc) = &draw.texcoord_buffer {
            asset_paths.insert(canonical_root.join(&tc.rel_path));
            fingerprint_hasher.update(tc.rel_path.as_bytes());
            fingerprint_hasher.update(&tc.size_bytes.to_le_bytes());
        }
        if let Some(ib) = &draw.index_buffer {
            asset_paths.insert(canonical_root.join(&ib.rel_path));
            fingerprint_hasher.update(ib.rel_path.as_bytes());
            fingerprint_hasher.update(&ib.size_bytes.to_le_bytes());
        }
        for tex in &draw.textures {
            asset_paths.insert(PathBuf::from(&tex.abs_path));
        }
    }
    for abs_path in asset_paths {
        fingerprint_hasher.update(abs_path.to_string_lossy().as_bytes());
        if let Ok(meta) = std::fs::metadata(&abs_path) {
            fingerprint_hasher.update(&meta.len().to_le_bytes());
            if let Ok(modified) = meta.modified() {
                if let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) {
                    fingerprint_hasher.update(&duration.as_nanos().to_le_bytes());
                }
            }
        }
    }

    let has_emission_map = all_textures
        .iter()
        .any(|t| t.role == Mod3dTextureRole::EmissionMap);

    let profile_id = profile_for_game(game_type);
    let (up_axis, reconstruct_normal_z) = match game_type {
        GameType::Zzmi | GameType::Wwmi | GameType::Efmi => ("z".to_string(), true),
        GameType::Gimi | GameType::Srmi | GameType::Himi => ("y".to_string(), false),
    };

    Ok(Mod3dManifest {
        folder_path: canonical_root.to_string_lossy().to_string(),
        profile_id,
        fingerprint: fingerprint_hasher.finalize().to_hex().to_string(),
        draws,
        textures: all_textures,
        has_emission_map,
        warnings,
        up_axis,
        reconstruct_normal_z,
        toggles: all_toggles,
        fallback_face_fbx: None,
    })
}

/// Safely reads a bounded byte buffer strictly inside `mod_root` (rejecting symlinks & escapes).
pub fn read_mod_3d_buffer_bytes(mod_root: &Path, rel_path: &str) -> Result<Vec<u8>, AppError> {
    let canonical_root = mod_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mod folder unavailable: {e}")))?;
    let (canonical_file, _, size_bytes) =
        resolve_contained_file(&canonical_root, &canonical_root, rel_path).ok_or_else(|| {
            AppError::Validation("Buffer path is invalid, linked, or escapes mod folder".into())
        })?;
    if size_bytes > MAX_BUFFER_SLICE_BYTES {
        return Err(AppError::Validation(format!(
            "Buffer exceeds {} MB limit",
            MAX_BUFFER_SLICE_BYTES / (1024 * 1024)
        )));
    }
    let file = std::fs::File::open(canonical_file)?;
    let mut bytes = Vec::with_capacity(size_bytes as usize);
    file.take(MAX_BUFFER_SLICE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BUFFER_SLICE_BYTES {
        return Err(AppError::Validation(
            "Buffer exceeds maximum allowed size".into(),
        ));
    }
    Ok(bytes)
}

mod ini_conditions;
use ini_conditions::{
    combine_conditions, expand_section_lines_conditioned, parse_sections, strip_comment,
    ConditionedLine, ParsedSection,
};

#[cfg(test)]
mod tests;
