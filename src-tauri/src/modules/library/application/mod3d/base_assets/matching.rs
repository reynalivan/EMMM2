use super::super::resolver::resolve_contained_file;
use super::super::types::{Mod3dManifest, Mod3dTextureBinding, Mod3dTextureRole};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::ini::document::{list_ini_files, read_ini_document};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MAX_SCAN_DEPTH: usize = 3;

pub(super) fn game_slug(game_type: GameType) -> Option<&'static str> {
    match game_type {
        GameType::Gimi => Some("gimi"),
        GameType::Srmi => Some("srmi"),
        GameType::Zzmi => Some("zzmi"),
        GameType::Wwmi => Some("wwmi"),
        GameType::Himi => Some("himi"),
        GameType::Efmi => Some("efmi"),
    }
}

pub(super) fn repo_for_game(
    game_type: GameType,
) -> Option<(&'static str, &'static str, &'static str)> {
    match game_type {
        GameType::Gimi => Some(("zeroruka", "GI-Assets", "main")),
        GameType::Srmi => Some(("SilentNightSound", "SR-Model-Importer-Assets", "main")),
        GameType::Zzmi => Some(("leotorrez", "ZZ-Model-Importer-Assets", "main")),
        GameType::Wwmi => Some(("SpectrumQT", "WWMI-Assets", "main")),
        _ => None,
    }
}

pub(super) fn mirror_repo_for_game(
    game_type: GameType,
) -> Option<(&'static str, &'static str, &'static str)> {
    match game_type {
        GameType::Gimi => Some(("SilentNightSound", "GI-Model-Importer-Assets", "main")),
        GameType::Srmi => Some(("Petrascyll", "SR-Model-Importer-Assets", "main")),
        _ => None,
    }
}

pub(super) fn relative_contained_path(
    canonical_root: &Path,
    path: &Path,
) -> Option<(PathBuf, String)> {
    let rel = path
        .strip_prefix(canonical_root)
        .ok()?
        .to_string_lossy()
        .replace('\\', "/");
    let (abs, clean_rel, _) = resolve_contained_file(canonical_root, canonical_root, &rel)?;
    Some((abs, clean_rel))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BaseAssetPartKind {
    FaceHead,
    Hair,
}

pub(super) fn is_missing_target_part(manifest: &Mod3dManifest, game_type: GameType) -> bool {
    match game_type {
        GameType::Gimi | GameType::Zzmi => !manifest.draws.iter().any(|draw| {
            let sec = draw.section_name.to_ascii_lowercase();
            let id = draw.id.to_ascii_lowercase();
            if sec.contains("face") || id.contains("face") {
                return true;
            }
            // Prevent duplicate floating FBX/template face when a real 3D mesh draw already renders a FaceDiffuse.
            draw.vertex_buffer.is_some()
                && draw.textures.iter().any(|tex| {
                    tex.role == Mod3dTextureRole::Diffuse
                        && tex.rel_path.to_ascii_lowercase().contains("face")
                })
        }),
        GameType::Srmi | GameType::Himi => !manifest.draws.iter().any(|draw| {
            let sec = draw.section_name.to_ascii_lowercase();
            let id = draw.id.to_ascii_lowercase();
            sec.contains("face")
                || id.contains("face")
                || sec.contains("head")
                || id.contains("head")
        }),
        GameType::Wwmi => manifest.draws.len() < 2,
        GameType::Efmi => true,
    }
}

pub(super) fn is_missing_srmi_hair(manifest: &Mod3dManifest) -> bool {
    let default_body_cond = manifest
        .draws
        .iter()
        .find(|draw| {
            if draw.vertex_buffer.is_none() {
                return false;
            }
            let sec = draw.section_name.to_ascii_lowercase();
            let id = draw.id.to_ascii_lowercase();
            !sec.contains("hair")
                && !id.contains("hair")
                && !sec.contains("face")
                && !id.contains("face")
                && !sec.contains("head")
                && !id.contains("head")
        })
        .and_then(|d| d.condition.as_deref());

    !manifest.draws.iter().any(|draw| {
        if draw.vertex_buffer.is_none() {
            return false;
        }
        let sec = draw.section_name.to_ascii_lowercase();
        let id = draw.id.to_ascii_lowercase();
        if !sec.contains("hair") && !id.contains("hair") {
            return false;
        }
        // Only count hair draws active in the default pose (unconditional, matching the first
        // active body draw's condition, or allowing `$swapvar == 0` / `== 1`). Hair restricted to
        // high swap indices (e.g. SRMI Bronya `$swapvar == 55..59`) leaves default preview bald!
        match draw.condition.as_deref() {
            None => true,
            Some(cond) => {
                if default_body_cond == Some(cond) {
                    return true;
                }
                let compact: String = cond.chars().filter(|c| !c.is_whitespace()).collect();
                compact.ends_with("==0") || compact.ends_with("==1")
            }
        }
    })
}

fn strip_section_prefix(name: &str) -> &str {
    for prefix in [
        "TextureOverride",
        "ShaderOverride",
        "Resource",
        "CommandList",
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return rest;
        }
    }
    name
}

