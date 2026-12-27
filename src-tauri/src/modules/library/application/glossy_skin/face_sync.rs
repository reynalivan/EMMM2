//! Auto Sync Face sidecar resolver and writer for body-only mods without a Face Diffuse.
//! Generates a non-destructive `.emmm_glossy_face.dds` (BC7 sRGB) + `.emmm_glossy_face.ini`
//! override without modifying any original mod `.ini` file.

use super::processor::{
    apply_diffuse_skin_fx_with_profile, compute_skin_mask_cached, decode_face_preview_rgba,
    encode_dds_srgb, encode_png_data_url, should_generate_mipmaps, write_atomic,
};
use super::skin_mask::compute_skin_mask;
use super::{
    expression_face_penalty, is_excluded_non_skin_diffuse, FaceSyncContext, GlossyScope,
    GlossyTargetKind, ResolvedGlossyParams, GLOSSY_FACE_SIDECAR_DDS, GLOSSY_FACE_SIDECAR_INI,
};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::ini::document::{list_ini_files, read_ini_document};
use crate::modules::library::application::ini::syntax::strip_3dmigoto_comment;
use crate::modules::library::application::mod3d::base_assets::{
    base_assets_cache_root, collect_mod_hashes, extract_character_token,
    find_matching_character_dir, is_cross_mod_skipped_dir_name, is_disabled_or_hidden_entry,
    push_token_with_aliases, strip_disabled_prefix_ci,
};
use crate::modules::library::application::mods::dds_decoder::decode_dds_to_image;
use crate::shared::errors::AppError;
use image::RgbaImage;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const MAX_SIBLING_SCAN_FILES: usize = 500;
const MAX_SIBLING_SCAN_DEPTH: usize = 4;
const PREVIEW_FACE_MAX_DIM: u32 = 1024;
const MAX_FACE_HASH_REDIRECT_HOPS: usize = 5;
const MAX_FACE_HASH_JSON_BYTES: u64 = 2 * 1024 * 1024;
const ALLOWED_FACE_HASH_HOSTS: &[&str] =
    &["raw.githubusercontent.com", "objects.githubusercontent.com"];

#[derive(Debug, Clone)]
pub struct ResolvedAutoFace {
    pub image_path: PathBuf,
    pub face_hash: Option<String>,
    pub source_label: String,
}

fn is_hex_hash(value: &str) -> bool {
    value.len() == 8 && value.chars().all(|c| c.is_ascii_hexdigit())
}

fn normalize_hash(raw: &str) -> Option<String> {
    let trimmed = raw.split(';').next().unwrap_or("").trim();
    if is_hex_hash(trimmed) {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

fn collect_character_tokens_simple(mod_root: &Path) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut tokens = Vec::new();

    if let Some(parent) = mod_root.parent() {
        if let Some(parent_name) = parent.file_name().and_then(|n| n.to_str()) {
            let stripped = strip_disabled_prefix_ci(parent_name);
            if let Some(tok) = extract_character_token(stripped) {
                push_token_with_aliases(&mut seen, &mut tokens, tok);
            }
        }
        if let Some(gp_name) = parent
            .parent()
            .and_then(|gp| gp.file_name())
            .and_then(|n| n.to_str())
        {
            let stripped = strip_disabled_prefix_ci(gp_name);
            if let Some(tok) = extract_character_token(stripped) {
                push_token_with_aliases(&mut seen, &mut tokens, tok);
            }
        }
    }

    if let Some(folder_name) = mod_root.file_name().and_then(|n| n.to_str()) {
        let stripped = strip_disabled_prefix_ci(folder_name);
        if let Some(tok) = extract_character_token(stripped) {
            push_token_with_aliases(&mut seen, &mut tokens, tok);
        }
    }

    if let Ok(inis) = list_ini_files(mod_root) {
        for ini_path in inis {
            let Ok(doc) = read_ini_document(&ini_path) else {
                continue;
            };
            for line in &doc.raw_lines {
                let trimmed = line.trim();
                if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    if let Some(tok) = extract_character_token(section) {
                        push_token_with_aliases(&mut seen, &mut tokens, tok);
                    }
                }
            }
        }
    }

    tokens
}

fn is_face_diffuse_name(name_lower: &str, game_type: GameType) -> bool {
    let stem = name_lower
        .strip_suffix(".dds")
        .or_else(|| name_lower.strip_suffix(".png"))
        .unwrap_or(name_lower);
    if stem.contains("delete")
        || stem.contains("blank")
        || stem.contains("empty")
        || stem.contains("outline")
        || stem.contains("sdf")
        || stem.contains("brainwash")
        || stem.contains("corrupt")
    {
        return false;
    }
    let has_albedo_role =
        stem.contains("_albedo") || stem.contains("-albedo") || stem.ends_with("albedo");
    if (!stem.contains("diffuse") && !has_albedo_role) || is_excluded_non_skin_diffuse(name_lower) {
        return false;
    }
    match game_type {
        GameType::Gimi | GameType::Efmi => stem.contains("face"),
        GameType::Srmi | GameType::Zzmi | GameType::Himi => {
            stem.contains("face") || stem.contains("head")
        }
        _ => false,
    }
}

