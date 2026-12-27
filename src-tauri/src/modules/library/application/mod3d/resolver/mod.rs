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
    // Prefer dedicated Hair/Bangs/Head diffuse for `*Bangs*` / `*Hair*` / `*Head*` sections
    // before ever falling back to `*Body*` (fixes Linnea `TextureOverrideLinneaBangsA`).
    for part_tok in ["bangs", "hair", "head"] {
        if lower.contains(part_tok) {
            let matched: Vec<Mod3dTextureBinding> = candidates
                .iter()
                .filter(|tex| {
                    tex.role == Mod3dTextureRole::Diffuse
                        && !is_ignored_ui_texture(&tex.rel_path)
                        && tex.rel_path.to_ascii_lowercase().contains(part_tok)
                        && !tex.rel_path.to_ascii_lowercase().contains("face")
                })
                .cloned()
                .collect();
            if !matched.is_empty() {
                return matched;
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
            // Skip single-value reset keys (e.g. `[KeyResetToggle]` `VK_Backspace` setting every
            // variable to `0`) so real `[Constants]` defaults & multi-value toggles are preserved.
            if values.len() < 2 {
                continue;
            }
            toggle_vars.insert(var_name.clone());
            if seen_vars.insert(var_name.clone()) {
                let mut dedup_values = values;
                let default_value = if let Some(&const_val) = constants.get(&var_name) {
                    if !dedup_values
                        .iter()
                        .any(|cand| (*cand - const_val).abs() < 1e-6)
                    {
                        dedup_values.insert(0, const_val);
                    }
                    const_val
                } else {
                    dedup_values[0]
                };
                toggles.push(Mod3dToggleOption {
                    label: prettify_key_label(&section.name, &var_name),
                    key: bound_key.clone(),
                    default_value,
                    values: dedup_values,
                    var_name,
                });
            }
        }
    }

    // Also expose non-zero `[Constants]` default variables ONLY when referenced in an `if`/`elif`
    // condition inside the same INI (e.g. `$body = 1`, `$hair = 1` on multi-part toggle mods whose
    // keys live in external preset/UI files) so default draws stay visible without polluting toggles.
    let mut cond_referenced_vars: BTreeSet<String> = BTreeSet::new();
    for section in sections {
        for line in &section.lines {
            let clean = strip_comment(line).trim();
            let low = clean.to_ascii_lowercase();
            if !(low.starts_with("if") || low.starts_with("elif") || low.starts_with("else if")) {
                continue;
            }
            let mut rest = low.as_str();
            while let Some(idx) = rest.find('$') {
                let after = &rest[idx + 1..];
                let ident: String = after
                    .chars()
                    .take_while(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '\\' | '-')
                    })
                    .collect();
                if !ident.is_empty() {
                    cond_referenced_vars.insert(format!("${ident}"));
                }
                rest = &after[ident.len()..];
            }
        }
    }
    for (var_name, &default_value) in &constants {
        if default_value.abs() > 1e-6
            && cond_referenced_vars.contains(var_name)
            && seen_vars.insert(var_name.clone())
        {
            toggle_vars.insert(var_name.clone());
            toggles.push(Mod3dToggleOption {
                label: prettify_key_label("", var_name),
                key: None,
                default_value,
                values: vec![0.0, default_value],
                var_name: var_name.clone(),
            });
        }
    }

    (constants, toggles, toggle_vars)
}

fn prop_value_conditioned<'a>(lines: &[&ConditionedLine<'a>], key: &str) -> Option<&'a str> {
    // Use the LAST preceding assignment in sequential 3DMigoto draw order so mid-section
    // `vb0`/`vb1`/`vb2` rebinds (`ZZMI Miyabi` LegsA -> BodyA) take effect cleanly.
    lines.iter().rev().find_map(|cl| {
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
    let mut joined = ini_dir.join(candidate);
    if !joined.exists() {
        // Fallback for merged-pack base variants prefixed with `DISABLED ` on disk
        // (parity with `mod_profile::ini_ast::resolve_contained_rel`).
        let mut cursor = ini_dir.to_path_buf();
        let mut matched = true;
        for comp in candidate.components() {
            let std::path::Component::Normal(seg) = comp else {
                cursor.push(comp);
                continue;
            };
            let direct = cursor.join(seg);
            if direct.exists() {
                cursor = direct;
            } else {
                let disabled = cursor.join(format!("DISABLED {}", seg.to_string_lossy()));
                if disabled.exists() {
                    cursor = disabled;
                } else {
                    matched = false;
                    break;
                }
            }
        }
        if matched && cursor.exists() {
            joined = cursor;
        }
    }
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
    // Split on separators so format tokens are ONLY stripped as standalone tokens
    // (never eating `"snorm"` out of `"dressnormalmap"` -> `"dresalmap"`!).
    let mut out = String::with_capacity(filename.len());
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut String| {
        if !cur.is_empty() {
            if !FORMAT_TOKENS.contains(&cur.as_str()) {
                out.push_str(cur);
            }
            cur.clear();
        }
    };
    for ch in filename.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch);
        } else {
            flush(&mut cur, &mut out);
            out.push(ch);
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn map_profile_role_to_mod3d(
    role: crate::modules::library::application::mod_profile::TextureSemanticRole,
    game_type: GameType,
) -> Option<Mod3dTextureRole> {
    use crate::modules::library::application::mod_profile::TextureSemanticRole;
    match role {
        TextureSemanticRole::BodyDiffuse
        | TextureSemanticRole::HairDiffuse
        | TextureSemanticRole::FaceDiffuse
        | TextureSemanticRole::EyeOrFeatureMap => Some(Mod3dTextureRole::Diffuse),
        TextureSemanticRole::NormalMap => Some(if game_type == GameType::Wwmi {
            Mod3dTextureRole::NormalData
        } else {
            Mod3dTextureRole::NormalMap
        }),
        TextureSemanticRole::LightMap => Some(Mod3dTextureRole::LightMap),
        TextureSemanticRole::MaterialMap
        | TextureSemanticRole::MetalMap
        | TextureSemanticRole::StockingMap
        | TextureSemanticRole::PointOrRampMap
        | TextureSemanticRole::ShadowRamp => Some(Mod3dTextureRole::MaterialMap),
        TextureSemanticRole::TransparencyMask => Some(Mod3dTextureRole::OpacityMap),
        TextureSemanticRole::EmissionOrFx => Some(Mod3dTextureRole::EmissionMap),
        TextureSemanticRole::UiOrPreview | TextureSemanticRole::Unknown => None,
    }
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
        // BC5_UNORM / BC5_SNORM (including legacy BC5U/ATI2): two-channel tangent-space normal map.
        83 | 84 => Some(if game_type == GameType::Wwmi {
            Mod3dTextureRole::NormalData
        } else {
            Mod3dTextureRole::NormalMap
        }),
        // R8 / R8G8 / BC4_UNORM / BC4_SNORM: single/dual-channel mask, never diffuse.
        61 | 49 | 80 | 81 => Some(Mod3dTextureRole::MaterialMap),
        // EFMI (Unity HDRP/Endfield): Albedo/Diffuse textures are sRGB (BC7/BC3/BC1/RGBA8 SRGB),
        // whereas Normal, ORM/Mask, and Emissive maps are linear UNORM (98/77/71/28).
        99 | 29 | 72 | 78 if game_type == GameType::Efmi => Some(Mod3dTextureRole::Diffuse),
        98 | 28 | 71 | 77 if game_type == GameType::Efmi => Some(Mod3dTextureRole::MaterialMap),
        _ => None,
    }
}