pub(in crate::modules::library::application) fn extract_character_token(
    raw: &str,
) -> Option<String> {
    let trimmed = strip_section_prefix(raw.trim());
    let mut candidate = trimmed.to_string();
    let lower_suffixes = [
        "faceheaddiffuse",
        "ponytailhead",
        "ponytail",
        "jackethead",
        "jacketbody",
        "expression",
        "accessory",
        "backhair",
        "hathead",
        "hatbody",
        "extra",
        "dress",
        "cloth",
        "skirt",
        "jacket",
        "bangs",
        "wings",
        "cape",
        "coat",
        "mask",
        "bang",
        "body",
        "head",
        "hair",
        "face",
        "eyes",
        "eye",
        "hat",
        "mod",
    ];
    loop {
        let lower = candidate.to_ascii_lowercase();
        let mut stripped = false;
        for suffix in lower_suffixes {
            if lower.ends_with(suffix) && candidate.len() > suffix.len() {
                candidate.truncate(candidate.len() - suffix.len());
                stripped = true;
                break;
            }
        }
        if !stripped && candidate.len() > 3 {
            let last = candidate.chars().last().unwrap_or('_');
            if matches!(last, 'A' | 'B' | 'C' | 'D' | '_' | '-' | ' ') || last.is_ascii_digit() {
                candidate.pop();
                stripped = true;
            }
        }
        if !stripped {
            break;
        }
    }
    let clean: String = candidate
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect();
    (clean.len() >= 3).then_some(clean)
}

fn expand_character_aliases(token: &str) -> &'static [&'static str] {
    match token.to_ascii_lowercase().as_str() {
        "raidenshogun" | "raiden" | "shogun" => &["Raiden", "RaidenShogun", "Shogun"],
        "childe" | "tartaglia" => &["Childe", "Tartaglia"],
        "wanderer" | "scaramouche" => &["Wanderer", "Scaramouche"],
        "kaedeharakazuha" | "kazuha" => &["Kazuha", "KaedeharaKazuha"],
        "kamisatoayaka" | "ayaka" => &["Ayaka", "KamisatoAyaka"],
        "kamisatoayato" | "ayato" => &["Ayato", "KamisatoAyato"],
        "sangonomiyakokomi" | "kokomi" => &["Kokomi", "SangonomiyaKokomi"],
        "yaemiko" | "yae" => &["YaeMiko", "Yae"],
        "aratakiitto" | "itto" => &["Itto", "AratakiItto"],
        "kujousara" | "sara" => &["Sara", "KujouSara"],
        "kukishinobu" | "shinobu" => &["Shinobu", "KukiShinobu"],
        "shikanoinheizou" | "heizou" => &["Heizou", "ShikanoinHeizou"],
        "amber" | "ambor" => &["Amber", "Ambor"],
        "jean" | "qin" => &["Jean", "Qin"],
        "travelerboy" | "travelermale" | "aether" => &["Aether", "TravelerBoy", "TravelerMale"],
        "travelergirl" | "travelerfemale" | "lumine" => {
            &["Lumine", "TravelerGirl", "TravelerFemale"]
        }
        "phainon" | "phainonalt" | "phainonkhaslana" | "khaslana" | "phainonult"
        | "phainondemiurge" => &["Phainon", "PhainonDemiurge"],
        "hutaocherry" | "hutaoladen" | "hutaocherriessnow" | "hutaocherriessnowladen" => {
            &["Hutao", "HutaoCherry"]
        }
        "dilucflames" | "dilucflamme" => &["Diluc", "DilucFlamme"],
        "monaglobal" => &["Mona"],
        "archeron" | "acheron" => &["Acheron", "Archeron"],
        "blackswan" => &["BlackSwan"],
        "fuxuan" => &["FuXuan"],
        "jingliu" => &["Jingliu", "JingLiu"],
        "firefly" => &["Firefly", "Sam"],
        "janedoe" | "jane" => &["Jane", "JaneDoe"],
        "astrayao" | "astra" => &["Astra", "AstraYao"],
        "caesarking" | "caesar" => &["Caesar", "CaesarKing"],
        "ellenjoe" | "ellen" => &["Ellen", "EllenJoe"],
        "gracehoward" | "grace" => &["Grace", "GraceHoward"],
        "corinwickes" | "corin" => &["Corin", "CorinWickes"],
        "anbydemara" | "anby" => &["Anby", "AnbyDemara"],
        "burnicewhite" | "burnice" => &["Burnice", "BurniceWhite"],
        "march7" | "march7th" | "march" => &["March7th", "March7", "March 7th"],
        "ruanmei" => &["RuanMei", "Ruan Mei"],
        "soldier" | "soldier11" => &["Soldier11", "Soldier 11"],
        "trailblazer" | "stelle" | "stellesimpleblack" => &["Stelle", "Trailblazer", "PlayerGirl"],
        "robin" | "robinbikini" | "robinbikiniidol" | "robinbikiniidoltoggle" => &["Robin"],
        "sushang" => &["Sushang"],
        "xueyi" => &["Xueyi"],
        "keqingopulent" | "keqingopulentsplendor" => &["Keqing"],
        "kiraraphantom" | "kiraraphantominboots" => &["Kirara"],
        "lumineeye" | "lumineeyeofgraeae" => &["Lumine", "TravelerGirl"],
        _ => &[],
    }
}