fn face_candidate_rank(root: &Path, path: &Path) -> u8 {
    let rel_lower = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let is_face = rel_lower
        .rsplit('/')
        .next()
        .unwrap_or(&rel_lower)
        .contains("face");
    let is_dds = rel_lower.ends_with(".dds");
    let base_rank = match (is_face, is_dds) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    };
    base_rank + expression_face_penalty(&rel_lower) * 4
}

fn is_disabled_entry_name(name_lower: &str) -> bool {
    is_disabled_or_hidden_entry(name_lower)
}

fn find_face_diffuse_in_dir(dir: &Path, game_type: GameType, allow_png: bool) -> Option<PathBuf> {
    let mut best: Option<(u8, PathBuf)> = None;
    for entry in WalkDir::new(dir)
        .max_depth(MAX_SIBLING_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SIBLING_SCAN_FILES)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .strip_prefix(dir)
            .ok()
            .map(|rel| {
                rel.components().any(|c| {
                    let s = c.as_os_str().to_string_lossy().to_ascii_lowercase();
                    is_disabled_entry_name(&s)
                })
            })
            .unwrap_or(false)
        {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.starts_with('.') || name.starts_with("disabled") || name.ends_with(".bak") {
            continue;
        }
        let is_supported_ext = name.ends_with(".dds") || (allow_png && name.ends_with(".png"));
        let is_gimi_swapped_face_nm = game_type == GameType::Gimi
            && name.ends_with(".dds")
            && name.contains("face")
            && name.contains("normal")
            && !is_excluded_non_skin_diffuse(&name)
            && crate::modules::library::application::mods::dds_inspector::inspect_dds_file(path)
                .is_ok_and(|h| h.is_srgb);
        if !is_supported_ext
            || (!is_face_diffuse_name(&name, game_type) && !is_gimi_swapped_face_nm)
        {
            continue;
        }
        let rank = face_candidate_rank(dir, path);
        if best.as_ref().map(|(r, _)| rank < *r).unwrap_or(true) {
            best = Some((rank, path.to_path_buf()));
        }
    }
    best.map(|(_, p)| p)
}

fn extract_hash_from_mod_inis<F, G>(
    mod_dir: &Path,
    is_preferred: F,
    is_fallback: G,
) -> Option<String>
where
    F: Fn(&str) -> bool,
    G: Fn(&str) -> bool,
{
    let inis = list_ini_files(mod_dir).ok()?;
    let mut fallback: Option<String> = None;
    for ini_path in inis {
        let name_lower = ini_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name_lower.starts_with("disabled") {
            continue;
        }
        let Ok(doc) = read_ini_document(&ini_path) else {
            continue;
        };
        let mut current_section = String::new();
        for raw_line in &doc.raw_lines {
            let line = strip_3dmigoto_comment(raw_line);
            if line.is_empty() {
                continue;
            }
            if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                current_section = sec.trim().to_ascii_lowercase();
                continue;
            }
            if !current_section.starts_with("textureoverride") {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if !k.trim().eq_ignore_ascii_case("hash") {
                continue;
            }
            let Some(hash) = normalize_hash(v) else {
                continue;
            };
            if is_preferred(&current_section) {
                return Some(hash);
            }
            if fallback.is_none() && is_fallback(&current_section) {
                fallback = Some(hash);
            }
        }
    }
    fallback
}

pub(super) fn extract_face_hash_from_mod_inis(mod_dir: &Path) -> Option<String> {
    extract_hash_from_mod_inis(
        mod_dir,
        |s| s.contains("face") && s.contains("diffuse"),
        |s| {
            s.contains("faceheaddiffuse")
                || (s.contains("head") && s.contains("diffuse"))
                || s.contains("face")
        },
    )
}