fn infer_texture_role_from_name(rel_path: &str, game_type: GameType) -> Option<Mod3dTextureRole> {
    let lowered = rel_path.to_ascii_lowercase();
    let raw_filename = lowered.rsplit('/').next().unwrap_or(&lowered);
    // EFMI shared face shadow-SDF / cheek mask texture (stored as DXGI=99 sRGB across characters).
    if game_type == GameType::Efmi && raw_filename.contains("9750205d") {
        return Some(Mod3dTextureRole::LightMap);
    }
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
    if filename.contains("materialmap")
        || filename.contains("material_map")
        || filename.contains("highlightmap")
        || filename.contains("highlight_map")
        || filename.contains("stockingmap")
        || filename.contains("stocking_map")
        || filename.contains("silklightmap")
        || filename.contains("pointmap")
        || filename.contains("point_map")
        || filename.contains("noisemap")
        || filename.contains("noise_map")
        || filename.contains("rgbmap")
        || filename.contains("rgb_map")
        || filename.contains("environmentmap")
        || filename.contains("envmap")
        || filename.contains("maskmap")
        || filename.contains("starryskymask")
        || filename.contains("rampmap")
        || filename.contains("ramp_map")
        || filename.contains("shadowramp")
        || filename.contains("toonramp")
    {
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

fn strip_ref_prefix(raw: &str) -> &str {
    let trimmed = raw.trim().trim_matches(['"', '\'']);
    trimmed
        .strip_prefix("ref ")
        .or_else(|| trimmed.strip_prefix("REF "))
        .or_else(|| trimmed.strip_prefix("Ref "))
        .unwrap_or(trimmed)
        .trim()
        .trim_matches(['"', '\''])
}

fn parse_drawindexed(line: &str) -> Option<(Option<u32>, u32, i32, bool)> {
    let clean = strip_comment(line);
    let (key, value) = clean.split_once('=')?;
    let key_trim = key.trim();
    let is_instanced = key_trim.eq_ignore_ascii_case("drawindexedinstanced");
    if !is_instanced && !key_trim.eq_ignore_ascii_case("drawindexed") {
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
    if count == 0 {
        return None;
    }
    let (start_idx, base_idx) = if is_instanced { (2, 3) } else { (1, 2) };
    let start = parts
        .get(start_idx)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let base = parts
        .get(base_idx)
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
    let clean_name = strip_ref_prefix(resource_name);
    let res = sections.get(&clean_name.to_ascii_lowercase())?;
    let filename = prop_value(&res.lines, "filename")?;
    let stride = prop_value(&res.lines, "stride").and_then(|v| v.parse::<u32>().ok());
    let format = prop_value(&res.lines, "format").map(|v| v.to_string());
    if let Some(kind) = prop_value(&res.lines, "type") {
        if !kind.eq_ignore_ascii_case("buffer") {
            return None;
        }
    } else {
        let low_f = filename.to_ascii_lowercase();
        let looks_like_buffer = stride.is_some()
            || format
                .as_deref()
                .is_some_and(|f| f.to_ascii_uppercase().contains("UINT"))
            || low_f.ends_with(".ib")
            || low_f.ends_with(".buf")
            || low_f.ends_with(".vb");
        if !looks_like_buffer {
            return None;
        }
    }
    let (_, rel_path, size_bytes) = resolve_contained_file(canonical_root, ini_dir, filename)?;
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
    vb_dir: Option<&Path>,
    sections: &BTreeMap<String, &ParsedSection<'_>>,
    override_lines: &[&str],
    game_type: GameType,
    mod_profile: Option<&crate::modules::library::application::mod_profile::ModProfile>,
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
        let target_name = strip_ref_prefix(value).to_ascii_lowercase();
        if target_name.is_empty() || target_name == "null" {
            continue;
        }
        let Some(res) = sections.get(&target_name).or_else(|| {
            target_name
                .strip_prefix("resource_")
                .and_then(|rest| sections.get(&format!("resource{rest}")))
        }) else {
            continue;
        };
        let Some(filename) = prop_value(&res.lines, "filename") else {
            continue;
        };
        let resolved = resolve_contained_file(canonical_root, ini_dir, filename).or_else(|| {
            // When merged INI points at a deleted/renamed variant folder (e.g. `.\01 nude noearing\BronyaADiffuse.dds`),
            // prefer the active VB's own subfolder (`02 nude\BronyaADiffuse.dds`) FIRST so UVs match 1:1,
            // then fall back to `DISABLED <folder>` or sibling folders.
            let norm = filename.trim().replace('\\', "/");
            let trimmed = norm.trim_start_matches("./");
            let target_fname = trimmed.rsplit('/').next().unwrap_or(trimmed);
            if let Some(dir) = vb_dir {
                if !target_fname.is_empty() && is_supported_texture_file(target_fname) {
                    if let Some(hit) = resolve_contained_file(canonical_root, dir, target_fname) {
                        return Some(hit);
                    }
                }
            }
            if let Some((first_seg, rest)) = trimmed.split_once('/') {
                let disabled_cand = format!("DISABLED {first_seg}/{rest}");
                if let Some(hit) = resolve_contained_file(canonical_root, ini_dir, &disabled_cand) {
                    return Some(hit);
                }
            }
            if target_fname.is_empty() || !is_supported_texture_file(target_fname) {
                return None;
            }
            for entry in std::fs::read_dir(canonical_root).ok()?.flatten() {
                if !entry.file_type().ok().is_some_and(|t| t.is_dir()) {
                    continue;
                }
                let cand = entry.path().join(target_fname);
                if cand.is_file() {
                    if let Ok(rel) = cand.strip_prefix(canonical_root) {
                        let rel_str = rel.to_string_lossy().replace('\\', "/");
                        if let Some(hit) =
                            resolve_contained_file(canonical_root, canonical_root, &rel_str)
                        {
                            return Some(hit);
                        }
                    }
                }
            }
            None
        });
        let Some((abs, rel, _)) = resolved else {
            continue;
        };
        if !is_supported_texture_file(&rel) || is_ignored_ui_texture(&rel) {
            continue;
        }
        // Single-source-of-truth role resolution: consult `ModProfile` V4 FIRST so ORFix-swapped
        // draws (`Jahoda`, `Layla`, `Ganyutwilight`), `StockingMap` (`Natasha`), `PointMap` (`Nicole`),
        // and `NormalMap` (`Lan Yan`, `Zibai`, `Kirara Phantom`) never misbind as Diffuse albedo.
        let profile_entry = mod_profile.and_then(|p| p.find_texture(&rel));
        if matches!(
            profile_entry.map(|e| e.role),
            Some(
                crate::modules::library::application::mod_profile::TextureSemanticRole::UiOrPreview
            )
        ) {
            continue;
        }
        let role = profile_entry
            .and_then(|e| {
                if e.confidence
                    != crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous
                {
                    map_profile_role_to_mod3d(e.role, game_type)
                } else {
                    None
                }
            })
            .or_else(|| infer_texture_role_from_name(&rel, game_type))
            .or_else(|| infer_texture_role_from_name(&res.name, game_type))
            .or_else(|| infer_texture_role_from_dds_header(&abs, game_type))
            .or_else(|| profile_entry.and_then(|e| map_profile_role_to_mod3d(e.role, game_type)))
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
    // Genshin 5.0+ (Natlan) swapped shader slots (`ps-t0` = linear NormalMap, `ps-t1` = sRGB Albedo),
    // which older exporters still name `*Diffuse.dds` (DXGI=98 linear) and `*LightMap.dds` (DXGI=99 sRGB).
    if game_type == GameType::Gimi {
        let is_linear_dds = |p: &str| {
            matches!(
                super::texture_cache::probe_dds_dxgi_format(Path::new(p)),
                Some(98 | 28 | 77 | 71 | 83 | 84)
            )
        };
        let is_srgb_dds = |p: &str| {
            matches!(
                super::texture_cache::probe_dds_dxgi_format(Path::new(p)),
                Some(99 | 29 | 78 | 72)
            )
        };
        let has_linear_diffuse = found
            .iter()
            .any(|t| t.role == Mod3dTextureRole::Diffuse && is_linear_dds(&t.abs_path));
        let has_srgb_lightmap = found
            .iter()
            .any(|t| t.role == Mod3dTextureRole::LightMap && is_srgb_dds(&t.abs_path));
        if has_linear_diffuse && has_srgb_lightmap {
            for tex in &mut found {
                if tex.role == Mod3dTextureRole::Diffuse && is_linear_dds(&tex.abs_path) {
                    let fname = tex
                        .rel_path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&tex.rel_path)
                        .to_ascii_lowercase();
                    tex.role = if fname.contains("shadow") && !fname.contains("shadowramp") {
                        Mod3dTextureRole::LightMap
                    } else {
                        Mod3dTextureRole::NormalMap
                    };
                } else if tex.role == Mod3dTextureRole::LightMap && is_srgb_dds(&tex.abs_path) {
                    tex.role = Mod3dTextureRole::Diffuse;
                }
            }
        }
        // V5 Canonical Albedo Guard: if a draw still has BOTH a `*NormalMap*` (non-face) AND a
        // real `*Diffuse*` tagged as Diffuse (e.g. `CharlotteHeadNormalMap.dds` saved as DXGI=99
        // on ps-t0 alongside `CharlotteHeadDiffuse.dds` on ps-t1), demote the NormalMap!
        let has_explicit_diffuse = found.iter().any(|t| {
            t.role == Mod3dTextureRole::Diffuse
                && t.rel_path.to_ascii_lowercase().contains("diffuse")
        });
        if has_explicit_diffuse {
            for tex in &mut found {
                let low = tex.rel_path.to_ascii_lowercase();
                if tex.role == Mod3dTextureRole::Diffuse
                    && (low.contains("normalmap") || low.contains("nomalmap"))
                    && !low.contains("face")
                {
                    tex.role = Mod3dTextureRole::NormalMap;
                }
            }
        }
    }
    // Prioritize verified non-NormalMap/non-LightMap Diffuses ahead of ambiguous fallback diffuses.
    found.sort_by_key(|t| {
        if t.role != Mod3dTextureRole::Diffuse {
            return 2_u8;
        }
        let low = t.rel_path.to_ascii_lowercase();
        let suspicious =
            low.contains("normalmap") || low.contains("nomalmap") || low.contains("lightmap");
        u8::from(suspicious)
    });
    let siblings = deduce_sibling_textures(canonical_root, &found, game_type, &mut seen);
    found.extend(siblings);
    found
}

fn is_blend_binding(section_name: &str, resource_name: &str, buf_rel_path: Option<&str>) -> bool {
    let sec = section_name.to_ascii_lowercase();
    let res = strip_ref_prefix(resource_name).to_ascii_lowercase();
    let rel = buf_rel_path.unwrap_or("").to_ascii_lowercase();
    if res.contains("texcoord")
        || rel.contains("texcoord")
        || res.contains("_vb1")
        || rel.contains("_vb1")
    {
        return false;
    }
    if res.contains("blend")
        || rel.contains("blend")
        || res.contains("_vb2")
        || rel.contains("_vb2")
    {
        return true;
    }
    if sec.contains("texcoord") {
        return false;
    }
    sec.contains("blend")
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

fn single_stem_score(target: &str, peer_stem: &str) -> usize {
    if target.is_empty() || peer_stem.is_empty() {
        return 0;
    }
    if target == peer_stem {
        1000 + peer_stem.len()
    } else if target.starts_with(peer_stem) || peer_stem.starts_with(target) {
        500 + target.len().min(peer_stem.len())
    } else {
        target
            .bytes()
            .zip(peer_stem.bytes())
            .take_while(|(a, b)| a == b)
            .count()
    }
}

fn stem_similarity(draw_section_stem: &str, ib_stem: &str, peer_stem: &str) -> usize {
    let ib_score = single_stem_score(ib_stem, peer_stem);
    let sec_score = single_stem_score(draw_section_stem, peer_stem);
    // Prefer exact/prefix matches against the active `ib` resource stem over the enclosing
    // `[TextureOverride...]` section name (fixes multi-part sections like `SkirkWhiteBodyHead`
    // switching mid-section to `ib = ResourceSkirkLimbsBodyIB` + SO0 copy buffer `ResourceVB0`),
    // while using `sec_score` to break ties when `ib_stem` is a shared character prefix.
    let primary = if ib_score >= 500 {
        2000 + ib_score
    } else {
        ib_score.max(sec_score)
    };
    primary * 2048 + sec_score.min(2047)
}

fn dir_prefix_lower(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
}

fn find_best_peer_buffer(
    peers: &[PeerBufferBinding],
    draw_section_stem: &str,
    ib_stem: &str,
    ib_rel_path: &str,
    target_cond: Option<&str>,
) -> Option<(Mod3dBufferRef, Option<String>)> {
    if peers.is_empty() {
        return None;
    }
    let ib_dir = dir_prefix_lower(ib_rel_path).to_ascii_lowercase();
    let has_same_dir_peer = !ib_dir.is_empty()
        && peers.iter().any(|p| {
            conditions_compatible(target_cond, p.condition.as_deref())
                && dir_prefix_lower(&p.buffer.rel_path).eq_ignore_ascii_case(&ib_dir)
        });

    let mut ranked: Vec<(bool, bool, bool, usize, &PeerBufferBinding)> = peers
        .iter()
        .filter(|peer| conditions_compatible(target_cond, peer.condition.as_deref()))
        .filter(|peer| {
            // Never cross-join an IB from variant subdir `03/` onto `00/Position.buf` when
            // `03/` has its own matching peer VB0 (prevents exploded geometry on `lumineblackswan`).
            if has_same_dir_peer {
                dir_prefix_lower(&peer.buffer.rel_path).eq_ignore_ascii_case(&ib_dir)
            } else {
                true
            }
        })
        .map(|peer| {
            let same_dir = !ib_dir.is_empty()
                && dir_prefix_lower(&peer.buffer.rel_path).eq_ignore_ascii_case(&ib_dir);
            let exact_cond = target_cond.is_some() && peer.condition.as_deref() == target_cond;
            let stem_score = stem_similarity(draw_section_stem, ib_stem, &peer.stem);
            let good_prefix = stem_score >= 4 * 2048;
            (same_dir, exact_cond, good_prefix, stem_score, peer)
        })
        .collect();

    if ranked.is_empty() {
        return None;
    }
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.3.cmp(&a.3))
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
    if best.3 >= 3 || single_stem {
        Some((best.4.buffer.clone(), best.4.condition.clone()))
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
    fingerprint_hasher.update(b"mod3d-fp-v4");

    // Profile once upfront so `mod3d` uses `ModProfile` V4 as the single source of truth for
    // texture roles (`GimiOrfixSwapped`, `StockingMap`, `PointOrRampMap`, `UiOrPreview`).
    let profile =
        crate::modules::library::application::mod_profile::profile_mod(&canonical_root, game_type)
            .ok();

    let mut primary_ini_files = Vec::new();
    let mut lod_ini_files = Vec::new();
    for p in ini_files {
        let rel = p
            .strip_prefix(&canonical_root)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if rel.split('/').any(|s| s.starts_with("disabled")) {
            continue;
        }
        if rel.contains("lod") {
            lod_ini_files.push(p);
        } else {
            primary_ini_files.push(p);
        }
    }

    // Run primary non-LOD INIs first; only fall back to `*LOD*.ini` when primary INIs
    // produced zero draws (e.g. `EFMI ardeliaLOD/` which pairs `ardeliaLOD.ini` with `IBSkip.ini`).
    let mut passes: Vec<Vec<PathBuf>> = vec![primary_ini_files];
    if !lod_ini_files.is_empty() {
        passes.push(lod_ini_files);
    }

    let mut cross_ini_hash_textures: BTreeMap<String, Vec<Mod3dTextureBinding>> = BTreeMap::new();
    let mut draw_section_hashes: Vec<Option<String>> = Vec::new();
    let mut draw_used_disk_fallback: Vec<bool> = Vec::new();

    for (pass_idx, pass_inis) in passes.into_iter().enumerate() {
        if pass_idx > 0 && !draws.is_empty() {
            break;
        }
        for ini_path in pass_inis {
            let ini_rel = ini_path
                .strip_prefix(&canonical_root)
                .unwrap_or(&ini_path)
                .to_string_lossy()
                .replace('\\', "/");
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
            let (_constants, mut ini_toggles, mut toggle_vars) =
                extract_constants_and_toggles(&sections);

            // V5.4 Multi-Form `$active` Detection (`Skirk` WhiteBody `$active = 1` vs BlackBody
            // `$active = 2`, dual-form characters): when >= 2 distinct `[TextureOverride*]` sections
            // bind `vb0 = ...` AND assign distinct positive `$active = <N>` values, expose `$active`
            // as a synthetic Form toggle so forms never stack simultaneously in the 3D viewer.
            let mut vb0_form_active: BTreeMap<String, i32> = BTreeMap::new();
            let mut distinct_form_vals: BTreeSet<i32> = BTreeSet::new();
            for section in &sections {
                if !section
                    .name
                    .to_ascii_lowercase()
                    .starts_with("textureoverride")
                {
                    continue;
                }
                let mut sec_vb0_rel: Option<String> = None;
                let mut sec_active_val: Option<i32> = None;
                for line in &section.lines {
                    let clean = strip_comment(line);
                    let Some((lhs, rhs)) = clean.split_once('=') else {
                        continue;
                    };
                    let key_trim = lhs.trim();
                    if key_trim.eq_ignore_ascii_case("vb0") {
                        let res_name = strip_ref_prefix(rhs);
                        if !res_name.is_empty() && !res_name.eq_ignore_ascii_case("null") {
                            if let Some(buf) =
                                build_buffer_ref(&canonical_root, ini_dir, &section_map, res_name)
                            {
                                if buf.stride.unwrap_or(0) >= 12 {
                                    sec_vb0_rel = Some(buf.rel_path);
                                }
                            }
                        }
                    } else if key_trim.eq_ignore_ascii_case("$active") {
                        if let Ok(val) = rhs.trim().parse::<i32>() {
                            if val >= 1 {
                                sec_active_val = Some(val);
                            }
                        }
                    }
                }
                if let (Some(vb_rel), Some(active_val)) = (sec_vb0_rel, sec_active_val) {
                    vb0_form_active.insert(vb_rel, active_val);
                    distinct_form_vals.insert(active_val);
                }
            }
            let has_multi_form_active = distinct_form_vals.len() >= 2;
            if has_multi_form_active {
                let vals: Vec<f64> = distinct_form_vals.iter().map(|&v| v as f64).collect();
                let default_value = vals[0];
                toggle_vars.insert("$active".to_string());
                if !ini_toggles.iter().any(|t| t.var_name == "$active") {
                    ini_toggles.push(Mod3dToggleOption {
                        label: "Form".to_string(),
                        key: None,
                        default_value,
                        values: vals,
                        var_name: "$active".to_string(),
                    });
                }
            } else {
                vb0_form_active.clear();
            }

            for toggle in ini_toggles {
                if seen_toggle_vars.insert(toggle.var_name.clone()) {
                    all_toggles.push(toggle);
                }
            }

            // First pass: collect peer `vb0` (Position) and non-blend `vb1`/`vb2` (Texcoord) bindings,
            // plus fallback diffuse/lighting textures from standalone TextureOverride sections.
            let mut vb0_peers: Vec<PeerBufferBinding> = Vec::new();
            let mut tc_peers: Vec<PeerBufferBinding> = Vec::new();
            let mut blend_peers: Vec<PeerBufferBinding> = Vec::new();
            let mut ini_fallback_textures: Vec<Mod3dTextureBinding> = Vec::new();

            let non_lod_section_keys: BTreeSet<String> = sections
                .iter()
                .filter_map(|s| {
                    let lower = s.name.to_ascii_lowercase();
                    if lower.starts_with("textureoverride")
                        && !(lower.ends_with("_lod0")
                            || lower.ends_with("_lod1")
                            || lower.ends_with("_lod2")
                            || lower.ends_with("_lod"))
                    {
                        Some(lower)
                    } else {
                        None
                    }
                })
                .collect();

            let expanded_by_section: Vec<(&ParsedSection<'_>, Vec<ConditionedLine<'_>>)> = sections
                .iter()
                .filter(|s| {
                    let lower = s.name.to_ascii_lowercase();
                    if !lower.starts_with("textureoverride") {
                        return false;
                    }
                    // Skip EFMI/WWMI duplicate `[TextureOverride_ComponentN_LOD0]` sections when the
                    // primary `[TextureOverride_ComponentN]` section is already present (prevents 2x Z-fighting).
                    for suffix in ["_lod0", "_lod1", "_lod2", "_lod"] {
                        if let Some(base) = lower.strip_suffix(suffix) {
                            if non_lod_section_keys.contains(base) {
                                return false;
                            }
                        }
                    }
                    true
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
                let sec_hash_key =
                    prop_value(&section.lines, "hash").map(|h| h.trim().to_ascii_lowercase());
                let raw_lines: Vec<&str> = expanded.iter().map(|cl| cl.line).collect();
                for tex in collect_section_textures(
                    &canonical_root,
                    ini_dir,
                    None,
                    &section_map,
                    &raw_lines,
                    game_type,
                    profile.as_deref(),
                ) {
                    if let Some(ref hk) = sec_hash_key {
                        let entry = cross_ini_hash_textures.entry(hk.clone()).or_default();
                        if !entry
                            .iter()
                            .any(|t| t.rel_path == tex.rel_path && t.role == tex.role)
                        {
                            entry.push(tex.clone());
                        }
                    }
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
                    let res_name = strip_ref_prefix(value);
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
                            let peer_stem = normalize_part_stem(res_name);
                            let stem = if peer_stem.is_empty() {
                                sec_stem.clone()
                            } else {
                                peer_stem
                            };
                            if is_blend_binding(&section.name, res_name, Some(&buf.rel_path)) {
                                blend_peers.push(PeerBufferBinding {
                                    stem,
                                    condition: cl.condition.clone(),
                                    buffer: buf,
                                });
                            } else {
                                tc_peers.push(PeerBufferBinding {
                                    stem,
                                    condition: cl.condition.clone(),
                                    buffer: buf,
                                });
                            }
                        }
                    } else if key_trim.eq_ignore_ascii_case("vb1") {
                        if let Some(buf) =
                            build_buffer_ref(&canonical_root, ini_dir, &section_map, res_name)
                        {
                            let peer_stem = normalize_part_stem(res_name);
                            let stem = if peer_stem.is_empty() {
                                sec_stem.clone()
                            } else {
                                peer_stem
                            };
                            if is_blend_binding(&section.name, res_name, Some(&buf.rel_path)) {
                                blend_peers.push(PeerBufferBinding {
                                    stem,
                                    condition: cl.condition.clone(),
                                    buffer: buf,
                                });
                            } else if buf.stride.unwrap_or(0) >= 4 {
                                tc_peers.push(PeerBufferBinding {
                                    stem,
                                    condition: cl.condition.clone(),
                                    buffer: buf,
                                });
                            }
                        }
                    }
                }
            }

            // Second pass: resolve every TextureOverride section binding `ib = ...` using
            // sequential 3DMigoto draw-order semantics so later `ib`/`vb1`/`ps-t*` rebinds inside
            // the same section (`ZZMI Yanagi` HairA -> x.Hands, `ZZMI Miyabi` LegsA -> BodyA,
            // `GIMI Skirk` WhiteBodyHead) never bleed backwards onto earlier `drawindexed` calls.
            for (section, expanded) in &expanded_by_section {
                let sec_stem = normalize_part_stem(&section.name);
                let mut ib_assignments: Vec<(usize, Option<String>, Mod3dBufferRef)> = Vec::new();
                for (line_idx, cl) in expanded.iter().enumerate() {
                    let clean = strip_comment(cl.line);
                    let Some((key, value)) = clean.split_once('=') else {
                        continue;
                    };
                    if key.trim().eq_ignore_ascii_case("ib") {
                        let res_name = value.trim().trim_matches(['"', '\'']);
                        if let Some(ib_ref) =
                            build_buffer_ref(&canonical_root, ini_dir, &section_map, res_name)
                        {
                            ib_assignments.push((line_idx, cl.condition.clone(), ib_ref));
                        }
                    }
                }

                if ib_assignments.is_empty() {
                    continue;
                }

                type DrawTask = (
                    Option<usize>,
                    Option<String>,
                    Mod3dBufferRef,
                    Option<u32>,
                    u32,
                    i32,
                    bool,
                );
                let mut draw_tasks: Vec<DrawTask> = Vec::new();
                let mut used_ib_indices: BTreeSet<usize> = BTreeSet::new();

                for (line_idx, cl) in expanded.iter().enumerate() {
                    let Some((count, start, base, auto)) = parse_drawindexed(cl.line) else {
                        continue;
                    };
                    // Pick the LATEST preceding compatible `ib` per distinct condition branch.
                    let mut latest_by_cond: Vec<(usize, Option<String>, Mod3dBufferRef)> =
                        Vec::new();
                    for &(ib_idx, ref ib_cond, ref ib_ref) in &ib_assignments {
                        if ib_idx >= line_idx {
                            break;
                        }
                        if !conditions_compatible(ib_cond.as_deref(), cl.condition.as_deref()) {
                            continue;
                        }
                        if ib_cond.is_none() {
                            // Unconditional `ib` rebind replaces all prior active `ib` slots.
                            latest_by_cond.clear();
                            latest_by_cond.push((ib_idx, None, ib_ref.clone()));
                        } else if let Some(slot) =
                            latest_by_cond.iter_mut().find(|(_, c, _)| c == ib_cond)
                        {
                            *slot = (ib_idx, ib_cond.clone(), ib_ref.clone());
                        } else {
                            latest_by_cond.push((ib_idx, ib_cond.clone(), ib_ref.clone()));
                        }
                    }
                    for (ib_idx, ib_cond, ib_ref) in latest_by_cond {
                        used_ib_indices.insert(ib_idx);
                        draw_tasks.push((
                            Some(line_idx),
                            combine_conditions(ib_cond.as_deref(), cl.condition.as_deref()),
                            ib_ref,
                            count,
                            start,
                            base,
                            auto,
                        ));
                    }
                }

                // Sections binding `ib = ...` with NO `drawindexed` after them emit 1 auto draw.
                for (ib_idx, ib_cond, ib_ref) in ib_assignments {
                    if !used_ib_indices.contains(&ib_idx) {
                        draw_tasks.push((None, ib_cond, ib_ref, None, 0, 0, true));
                    }
                }

                for (
                    draw_idx,
                    (
                        draw_line_limit,
                        draw_cond,
                        ib_ref,
                        index_count,
                        start_index,
                        base_vertex,
                        is_auto_draw,
                    ),
                ) in draw_tasks.into_iter().enumerate()
                {
                    let ib_stem = normalize_part_stem(&ib_ref.resource_name);
                    let line_slice = match draw_line_limit {
                        Some(limit) => &expanded[..limit],
                        None => expanded.as_slice(),
                    };
                    let cond_lines: Vec<&ConditionedLine<'_>> = line_slice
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
                    } else if let Some((vb, c)) = find_best_peer_buffer(
                        &vb0_peers,
                        &sec_stem,
                        &ib_stem,
                        &ib_ref.rel_path,
                        draw_cond.as_deref(),
                    ) {
                        (Some(vb), c)
                    } else {
                        (None, None)
                    };

                    let vb1_ref = prop_value_conditioned(&cond_lines, "vb1").and_then(|name| {
                        let clean = strip_ref_prefix(name);
                        build_buffer_ref(&canonical_root, ini_dir, &section_map, clean)
                            .map(|b| (clean.to_string(), b))
                    });
                    let vb2_ref = prop_value_conditioned(&cond_lines, "vb2").and_then(|name| {
                        let clean = strip_ref_prefix(name);
                        build_buffer_ref(&canonical_root, ini_dir, &section_map, clean)
                            .map(|b| (clean.to_string(), b))
                    });

                    let vb1_is_blend = vb1_ref.as_ref().is_some_and(|(n, b)| {
                        is_blend_binding(&section.name, n, Some(&b.rel_path))
                    });
                    let vb2_is_blend = vb2_ref.as_ref().is_some_and(|(n, b)| {
                        is_blend_binding(&section.name, n, Some(&b.rel_path))
                    });

                    let local_blend = if vb1_is_blend {
                        vb1_ref.as_ref().map(|(_, b)| b.clone())
                    } else if vb2_is_blend {
                        vb2_ref.as_ref().map(|(_, b)| b.clone())
                    } else {
                        None
                    };
                    let blend_buffer = local_blend.or_else(|| {
                        find_best_peer_buffer(
                            &blend_peers,
                            &sec_stem,
                            &ib_stem,
                            &ib_ref.rel_path,
                            draw_cond.as_deref(),
                        )
                        .map(|(buf, _)| buf)
                    });

                    // ZZMI/SRMI/EFMI bind Texcoord on vb1 and Blend on vb2; GIMI/HIMI often bind Blend on vb1 and Texcoord on vb2.
                    let prefer_vb1_tc =
                        matches!(game_type, GameType::Zzmi | GameType::Srmi | GameType::Efmi);
                    let vb1_tc = (!vb1_is_blend)
                        .then(|| vb1_ref.as_ref().map(|(_, b)| b.clone()))
                        .flatten();
                    let vb2_tc = (!vb2_is_blend)
                        .then(|| vb2_ref.as_ref().map(|(_, b)| b.clone()))
                        .flatten();
                    let local_tc = if prefer_vb1_tc {
                        vb1_tc.or(vb2_tc)
                    } else {
                        vb2_tc.or(vb1_tc)
                    };
                    let texcoord_buffer = local_tc.or_else(|| {
                        find_best_peer_buffer(
                            &tc_peers,
                            &sec_stem,
                            &ib_stem,
                            &ib_ref.rel_path,
                            draw_cond.as_deref(),
                        )
                        .map(|(buf, _)| buf)
                    });

                    let raw_draw_lines: Vec<&str> = cond_lines.iter().map(|cl| cl.line).collect();
                    let vb_abs_dir = vertex_buffer.as_ref().and_then(|vb| {
                        canonical_root
                            .join(&vb.rel_path)
                            .parent()
                            .map(Path::to_path_buf)
                    });
                    let mut draw_textures = collect_section_textures(
                        &canonical_root,
                        ini_dir,
                        vb_abs_dir.as_deref(),
                        &section_map,
                        &raw_draw_lines,
                        game_type,
                        profile.as_deref(),
                    );
                    let has_diffuse = draw_textures
                        .iter()
                        .any(|t| t.role == Mod3dTextureRole::Diffuse);
                    if !has_diffuse && !ini_fallback_textures.is_empty() {
                        let mut extra_textures: Vec<Mod3dTextureBinding> = Vec::new();
                        // On EFMI, textures are named `Components-0-6-7 t=<hash>.dds` — match the draw's component number!
                        if game_type == GameType::Efmi {
                            let comp_id = section
                                .name
                                .to_ascii_lowercase()
                                .split("component")
                                .nth(1)
                                .map(|rest| {
                                    rest.trim_start_matches(['_', '-'])
                                        .chars()
                                        .take_while(|c| c.is_ascii_digit())
                                        .collect::<String>()
                                })
                                .filter(|s| !s.is_empty());
                            if let Some(cid) = comp_id {
                                let mut matched: Vec<Mod3dTextureBinding> = ini_fallback_textures
                                    .iter()
                                    .filter(|tex| {
                                        let fname = tex
                                            .rel_path
                                            .rsplit('/')
                                            .next()
                                            .unwrap_or(&tex.rel_path)
                                            .to_ascii_lowercase();
                                        if let Some(after) = fname.strip_prefix("components-") {
                                            let nums =
                                                after.split_whitespace().next().unwrap_or(after);
                                            nums.split('-').any(|n| n == cid)
                                        } else {
                                            false
                                        }
                                    })
                                    .cloned()
                                    .collect();
                                // V5 EFMI Albedo Guard (`Chen Qianyu` / `Ardelia`): prefer confirmed
                                // `Mod3dTextureRole::Diffuse` + verified ModProfile albedo FIRST,
                                // then largest file size (2048/4096 albedo beats 1024 decal),
                                // so NormalMaps/LightMaps never usurp a component's Diffuse slot!
                                let rank_efmi_tex = |t: &Mod3dTextureBinding| -> (u8, u8, u64) {
                                    let is_diff = u8::from(t.role == Mod3dTextureRole::Diffuse);
                                    let prof_albedo = profile
                                            .as_ref()
                                            .and_then(|p| p.find_texture(&t.rel_path))
                                            .map(|m| {
                                                if m.role.is_albedo_renderable()
                                                    && m.confidence
                                                        != crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous
                                                {
                                                    2_u8
                                                } else if m.role.is_albedo_renderable() {
                                                    1_u8
                                                } else {
                                                    0_u8
                                                }
                                            })
                                            .unwrap_or(1_u8);
                                    let sz = std::fs::metadata(&t.abs_path)
                                        .map(|m| m.len())
                                        .unwrap_or(0);
                                    (is_diff, prof_albedo, sz)
                                };
                                matched.sort_by_key(|a| std::cmp::Reverse(rank_efmi_tex(a)));
                                extra_textures = matched;
                            }
                        }
                        // On EFMI, never borrow unrelated component diffuses by loose substring match
                        // (untextured eye-overlay / lash / catchlight components must stay untextured).
                        if extra_textures.is_empty() && game_type != GameType::Efmi {
                            extra_textures = ini_fallback_textures
                                .iter()
                                .filter(|tex| {
                                    let t_stem = normalize_part_stem(&tex.rel_path);
                                    t_stem.contains(&ib_stem) || t_stem.contains(&sec_stem)
                                })
                                .cloned()
                                .collect();
                        }
                        if extra_textures.is_empty() && game_type != GameType::Efmi {
                            extra_textures = find_letter_or_dress_fallback_textures(
                                &ini_fallback_textures,
                                &section.name,
                                &ib_stem,
                            );
                        }
                        for tex in extra_textures {
                            if !draw_textures
                                .iter()
                                .any(|t| t.role == tex.role && t.rel_path == tex.rel_path)
                            {
                                draw_textures.push(tex);
                            }
                        }
                    }
                    // Final fallback for merged mods whose INI points at a deleted variant folder
                    // while the selected VB's own subfolder has a matching `*Diffuse*.dds` on disk.
                    // Never pick a non-albedo `NormalMap`/`LightMap`/`MaterialMap` (`Nike2A1Diffuse.dds`)!
                    let mut used_disk_fallback = false;
                    if !draw_textures
                        .iter()
                        .any(|t| t.role == Mod3dTextureRole::Diffuse)
                    {
                        if let Some(ref vb) = vertex_buffer {
                            if let Some(vb_dir) = canonical_root.join(&vb.rel_path).parent() {
                                if let Ok(entries) = std::fs::read_dir(vb_dir) {
                                    let mut best_diff: Option<(u64, Mod3dTextureBinding)> = None;
                                    for entry in entries.flatten() {
                                        let path = entry.path();
                                        if !path.is_file() {
                                            continue;
                                        }
                                        let Some(rel) = path
                                            .strip_prefix(&canonical_root)
                                            .ok()
                                            .map(|p| p.to_string_lossy().replace('\\', "/"))
                                        else {
                                            continue;
                                        };
                                        if !is_supported_texture_file(&rel)
                                            || is_ignored_ui_texture(&rel)
                                        {
                                            continue;
                                        }
                                        let profile_blocks_albedo = profile
                                            .as_ref()
                                            .and_then(|p| p.find_texture(&rel))
                                            .is_some_and(|t| !t.role.is_albedo_renderable());
                                        if profile_blocks_albedo {
                                            continue;
                                        }
                                        if infer_texture_role_from_name(&rel, game_type)
                                            == Some(Mod3dTextureRole::Diffuse)
                                        {
                                            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                                            if best_diff
                                                .as_ref()
                                                .is_none_or(|(best_sz, _)| sz > *best_sz)
                                            {
                                                best_diff = Some((
                                                    sz,
                                                    Mod3dTextureBinding {
                                                        role: Mod3dTextureRole::Diffuse,
                                                        rel_path: rel,
                                                        abs_path: path
                                                            .to_string_lossy()
                                                            .to_string(),
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                    if let Some((_, tex)) = best_diff {
                                        draw_textures.push(tex);
                                        used_disk_fallback = true;
                                    }
                                }
                            }
                        }
                    }
                    let draw_sec_hash =
                        prop_value(&section.lines, "hash").map(|h| h.trim().to_ascii_lowercase());
                    for tex in &draw_textures {
                        let key = format!("{:?}:{}", tex.role, tex.rel_path);
                        if seen_textures.insert(key) {
                            all_textures.push(tex.clone());
                        }
                    }

                    let base_combined_condition =
                        combine_conditions(draw_cond.as_deref(), vb_cond.as_deref());
                    let form_cond = vertex_buffer
                        .as_ref()
                        .and_then(|vb| vb0_form_active.get(&vb.rel_path))
                        .filter(|_| {
                            !base_combined_condition
                                .as_deref()
                                .is_some_and(|c| c.to_ascii_lowercase().contains("$active"))
                        })
                        .map(|val| format!("$active == {val}"));
                    let combined_condition = combine_conditions(
                        base_combined_condition.as_deref(),
                        form_cond.as_deref(),
                    );
                    let branch_suffix = combined_condition
                        .as_deref()
                        .map(|c| format!("::{c}"))
                        .unwrap_or_default();

                    let draw_seq = draws.len();
                    draws.push(Mod3dMeshDraw {
                        id: format!(
                            "{ini_rel}::{}::{draw_idx}#{draw_seq}{branch_suffix}",
                            section.name
                        ),
                        ini_rel_path: ini_rel.clone(),
                        section_name: section.name.clone(),
                        vertex_buffer,
                        texcoord_buffer,
                        blend_buffer,
                        index_buffer: Some(ib_ref.clone()),
                        index_count,
                        start_index,
                        base_vertex,
                        is_auto_draw,
                        textures: draw_textures,
                        condition: combined_condition,
                    });
                    draw_section_hashes.push(draw_sec_hash);
                    draw_used_disk_fallback.push(used_disk_fallback);
                }
            }
        }
    }

    // Cross-INI hash texture inheritance (`ZZMI Nicole`: `body Nike.ini` `[TextureOverrideNikeA]`
    // shares `hash = 6847bbbd` with `Head/hair 6847bbbd.ini` which binds `Head/6847bbbd-1-DiffuseMap.dds`).
    for (idx, draw) in draws.iter_mut().enumerate() {
        let Some(Some(hash_key)) = draw_section_hashes.get(idx) else {
            continue;
        };
        let Some(hash_texs) = cross_ini_hash_textures.get(hash_key) else {
            continue;
        };
        if !hash_texs
            .iter()
            .any(|t| t.role == Mod3dTextureRole::Diffuse)
        {
            continue;
        }
        let has_diffuse = draw
            .textures
            .iter()
            .any(|t| t.role == Mod3dTextureRole::Diffuse);
        let used_fallback = draw_used_disk_fallback.get(idx).copied().unwrap_or(false);
        if !has_diffuse || used_fallback {
            if used_fallback {
                draw.textures
                    .retain(|t| t.role != Mod3dTextureRole::Diffuse);
            }
            for tex in hash_texs {
                if !draw
                    .textures
                    .iter()
                    .any(|t| t.role == tex.role && t.rel_path == tex.rel_path)
                {
                    draw.textures.push(tex.clone());
                }
                let key = format!("{:?}:{}", tex.role, tex.rel_path);
                if seen_textures.insert(key) {
                    all_textures.push(tex.clone());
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

    if let Some(ref prof) = profile {
        all_textures.retain(|tex| {
            !matches!(
                prof.find_texture(&tex.rel_path).map(|e| e.role),
                Some(crate::modules::library::application::mod_profile::TextureSemanticRole::UiOrPreview)
            )
        });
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
        head_anchor: None,
        mod_profile: profile.as_ref().map(|p| p.to_summary()),
    })
}

/// Folds post-augmentation base-asset draws, fallback face FBX, and `head_anchor`
/// into `manifest.fingerprint` so `snapshot_cache` never serves stale headless
/// snapshots after downloading/importing base assets.
pub fn finalize_augmented_manifest_fingerprint(manifest: &mut Mod3dManifest) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(manifest.fingerprint.as_bytes());
    hasher.update(b"|aug|");
    hasher.update(&(manifest.draws.len() as u64).to_le_bytes());
    for draw in &manifest.draws {
        hasher.update(draw.id.as_bytes());
        hasher.update(b"|");
        if let Some(vb) = draw.vertex_buffer.as_ref() {
            hasher.update(vb.rel_path.as_bytes());
        }
        hasher.update(b"|");
        if let Some(ib) = draw.index_buffer.as_ref() {
            hasher.update(ib.rel_path.as_bytes());
        }
        hasher.update(b"|");
        for tex in &draw.textures {
            hasher.update(tex.rel_path.as_bytes());
            hasher.update(b",");
        }
    }
    if let Some(fbx) = manifest.fallback_face_fbx.as_ref() {
        hasher.update(b"|fbx|");
        hasher.update(fbx.fbx_rel_path.as_bytes());
        if let Some(diff) = fbx.diffuse_rel_path.as_deref() {
            hasher.update(b"|");
            hasher.update(diff.as_bytes());
        }
    }
    if let Some(anchor) = manifest.head_anchor.as_ref() {
        hasher.update(b"|anchor|");
        for v in anchor.neck_center {
            hasher.update(&v.to_bits().to_le_bytes());
        }
        hasher.update(&anchor.crown_y.to_bits().to_le_bytes());
        hasher.update(&anchor.face_width_w.to_bits().to_le_bytes());
    }
    manifest.fingerprint = hasher.finalize().to_hex().to_string();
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