const SKIN_VARIANT_SUFFIXES: &[&str] = &[
    "cn",
    "alt",
    "skin",
    "outfit",
    "costume",
    "summer",
    "swimsuit",
    "bikini",
    "idol",
    "toggle",
    "phantom",
    "splendor",
    "graeae",
    "winter",
    "spring",
    "newyear",
    "lantern",
    "sea",
    "summertime",
    "flamme",
    "springbloom",
    "opulent",
    "cherries",
    "twilight",
    "frostflower",
    "breeze",
    "boots",
    "bamboo",
    "highness",
    "student",
    "sailwind",
    "orchid",
    "blossoming",
    "tranquil",
    "adventurer",
    "school",
    "formal",
    "default",
    "global",
    "snow",
    "laden",
    "khaslana",
    "demiurge",
    "ult",
    "2",
];

fn strip_skin_variant_suffix(token: &str) -> Option<String> {
    let lower = token.to_ascii_lowercase();
    for suffix in SKIN_VARIANT_SUFFIXES {
        if let Some(stem_len) = lower.strip_suffix(suffix).map(str::len) {
            if stem_len >= 3 {
                return Some(token[..stem_len].to_string());
            }
        }
    }
    None
}

pub(in crate::modules::library::application) fn push_token_with_aliases(
    seen: &mut BTreeSet<String>,
    tokens: &mut Vec<String>,
    tok: String,
) {
    let key = tok.to_ascii_lowercase();
    if seen.insert(key) {
        tokens.push(tok.clone());
    }
    for alias in expand_character_aliases(&tok) {
        let akey = alias.to_ascii_lowercase();
        if seen.insert(akey) {
            tokens.push((*alias).to_string());
        }
    }
    if let Some(base_tok) = strip_skin_variant_suffix(&tok) {
        push_token_with_aliases(seen, tokens, base_tok);
    }
}