fn extract_diffuse_hash_from_texture_hashes(val: &Value) -> Option<String> {
    match val {
        Value::Array(arr) => {
            if arr.len() >= 3 {
                if let (Some(role), Some(hash)) = (arr[0].as_str(), arr[2].as_str()) {
                    if role.to_ascii_lowercase().contains("diffuse") {
                        if let Some(h) = normalize_hash(hash) {
                            return Some(h);
                        }
                    }
                }
            }
            for item in arr {
                if let Some(h) = extract_diffuse_hash_from_texture_hashes(item) {
                    return Some(h);
                }
            }
            None
        }
        Value::Object(map) => {
            for (k, v) in map {
                if k.to_ascii_lowercase().contains("diffuse") {
                    if let Some(s) = v.as_str() {
                        if let Some(h) = normalize_hash(s) {
                            return Some(h);
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_face_hash_from_json_value(value: &Value, key_hint: &str) -> Option<String> {
    match value {
        Value::String(s) => {
            let key_l = key_hint.to_ascii_lowercase();
            let matches_face_diff = key_l.contains("faceheaddiffuse")
                || key_l.contains("face_head_diffuse")
                || key_l.contains("facediffuse")
                || key_l.contains("face_diffuse");
            if matches_face_diff {
                return normalize_hash(s);
            }
            None
        }
        Value::Object(map) => {
            // Check exact face diffuse keys first.
            for (k, v) in map {
                if let Some(h) = extract_face_hash_from_json_value(v, k) {
                    return Some(h);
                }
            }
            // Check structured entries like `{ component_name: "Face", texture_hashes: [[["Diffuse",".dds","1d064079"]]] }`
            let is_face_obj = map.iter().any(|(k, v)| {
                let kl = k.to_ascii_lowercase();
                (kl.contains("component") || kl.contains("part") || kl == "name")
                    && v.as_str()
                        .map(|s| s.to_ascii_lowercase().contains("face"))
                        .unwrap_or(false)
            });
            if is_face_obj {
                if let Some(tex_hashes) = map.get("texture_hashes") {
                    if let Some(h) = extract_diffuse_hash_from_texture_hashes(tex_hashes) {
                        return Some(h);
                    }
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(h) = extract_face_hash_from_json_value(item, key_hint) {
                    return Some(h);
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_face_hash_from_base_dir(char_dir: &Path) -> Option<String> {
    for meta_name in ["hash.json", "Metadata.json"] {
        let meta_path = char_dir.join(meta_name);
        if !meta_path.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&meta_path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(h) = extract_face_hash_from_json_value(&json, "") {
            return Some(h);
        }
    }
    None
}

fn dir_matches_char_tokens(dir: &Path, lower_tokens: &[String]) -> bool {
    if lower_tokens.is_empty() {
        return true;
    }
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let stripped = name
        .strip_prefix("disabled ")
        .unwrap_or(&name)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>();
    lower_tokens
        .iter()
        .any(|tok| !tok.is_empty() && stripped.contains(&tok.to_ascii_lowercase()))
}

fn game_cache_slug(game_type: GameType) -> Option<&'static str> {
    match game_type {
        GameType::Gimi => Some("gimi"),
        GameType::Srmi => Some("srmi"),
        GameType::Zzmi => Some("zzmi"),
        GameType::Himi => Some("himi"),
        GameType::Efmi => Some("efmi"),
        _ => None,
    }
}

pub(crate) fn sanitize_face_hash_candidate(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || trimmed
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '?' | '#' | '%') || c.is_control())
    {
        return None;
    }
    Some(urlencoding::encode(trimmed).into_owned())
}

pub(crate) fn validate_face_hash_url(url: &reqwest::Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err("Face hash fetch only allows HTTPS URLs".to_string());
    }
    if !matches!(url.port(), None | Some(443)) {
        return Err("Face hash fetch only allows HTTPS port 443".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Face hash fetch forbids embedded URL credentials".to_string());
    }
    let host = url
        .host_str()
        .map(|h| crate::platform::net::normalize_host(h).to_ascii_lowercase())
        .ok_or_else(|| "Face hash URL is missing host".to_string())?;
    if !ALLOWED_FACE_HASH_HOSTS.contains(&host.as_str()) {
        return Err(format!("Blocked unexpected face hash host: {host}"));
    }
    Ok(())
}

fn read_capped_face_hash_text(resp: reqwest::blocking::Response) -> Option<String> {
    use std::io::Read;
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_FACE_HASH_JSON_BYTES)
    {
        return None;
    }
    let mut buf = Vec::new();
    resp.take(MAX_FACE_HASH_JSON_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > MAX_FACE_HASH_JSON_BYTES {
        return None;
    }
    String::from_utf8(buf).ok()
}

fn try_fetch_and_cache_face_hash_json(
    char_dir: &Path,
    game_type: GameType,
    char_tokens: &[String],
) -> Option<String> {
    let repo_url_prefix = match game_type {
        GameType::Gimi => {
            "https://raw.githubusercontent.com/SilentNightSound/GI-Model-Importer-Assets/main/PlayerCharacterData"
        }
        GameType::Srmi => {
            "https://raw.githubusercontent.com/SilentNightSound/SR-Model-Importer-Assets/main/PlayerCharacterData"
        }
        _ => return None,
    };

    let mut candidates = Vec::new();
    if let Some(name) = char_dir.file_name().and_then(|n| n.to_str()) {
        candidates.push(name.to_string());
    }
    for tok in char_tokens {
        if !candidates.iter().any(|c| c.eq_ignore_ascii_case(tok)) {
            candidates.push(tok.clone());
        }
    }

    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_FACE_HASH_REDIRECT_HOPS {
            return attempt.error("Too many redirects while fetching face hash.json");
        }
        match validate_face_hash_url(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(err) => attempt.error(err),
        }
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .user_agent("EMMM2-GlossyFaceSync/1.0")
        .redirect(redirect_policy)
        .build()
        .ok()?;

    for candidate in candidates.into_iter().take(6) {
        let Some(encoded) = sanitize_face_hash_candidate(&candidate) else {
            continue;
        };
        let url = format!("{repo_url_prefix}/{encoded}/hash.json");
        let Ok(parsed_url) = reqwest::Url::parse(&url) else {
            continue;
        };
        if validate_face_hash_url(&parsed_url).is_err() {
            continue;
        }
        let Ok(resp) = client.get(parsed_url).send() else {
            continue;
        };
        if validate_face_hash_url(resp.url()).is_err() || !resp.status().is_success() {
            continue;
        }
        let Some(text) = read_capped_face_hash_text(resp) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(h) = extract_face_hash_from_json_value(&json, "") {
            let _ = write_atomic(&char_dir.join("hash.json"), text.as_bytes());
            return Some(h);
        }
    }
    None
}

/// Pre-fetches and caches `hash.json` for a mod's auto-synced character face BEFORE acquiring
/// global mutation locks so disk mutations never block on outbound HTTP calls.
pub fn prefetch_auto_face_hash(mod_root: &Path, game_type: GameType, ctx: &FaceSyncContext) {
    let _ = resolve_auto_face_with_mode(mod_root, game_type, ctx, true);
}

/// Ensures `hash.json` is fetched & cached for the matching character folder inside `game_cache_dir`.
pub(crate) fn ensure_cached_face_hash_json(
    game_cache_dir: &Path,
    game_type: GameType,
    char_tokens: &[String],
) {
    if !game_cache_dir.is_dir() {
        return;
    }
    let empty_hashes = BTreeSet::new();
    let Some(char_dir) = find_matching_character_dir(game_cache_dir, &empty_hashes, char_tokens)
    else {
        return;
    };
    if char_dir.join("hash.json").is_file() || char_dir.join("Metadata.json").is_file() {
        return;
    }
    let _ = try_fetch_and_cache_face_hash_json(&char_dir, game_type, char_tokens);
}

fn resolve_from_siblings(
    mod_root: &Path,
    game_type: GameType,
    char_tokens: &[String],
) -> (Option<ResolvedAutoFace>, Option<String>) {
    let Some(parent) = mod_root.parent() else {
        return (None, None);
    };
    let canonical_self = mod_root.canonicalize().ok();
    let Ok(entries) = fs::read_dir(parent) else {
        return (None, None);
    };

    let lower_tokens: Vec<String> = char_tokens
        .iter()
        .map(|t| {
            t.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .collect();

    // If parent folder itself names a character (grouped layout), all siblings belong to it.
    let parent_is_char_group = parent
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(extract_character_token)
        .map(|tok| {
            let norm = tok.to_ascii_lowercase();
            lower_tokens.iter().any(|t| t == &norm)
        })
        .unwrap_or(false);

    let mut fallback_hash: Option<String> = None;
    let mut image_only_sibling: Option<ResolvedAutoFace> = None;

    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if is_cross_mod_skipped_dir_name(&name) {
            continue;
        }
        // In flat `Mods/` roots (`!parent_is_char_group`), never pull faces from `DISABLED `
        // foreign-character mods (`Robin Bikini Idol Toggle` vs `DISABLED stelle_simple_black`).
        if !parent_is_char_group && name.to_ascii_lowercase().starts_with("disabled") {
            continue;
        }
        let sibling_path = entry.path();
        if let (Some(self_c), Ok(sib_c)) = (canonical_self.as_ref(), sibling_path.canonicalize()) {
            if self_c == &sib_c {
                continue;
            }
        }
        if !parent_is_char_group && !dir_matches_char_tokens(&sibling_path, &lower_tokens) {
            continue;
        }

        let sibling_hash = extract_face_hash_from_mod_inis(&sibling_path);
        if fallback_hash.is_none() {
            fallback_hash = sibling_hash.clone();
        }
        if let Some(image_path) = find_face_diffuse_in_dir(&sibling_path, game_type, false) {
            if let Some(face_hash) = sibling_hash {
                return (
                    Some(ResolvedAutoFace {
                        image_path,
                        face_hash: Some(face_hash),
                        source_label: "Sibling Mod".to_string(),
                    }),
                    fallback_hash,
                );
            }
            if image_only_sibling.is_none() {
                image_only_sibling = Some(ResolvedAutoFace {
                    image_path,
                    face_hash: None,
                    source_label: "Sibling Mod".to_string(),
                });
            }
        }
    }

    if let Some(mut sib) = image_only_sibling {
        sib.face_hash = fallback_hash.clone();
        return (Some(sib), fallback_hash);
    }

    (None, fallback_hash)
}

/// Attempts to locate the character's vanilla Face Diffuse image and optional 3DMigoto hash
/// from sibling mods first, then configured/cached `base_assets`.
/// Offline-safe auto-face resolver used during preview scans (never performs HTTP requests).
pub fn resolve_auto_face(
    mod_root: &Path,
    game_type: GameType,
    ctx: &FaceSyncContext,
) -> Option<ResolvedAutoFace> {
    resolve_auto_face_with_mode(mod_root, game_type, ctx, false)
}

/// Auto-face resolver that optionally fetches `hash.json` from upstream when `allow_network` is true.
pub(super) fn resolve_auto_face_with_mode(
    mod_root: &Path,
    game_type: GameType,
    ctx: &FaceSyncContext,
    allow_network: bool,
) -> Option<ResolvedAutoFace> {
    if !matches!(
        game_type,
        GameType::Gimi | GameType::Srmi | GameType::Zzmi | GameType::Himi | GameType::Efmi
    ) {
        return None;
    }

    // 0. If the active mod folder itself already contains its own non-disabled face diffuse
    // (`SRMI Robin` `RobinModf0001/RobinHeadADiffuse.dds`), prefer its image directly so
    // `__emmm_auto_face__` never borrows a foreign sibling (`DISABLED stelle_simple_black`),
    // while still resolving `face_hash` from Base Assets or siblings when absent locally.
    let own_face_in_mod = find_face_diffuse_in_dir(mod_root, game_type, false);
    let own_hash_in_mod = own_face_in_mod
        .as_ref()
        .and_then(|_| extract_face_hash_from_mod_inis(mod_root));
    if let (Some(own_face), Some(own_hash)) = (own_face_in_mod.as_ref(), own_hash_in_mod.as_ref()) {
        return Some(ResolvedAutoFace {
            image_path: own_face.clone(),
            face_hash: Some(own_hash.clone()),
            source_label: "Mod Face".to_string(),
        });
    }

    let char_tokens = collect_character_tokens_simple(mod_root);
    let (sibling_face, sibling_hash) = resolve_from_siblings(mod_root, game_type, &char_tokens);

    // Prefer canonical vanilla base-assets Face Diffuse BEFORE sibling mods so dark makeup /
    // brainwash sibling faces (`ZZMI Anby yearning/makeup`) never corrupt Auto Sync Face.
    let mod_hashes = collect_mod_hashes(mod_root);
    let cached_root = ctx
        .app_data_dir
        .as_ref()
        .map(|app_data| base_assets_cache_root(app_data));
    let mut base_roots: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(local) = ctx.local_base_assets_dir.as_ref() {
        if local.is_dir() {
            base_roots.push((local.clone(), false));
        }
    }
    if let Some(cached) = cached_root.as_ref() {
        if let Some(slug) = game_cache_slug(game_type) {
            let slug_dir = cached.join(slug);
            if slug_dir.is_dir() {
                base_roots.push((slug_dir, true));
            }
        }
        if cached.is_dir() {
            base_roots.push((cached.clone(), true));
        }
    }

    for (root, is_cached) in base_roots {
        let Some(char_dir) = find_matching_character_dir(&root, &mod_hashes, &char_tokens) else {
            continue;
        };
        let base_char_dir = find_matching_character_dir(&root, &BTreeSet::new(), &char_tokens)
            .filter(|d| d != &char_dir);
        let image_path = find_face_diffuse_in_dir(&char_dir, game_type, true).or_else(|| {
            base_char_dir
                .as_deref()
                .and_then(|d| find_face_diffuse_in_dir(d, game_type, true))
        });
        let Some(image_path) = image_path else {
            continue;
        };
        let mut face_hash = extract_face_hash_from_base_dir(&char_dir)
            .or_else(|| {
                base_char_dir
                    .as_deref()
                    .and_then(extract_face_hash_from_base_dir)
            })
            .or_else(|| sibling_hash.clone());
        if allow_network && face_hash.is_none() && is_cached {
            face_hash = try_fetch_and_cache_face_hash_json(&char_dir, game_type, &char_tokens);
        }
        return Some(ResolvedAutoFace {
            image_path: own_face_in_mod.clone().unwrap_or(image_path),
            face_hash,
            source_label: if own_face_in_mod.is_some() {
                "Mod Face".to_string()
            } else {
                "Base Assets".to_string()
            },
        });
    }

    if let Some(mut sib) = sibling_face {
        if let Some(own_face) = own_face_in_mod {
            sib.image_path = own_face;
            sib.source_label = "Mod Face".to_string();
        }
        return Some(sib);
    }

    if let Some(own_face) = own_face_in_mod {
        return Some(ResolvedAutoFace {
            image_path: own_face,
            face_hash: sibling_hash,
            source_label: "Mod Face".to_string(),
        });
    }

    // EFMI fallback: when a mod omits its vanilla face (`Ardelia`, `Chen Qianyu`, `Gilberta`),
    // locate the sibling EFMI template face albedo (`Perlica Components-1 Diffuse.dds`) so Live
    // 3D Preview `__emmm_auto_face__` tans the injected EFMI template face in sync with the body.
    if game_type == GameType::Efmi {
        let mods_root = mod_root
            .ancestors()
            .skip(1)
            .take(5)
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("mods"))
            })
            .map(Path::to_path_buf)
            .or_else(|| mod_root.parent().map(Path::to_path_buf));
        if let Some(tpl_face) =
            crate::modules::library::application::mod3d::base_assets::find_efmi_template_face_albedo_path(
                mod_root,
                mods_root.as_deref(),
                ctx.local_base_assets_dir.as_deref(),
                ctx.app_data_dir.as_deref(),
            )
        {
            return Some(ResolvedAutoFace {
                image_path: tpl_face,
                face_hash: None,
                source_label: "EFMI Template Face".to_string(),
            });
        }
    }

    None
}

/// Decodes either a `.dds` texture (pure-Rust BC7 decoder) or a `.png`/`.jpg` base asset.
pub fn decode_any_face_image(path: &Path) -> Result<RgbaImage, AppError> {
    let is_dds = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("dds"))
        .unwrap_or(false);
    if is_dds {
        let (_, img) = decode_dds_to_image(path)?;
        Ok(img.to_rgba8())
    } else {
        let img = crate::platform::images::decode_bounded_image_from_path(path)
            .map_err(|e| AppError::Io(format!("Failed to decode face image {:?}: {e}", path)))?;
        Ok(img.to_rgba8())
    }
}

fn extract_mod_active_hash(mod_root: &Path) -> Option<String> {
    extract_hash_from_mod_inis(
        mod_root,
        |s| s.contains("position"),
        |s| s.contains("blend") || s.contains("vertexlimitraise") || s.contains("body"),
    )
}

fn format_face_sidecar_ini(
    game_type: GameType,
    face_hash: &str,
    dds_rel_win: &str,
    active_hash: Option<&str>,
) -> String {
    let compat_note = if game_type == GameType::Zzmi {
        "; ZZMI note: if the mod uses SlotFix (Resource\\ZZMI\\Diffuse), bind this DDS there if needed.\n"
    } else {
        ""
    };
    if let Some(pos_hash) = active_hash {
        format!(
            "; Auto-generated by EMMM2 Glossy Skin — safe to delete or revert via EMMM2\n\
             {compat_note}\
             [Constants]\n\
             global $emmm_face_active = 0\n\
             \n\
             [Present]\n\
             post $emmm_face_active = 0\n\
             \n\
             [TextureOverrideEmmmGlossyFaceActive]\n\
             hash = {pos_hash}\n\
             match_priority = 10\n\
             $emmm_face_active = 1\n\
             \n\
             [TextureOverrideEmmmGlossyFace]\n\
             hash = {face_hash}\n\
             match_priority = 10\n\
             if $emmm_face_active == 1\n\
             \tthis = ResourceEmmmGlossyFace\n\
             endif\n\
             \n\
             [ResourceEmmmGlossyFace]\n\
             filename = {dds_rel_win}\n"
        )
    } else {
        format!(
            "; Auto-generated by EMMM2 Glossy Skin — safe to delete or revert via EMMM2\n\
             {compat_note}\
             [TextureOverrideEmmmGlossyFace]\n\
             hash = {face_hash}\n\
             match_priority = 10\n\
             this = ResourceEmmmGlossyFace\n\
             \n\
             [ResourceEmmmGlossyFace]\n\
             filename = {dds_rel_win}\n"
        )
    }
}

/// Writes `.emmm_glossy_face.dds` (BC7 sRGB) and `.emmm_glossy_face.ini` sidecar files
/// inside `mod_root` without modifying any original mod `.ini`.
pub fn apply_face_sidecar(
    mod_root: &Path,
    game_type: GameType,
    resolved_face: &ResolvedAutoFace,
    resolved_params: &ResolvedGlossyParams,
    body_ref_l: Option<f32>,
) -> Result<Option<String>, AppError> {
    let mut face_img = decode_any_face_image(&resolved_face.image_path)?;
    let mask = match resolved_params.scope {
        GlossyScope::AutoSkin => {
            Some(compute_skin_mask(game_type, GlossyTargetKind::FaceDiffuse, &face_img, None).0)
        }
        GlossyScope::WholeTexture => None,
    };
    let skin_baseline =
        crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type)
            .ok()
            .and_then(|p| p.skin_baseline);
    let safe_body_ref_l = body_ref_l.map(|l| {
        if skin_baseline.is_some_and(|b| b.is_naturally_dark_skin) {
            l
        } else {
            l.max(0.72)
        }
    });
    apply_diffuse_skin_fx_with_profile(
        &mut face_img,
        mask.as_deref(),
        resolved_params,
        safe_body_ref_l,
        skin_baseline,
        true,
        true,
    );

    let is_dds_source = resolved_face
        .image_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("dds"))
        .unwrap_or(false);
    let gen_mips = if is_dds_source {
        should_generate_mipmaps(resolved_params.generate_mipmaps, &resolved_face.image_path)
    } else {
        // AssetStudio/GI-Assets PNG/JPG face textures are stored upright (OpenGL origin),
        // whereas Unity/DirectX/3DMigoto `.dds` overrides expect vertically flipped rows.
        image::imageops::flip_vertical_in_place(&mut face_img);
        resolved_params.generate_mipmaps
    };
    let (encoded, warning) = encode_dds_srgb(&face_img, gen_mips);
    let dds_bytes = encoded?;
    write_atomic(&mod_root.join(GLOSSY_FACE_SIDECAR_DDS), &dds_bytes)?;

    let ini_path = mod_root.join(GLOSSY_FACE_SIDECAR_INI);
    if let Some(ref face_hash) = resolved_face.face_hash {
        let active_hash = extract_mod_active_hash(mod_root);
        let ini_text = format_face_sidecar_ini(
            game_type,
            face_hash,
            GLOSSY_FACE_SIDECAR_DDS,
            active_hash.as_deref(),
        );
        write_atomic(&ini_path, ini_text.as_bytes())?;
        Ok(warning)
    } else {
        if ini_path.is_file() {
            let _ = fs::remove_file(&ini_path);
        }
        let msg = "Auto Sync Face: tanned face DDS saved for 3D preview, but no FaceDiffuse hash was found for in-game INI override.".to_string();
        Ok(Some(match warning {
            Some(w) => format!("{w}; {msg}"),
            None => msg,
        }))
    }
}

type FaceHashCacheKey = (PathBuf, PathBuf);

struct FaceHashCacheEntry {
    dir_mtime: Option<std::time::SystemTime>,
    cached_at: std::time::Instant,
    face_hash: Option<String>,
}

const FACE_HASH_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);
const FACE_HASH_CACHE_MAX_ENTRIES: usize = 2048;

static FACE_HASH_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<FaceHashCacheKey, FaceHashCacheEntry>>,
> = std::sync::OnceLock::new();

fn cached_face_hash_from_mod_inis(mods_root: &Path, mod_dir: &Path) -> Option<String> {
    let dir_mtime = fs::metadata(mod_dir).and_then(|m| m.modified()).ok();
    let key = (mods_root.to_path_buf(), mod_dir.to_path_buf());
    let cache =
        FACE_HASH_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    {
        let guard = crate::shared::sync::lock(cache);
        if let Some(entry) = guard.get(&key) {
            if entry.dir_mtime == dir_mtime && entry.cached_at.elapsed() < FACE_HASH_CACHE_TTL {
                return entry.face_hash.clone();
            }
        }
    }
    let face_hash = extract_face_hash_from_mod_inis(mod_dir);
    {
        let mut guard = crate::shared::sync::lock(cache);
        if guard.len() >= FACE_HASH_CACHE_MAX_ENTRIES {
            guard.retain(|_, v| v.cached_at.elapsed() < FACE_HASH_CACHE_TTL);
            if guard.len() >= FACE_HASH_CACHE_MAX_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(
            key,
            FaceHashCacheEntry {
                dir_mtime,
                cached_at: std::time::Instant::now(),
                face_hash: face_hash.clone(),
            },
        );
    }
    face_hash
}

/// Scans the game's `Mods/` root (grandparent of `mod_root`) for other active mods
/// overriding the same 8-hex `face_hash`, skipping `.`, `#`, `DISABLED `, `DISABLED_`, and self.
pub fn find_conflicting_active_face_mods(mod_root: &Path, face_hash: &str) -> Vec<String> {
    let Some(char_parent) = mod_root.parent() else {
        return Vec::new();
    };
    let Some(mods_root) = char_parent.parent() else {
        return Vec::new();
    };
    if !mods_root.is_dir() {
        return Vec::new();
    }
    let needle = face_hash.to_ascii_lowercase();
    let self_top_lower = char_parent
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase());
    let self_mod_lower = mod_root
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase());
    let mut canonical_self: Option<Option<PathBuf>> = None;
    let mut conflicts = Vec::new();

    let Ok(top_entries) = fs::read_dir(mods_root) else {
        return conflicts;
    };
    for top in top_entries.flatten() {
        let Ok(ft) = top.file_type() else {
            continue;
        };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let top_name = top.file_name().to_string_lossy().to_string();
        let top_lower = top_name.to_ascii_lowercase();
        if top_name.starts_with('.')
            || top_name.starts_with('#')
            || is_disabled_entry_name(&top_lower)
            || matches!(
                top_lower.as_str(),
                "buffervalues" | "collectibles" | "others"
            )
        {
            continue;
        }
        let Ok(mod_entries) = fs::read_dir(top.path()) else {
            continue;
        };
        for mod_entry in mod_entries.flatten() {
            let Ok(mft) = mod_entry.file_type() else {
                continue;
            };
            if !mft.is_dir() || mft.is_symlink() {
                continue;
            }
            let mod_name = mod_entry.file_name().to_string_lossy().to_string();
            let mod_lower = mod_name.to_ascii_lowercase();
            if is_disabled_entry_name(&mod_lower) {
                continue;
            }
            let candidate = mod_entry.path();
            if self_top_lower.as_deref() == Some(top_lower.as_str())
                && self_mod_lower.as_deref() == Some(mod_lower.as_str())
            {
                if candidate == mod_root {
                    continue;
                }
                let self_c = canonical_self.get_or_insert_with(|| mod_root.canonicalize().ok());
                if let (Some(sc), Ok(cc)) = (self_c.as_ref(), candidate.canonicalize()) {
                    if sc == &cc {
                        continue;
                    }
                }
            }
            if cached_face_hash_from_mod_inis(mods_root, &candidate).as_deref()
                == Some(needle.as_str())
            {
                conflicts.push(format!("{top_name}/{mod_name}"));
                if conflicts.len() >= 5 {
                    return conflicts;
                }
            }
        }
    }
    conflicts
}

fn normalize_ini_rel_path(raw: &str) -> String {
    let mut s = raw.replace('/', "\\");
    while let Some(rest) = s.strip_prefix(".\\") {
        s = rest.to_string();
    }
    s
}

/// Writes `.emmm_glossy_face.ini` with `match_priority = 10` (scoped to `$emmm_face_active`
/// when a `Position` hash exists) pointing to an existing tanned face DDS inside `mod_root`.
pub fn write_mod_face_sidecar_ini(
    mod_root: &Path,
    game_type: GameType,
    face_rel_path: &str,
    face_hash: &str,
) -> Result<(), AppError> {
    let win_rel = normalize_ini_rel_path(face_rel_path);
    if win_rel.contains('\u{FFFD}') {
        return Err(AppError::Validation(
            "Face texture path contains non-UTF-8 characters; skipping sidecar INI.".into(),
        ));
    }
    let active_hash = extract_mod_active_hash(mod_root);
    let ini_text = format_face_sidecar_ini(game_type, face_hash, &win_rel, active_hash.as_deref());
    write_atomic(&mod_root.join(GLOSSY_FACE_SIDECAR_INI), ini_text.as_bytes())
}

/// Removes `.emmm_glossy_face.ini` and `.emmm_glossy_face.dds` if present.
/// Returns `true` if at least one file was deleted.
pub fn remove_face_sidecar(mod_root: &Path) -> bool {
    let mut removed = false;
    for name in [GLOSSY_FACE_SIDECAR_INI, GLOSSY_FACE_SIDECAR_DDS] {
        let p = mod_root.join(name);
        if p.is_file() && fs::remove_file(&p).is_ok() {
            removed = true;
        }
    }
    removed
}

/// Returns an in-memory 1024px PNG data URL of the tanned vanilla face for Live 3D Preview.
pub fn preview_auto_face_data_url(
    game_type: GameType,
    resolved_face: &ResolvedAutoFace,
    resolved_params: &ResolvedGlossyParams,
    body_ref_l: Option<f32>,
) -> Result<String, AppError> {
    let mut face_img = decode_face_preview_rgba(&resolved_face.image_path, PREVIEW_FACE_MAX_DIM)?;
    let mask = match resolved_params.scope {
        GlossyScope::AutoSkin => Some(compute_skin_mask_cached(
            game_type,
            GlossyTargetKind::FaceDiffuse,
            &resolved_face.image_path,
            &face_img,
            None,
            None,
        )),
        GlossyScope::WholeTexture => None,
    };
    let min_ref_l = if resolved_params.skin_tan_amount >= 40 {
        0.62
    } else {
        0.72
    };
    let safe_body_ref_l = body_ref_l.map(|l| l.max(min_ref_l));
    apply_diffuse_skin_fx_with_profile(
        &mut face_img,
        mask.as_deref(),
        resolved_params,
        safe_body_ref_l,
        None,
        true,
        true,
    );

    encode_png_data_url(&face_img)
        .ok_or_else(|| AppError::Io("Failed to encode auto-face preview PNG".to_string()))
}