pub(super) fn collect_character_tokens(
    manifest: &Mod3dManifest,
    mod_root: &Path,
    mods_root: Option<&Path>,
) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut tokens = Vec::new();
    if let (Some(parent), Some(root)) = (mod_root.parent(), mods_root) {
        let parent_canon = parent.canonicalize().ok();
        let root_canon = root.canonicalize().ok();
        let is_grouped_parent = match (parent_canon.as_ref(), root_canon.as_ref()) {
            (Some(p), Some(r)) => p != r && p.starts_with(r),
            _ => parent != root,
        };
        if is_grouped_parent {
            if let Some(parent_name) = parent.file_name().and_then(|n| n.to_str()) {
                let stripped = strip_disabled_prefix_ci(parent_name);
                if let Some(tok) = extract_character_token(stripped) {
                    push_token_with_aliases(&mut seen, &mut tokens, tok);
                }
            }
            if let Some(grandparent) = parent.parent() {
                let gp_canon = grandparent.canonicalize().ok();
                let is_grouped_gp = match (gp_canon.as_ref(), root_canon.as_ref()) {
                    (Some(gp), Some(r)) => gp != r && gp.starts_with(r),
                    _ => grandparent != root,
                };
                if is_grouped_gp {
                    if let Some(gp_name) = grandparent.file_name().and_then(|n| n.to_str()) {
                        let stripped = strip_disabled_prefix_ci(gp_name);
                        if let Some(tok) = extract_character_token(stripped) {
                            push_token_with_aliases(&mut seen, &mut tokens, tok);
                        }
                    }
                }
            }
        }
    }
    for draw in &manifest.draws {
        if let Some(tok) = extract_character_token(&draw.section_name) {
            push_token_with_aliases(&mut seen, &mut tokens, tok);
        }
    }
    if let Some(folder_name) = mod_root.file_name().and_then(|n| n.to_str()) {
        let stripped = strip_disabled_prefix_ci(folder_name);
        if let Some(tok) = extract_character_token(stripped) {
            push_token_with_aliases(&mut seen, &mut tokens, tok);
        }
    }
    tokens
}

pub(in crate::modules::library::application) fn collect_mod_hashes(
    mod_root: &Path,
) -> BTreeSet<String> {
    collect_ini_hashes(mod_root, false)
}

pub(super) fn collect_face_hashes_from_mod(mod_root: &Path) -> BTreeSet<String> {
    collect_ini_hashes(mod_root, true)
}

fn collect_ini_hashes(mod_root: &Path, face_sections_only: bool) -> BTreeSet<String> {
    let mut hashes = BTreeSet::new();
    let Ok(inis) = list_ini_files(mod_root) else {
        return hashes;
    };
    for ini_path in inis {
        let Ok(doc) = read_ini_document(&ini_path) else {
            continue;
        };
        let mut in_target_section = !face_sections_only;
        for line in &doc.raw_lines {
            let trimmed = line.trim();
            if face_sections_only {
                if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.split(']').next()) {
                    let lower = section.to_ascii_lowercase();
                    in_target_section = (lower.starts_with("textureoverride")
                        || lower.starts_with("shaderoverride"))
                        && (lower.contains("face") || lower.contains("head"));
                    continue;
                }
            }
            if !in_target_section {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("hash") {
                    let h = v
                        .split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    if h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit()) {
                        hashes.insert(h);
                    }
                }
            }
        }
    }
    hashes
}

pub(in crate::modules::library::application) fn is_disabled_or_hidden_entry(name: &str) -> bool {
    crate::modules::workspace::api::domain::normalizer::is_disabled_folder(name)
        || name.starts_with('.')
}

pub(in crate::modules::library::application) fn strip_disabled_prefix_ci(name: &str) -> &str {
    name.strip_prefix("DISABLED ")
        .or_else(|| name.strip_prefix("disabled "))
        .unwrap_or(name)
}

pub(super) fn is_skipped_dir_name(name: &str) -> bool {
    is_disabled_or_hidden_entry(name) || name == "_converted"
}

pub(in crate::modules::library::application) fn is_cross_mod_skipped_dir_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with('.') || name == "_converted"
}

fn collect_candidate_dirs(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if is_skipped_dir_name(&name) {
            continue;
        }
        let path = entry.path();
        out.push(path.clone());
        collect_candidate_dirs(&path, depth + 1, out);
    }
}

fn json_contains_any_hash(value: &serde_json::Value, hashes: &BTreeSet<String>) -> bool {
    match value {
        serde_json::Value::String(s) => hashes.contains(&s.trim().to_ascii_lowercase()),
        serde_json::Value::Array(arr) => arr.iter().any(|v| json_contains_any_hash(v, hashes)),
        serde_json::Value::Object(map) => map.values().any(|v| json_contains_any_hash(v, hashes)),
        _ => false,
    }
}

pub(in crate::modules::library::application) fn find_matching_character_dir(
    root: &Path,
    mod_hashes: &BTreeSet<String>,
    char_tokens: &[String],
) -> Option<PathBuf> {
    let canonical_root = root.canonicalize().ok()?;
    let mut dirs = Vec::new();
    collect_candidate_dirs(&canonical_root, 1, &mut dirs);

    if !mod_hashes.is_empty() {
        for dir in &dirs {
            for meta_name in ["hash.json", "Metadata.json"] {
                let meta_path = dir.join(meta_name);
                if !meta_path.is_file() {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(&meta_path) {
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
                        if json_contains_any_hash(&json, mod_hashes) {
                            return Some(dir.clone());
                        }
                    }
                }
            }
        }
    }

    let lower_tokens: Vec<String> = char_tokens.iter().map(|t| t.to_ascii_lowercase()).collect();
    for dir in &dirs {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let norm: String = name
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if lower_tokens.iter().any(|tok| tok == &norm) {
            return Some(dir.clone());
        }
    }
    None
}

const PROP_FACE_REJECT_TOKENS: &[&str] = &[
    "pillow", "plush", "doll", "pet", "prop", "mask", "idle", "toy", "icon", "sticker", "sign",
    "weapon",
];

pub(super) fn is_prop_or_idle_face_name(name_lower: &str) -> bool {
    PROP_FACE_REJECT_TOKENS
        .iter()
        .any(|t| name_lower.contains(t))
}

pub(super) fn is_target_file_name(name_lower: &str, game_type: GameType) -> bool {
    if is_prop_or_idle_face_name(name_lower) {
        return false;
    }
    match game_type {
        GameType::Gimi | GameType::Zzmi => name_lower.contains("face"),
        GameType::Srmi | GameType::Himi => {
            name_lower.contains("face") || name_lower.contains("head")
        }
        GameType::Wwmi | GameType::Efmi => {
            name_lower.contains("component")
                || name_lower.contains("face")
                || name_lower.contains("head")
        }
    }
}

pub(super) fn is_part_file_name(
    name_lower: &str,
    game_type: GameType,
    part: BaseAssetPartKind,
) -> bool {
    match part {
        BaseAssetPartKind::FaceHead => is_target_file_name(name_lower, game_type),
        BaseAssetPartKind::Hair => {
            game_type == GameType::Srmi
                && name_lower.contains("hair")
                && !name_lower.contains("shadow")
        }
    }
}

pub(super) fn find_mod_diffuse_override_for_part(
    manifest: &Mod3dManifest,
    game_type: GameType,
    part: BaseAssetPartKind,
) -> Option<Mod3dTextureBinding> {
    manifest
        .textures
        .iter()
        .find(|tex| {
            tex.role == Mod3dTextureRole::Diffuse
                && is_part_file_name(&tex.rel_path.to_ascii_lowercase(), game_type, part)
        })
        .cloned()
}

pub(super) fn find_mod_diffuse_override(
    manifest: &Mod3dManifest,
    game_type: GameType,
) -> Option<Mod3dTextureBinding> {
    find_mod_diffuse_override_for_part(manifest, game_type, BaseAssetPartKind::FaceHead)
}

pub(super) fn find_asset_diffuse_for_part(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    part: BaseAssetPartKind,
) -> Option<Mod3dTextureBinding> {
    let entries = std::fs::read_dir(char_dir).ok()?;
    let mut best: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !lower.contains("diffuse") || !(lower.ends_with(".dds") || lower.ends_with(".png")) {
            continue;
        }
        let preferred = match part {
            BaseAssetPartKind::FaceHead => lower.contains("facehead") || lower.contains("heada"),
            BaseAssetPartKind::Hair => lower.contains("haira"),
        };
        if is_part_file_name(&lower, game_type, part) && (best.is_none() || preferred) {
            best = Some(entry.path());
        }
    }
    let (abs, clean_rel) = relative_contained_path(canonical_root, &best?)?;
    Some(Mod3dTextureBinding {
        role: Mod3dTextureRole::Diffuse,
        rel_path: format!("{prefix}{clean_rel}"),
        abs_path: abs.to_string_lossy().to_string(),
    })
}

pub(super) fn find_asset_diffuse(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
) -> Option<Mod3dTextureBinding> {
    find_asset_diffuse_for_part(
        canonical_root,
        char_dir,
        prefix,
        game_type,
        BaseAssetPartKind::FaceHead,
    )
}
