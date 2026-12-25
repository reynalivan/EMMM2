mod cache;
mod download;
mod frame_dump;
mod geometry;
mod matching;

pub use cache::{
    base_assets_cache_root, clear_base_assets_cache, get_base_assets_cache_stats,
    resolve_effective_base_assets_dir, BaseAssetsCacheStats,
};
pub use download::extract_gimi_fbx_paths_from_html;
pub use frame_dump::{import_face_from_frame_dump, FrameDumpImportResult};
pub use geometry::{parse_3dmigoto_text_dump_pair, parse_wwmi_fmt_and_convert_vb};
pub(in crate::modules::library::application) use matching::{
    collect_mod_hashes, extract_character_token, find_matching_character_dir,
    is_cross_mod_skipped_dir_name, push_token_with_aliases,
};

use super::types::{Mod3dFbxFaceFill, Mod3dManifest, Mod3dMeshDraw};
use crate::modules::games::api::domain::models::GameType;
use download::try_download_character_assets;
use geometry::{try_build_binary_draw, try_build_text_dump_draw, try_build_wwmi_component_draws};
use matching::{
    collect_character_tokens, find_mod_diffuse_override, game_slug, is_missing_target_part,
    is_skipped_dir_name, relative_contained_path,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const BASE_ASSET_PREFIX: &str = "baseasset::";
pub const CACHED_BASE_ASSET_PREFIX: &str = "cachedbaseasset::";
pub const CROSS_MOD_ASSET_PREFIX: &str = "crossmod::";

fn try_resolve_from_root(
    root: &Path,
    prefix: &str,
    mod_hashes: &BTreeSet<String>,
    char_tokens: &[String],
    game_type: GameType,
    app_data_dir: &Path,
    manifest: &Mod3dManifest,
) -> Vec<Mod3dMeshDraw> {
    let Ok(canonical_root) = root.canonicalize() else {
        return Vec::new();
    };
    let Some(char_dir) = find_matching_character_dir(&canonical_root, mod_hashes, char_tokens)
    else {
        return Vec::new();
    };
    if matches!(game_type, GameType::Wwmi | GameType::Efmi) {
        let component_draws = try_build_wwmi_component_draws(
            &canonical_root,
            &char_dir,
            prefix,
            app_data_dir,
            manifest,
        );
        if !component_draws.is_empty() {
            return component_draws;
        }
    }
    try_build_binary_draw(&canonical_root, &char_dir, prefix, game_type, manifest)
        .or_else(|| {
            try_build_text_dump_draw(
                &canonical_root,
                &char_dir,
                prefix,
                game_type,
                app_data_dir,
                manifest,
            )
        })
        .into_iter()
        .collect()
}

fn infer_gimi_archetype(char_tokens: &[String]) -> &'static str {
    const LOLI: &[&str] = &[
        "aino",
        "klee",
        "qiqi",
        "diona",
        "sayu",
        "nahida",
        "yaoyao",
        "sigewinne",
        "kachina",
        "iansan",
        "dori",
    ];
    const LADY: &[&str] = &[
        "arlecchino",
        "columbina",
        "chiori",
        "clorinde",
        "navia",
        "xianyun",
        "xilonen",
        "chasca",
        "mavuika",
        "escoffier",
        "skirk",
        "lauma",
        "nefer",
        "eula",
        "raiden",
        "raidenshogun",
        "yelan",
        "yaemiko",
        "yae",
        "shenhe",
        "beidou",
        "jean",
        "lisa",
        "ningguang",
        "rosaria",
        "sara",
        "candace",
        "dehya",
        "emilie",
        "varesa",
    ];
    const BOY: &[&str] = &[
        "albedo",
        "travelerboy",
        "aether",
        "playerboy",
        "kinich",
        "ororon",
        "gaming",
        "freminet",
        "lyney",
        "mika",
        "kazuha",
        "xiao",
        "venti",
        "xingqiu",
        "chongyun",
        "bennett",
        "razor",
        "gorou",
        "heizou",
        "tighnari",
        "cyno",
        "wanderer",
        "scaramouche",
        "sethos",
        "dahlia",
    ];
    const MALE: &[&str] = &[
        "neuvillette",
        "wriothesley",
        "ifa",
        "flins",
        "varka",
        "zhongli",
        "diluc",
        "kaeya",
        "tartaglia",
        "childe",
        "itto",
        "ayato",
        "alhaitham",
        "baizhu",
        "kaveh",
    ];
    for tok in char_tokens {
        let lower = tok.to_ascii_lowercase();
        if LOLI.contains(&lower.as_str()) {
            return "loli";
        }
        if LADY.contains(&lower.as_str()) {
            return "lady";
        }
        if BOY.contains(&lower.as_str()) {
            return "boy";
        }
        if MALE.contains(&lower.as_str()) {
            return "male";
        }
    }
    "girl"
}

/// Finds a cached Genshin `.fbx` template in `canonical_root` whose body archetype best matches
/// `char_tokens`. Genshin faces of the same archetype share the standardized `Face_Diffuse` UV map,
/// letting newer characters (without a dedicated `GI-Assets` `.fbx`) render their real `FaceDiffuse.dds`.
fn find_fallback_template_fbx(canonical_root: &Path, char_tokens: &[String]) -> Option<PathBuf> {
    let preferred = infer_gimi_archetype(char_tokens);
    let preferred_tag = format!("_{preferred}_");
    let mut best: Option<(u8, PathBuf)> = None;
    let Ok(entries) = std::fs::read_dir(canonical_root) else {
        return None;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let dir_path = entry.path();
        let mut sub_dirs = vec![dir_path.clone()];
        let default_sub = dir_path.join("Default");
        if default_sub.is_dir() {
            sub_dirs.push(default_sub);
        }
        for sub in sub_dirs {
            let Ok(files) = std::fs::read_dir(&sub) else {
                continue;
            };
            for file in files.flatten() {
                let Ok(fft) = file.file_type() else {
                    continue;
                };
                if fft.is_symlink() || !fft.is_file() {
                    continue;
                }
                let lower = file.file_name().to_string_lossy().to_ascii_lowercase();
                if !lower.ends_with(".fbx") {
                    continue;
                }
                let is_cutscene = lower.starts_with("cs_");
                let mut score: u8 = if lower.contains(&preferred_tag) {
                    100
                } else if (preferred == "loli" && lower.contains("_girl_"))
                    || (preferred == "girl" && lower.contains("_lady_"))
                    || (preferred == "lady" && lower.contains("_girl_"))
                    || (preferred == "male" && lower.contains("_boy_"))
                    || (preferred == "boy" && lower.contains("_male_"))
                {
                    60
                } else if lower.contains("_girl_") || lower.contains("_lady_") {
                    40
                } else {
                    20
                };
                if !is_cutscene {
                    score = score.saturating_add(10);
                }
                if best
                    .as_ref()
                    .is_none_or(|(best_score, _)| score > *best_score)
                {
                    best = Some((score, file.path()));
                }
            }
        }
    }
    best.map(|(_, path)| path)
}

fn try_find_fbx_face_in_root(
    mod_root: &Path,
    root: &Path,
    prefix: &str,
    mod_hashes: &BTreeSet<String>,
    char_tokens: &[String],
    game_type: GameType,
    manifest: &Mod3dManifest,
) -> Option<Mod3dFbxFaceFill> {
    let canonical_root = root.canonicalize().ok()?;
    let char_dir = find_matching_character_dir(&canonical_root, mod_hashes, char_tokens);
    let mut fbx_path: Option<PathBuf> = None;
    let mut diffuse_path: Option<PathBuf> = None;
    if let Some(ref cdir) = char_dir {
        let mut candidate_dirs = vec![cdir.clone()];
        let default_sub = cdir.join("Default");
        if default_sub.is_dir() {
            candidate_dirs.push(default_sub);
        }
        for dir in candidate_dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() || !ft.is_file() {
                    continue;
                }
                let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if lower.ends_with(".fbx") {
                    let replace = fbx_path.as_ref().is_none_or(|prev| {
                        let prev_cs = prev
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.to_ascii_lowercase().starts_with("cs_"));
                        prev_cs && !lower.starts_with("cs_")
                    });
                    if replace {
                        fbx_path = Some(entry.path());
                    }
                } else if lower.contains("face")
                    && lower.contains("diffuse")
                    && (lower.ends_with(".png") || lower.ends_with(".dds"))
                    && diffuse_path.is_none()
                {
                    diffuse_path = Some(entry.path());
                }
            }
            if fbx_path.is_some() {
                break;
            }
        }
    }

    let sidecar_face = crate::modules::library::application::glossy_skin::GLOSSY_FACE_SIDECAR_DDS;
    let diffuse_rel_path = if mod_root.join(sidecar_face).is_file() {
        Some(sidecar_face.to_string())
    } else if let Some(mod_diffuse) = find_mod_diffuse_override(manifest, game_type) {
        Some(mod_diffuse.rel_path)
    } else if let Some(diff) = diffuse_path {
        relative_contained_path(&canonical_root, &diff).map(|(_, clean)| format!("{prefix}{clean}"))
    } else {
        None
    };

    // Newer characters (e.g. Aino, Columbina, Chiori, Arlecchino) often only have FaceDiffuse.dds
    // without a dedicated GI-Assets `.fbx`; reuse a cached archetype template `.fbx` with their real diffuse.
    let resolved_fbx = match fbx_path {
        Some(path) => path,
        None if diffuse_rel_path.is_some() => {
            find_fallback_template_fbx(&canonical_root, char_tokens)?
        }
        None => return None,
    };
    let (_, fbx_clean) = relative_contained_path(&canonical_root, &resolved_fbx)?;

    let character_name = char_dir
        .as_ref()
        .and_then(|dir| dir.file_name())
        .and_then(|n| n.to_str())
        .or_else(|| char_tokens.first().map(String::as_str))
        .unwrap_or("Character")
        .to_string();
    Some(Mod3dFbxFaceFill {
        fbx_rel_path: format!("{prefix}{fbx_clean}"),
        diffuse_rel_path,
        character_name,
    })
}

fn try_cross_mod_face_reuse(
    mod_root: &Path,
    mods_root: &Path,
    char_tokens: &[String],
    game_type: GameType,
    app_data_dir: &Path,
    manifest: &Mod3dManifest,
) -> Option<Mod3dMeshDraw> {
    let canonical_mods_root = mods_root.canonicalize().ok()?;
    let canonical_mod_root = mod_root.canonicalize().ok()?;
    let sibling_parent = canonical_mod_root.parent()?;
    if !sibling_parent.starts_with(&canonical_mods_root) {
        return None;
    }
    let grouped_by_character = sibling_parent != canonical_mods_root;

    let entries = std::fs::read_dir(sibling_parent).ok()?;
    let lower_tokens: Vec<String> = char_tokens.iter().map(|t| t.to_ascii_lowercase()).collect();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().to_string();
        if is_cross_mod_skipped_dir_name(&dir_name) {
            continue;
        }
        let Ok(sibling_path) = entry.path().canonicalize() else {
            continue;
        };
        if sibling_path == canonical_mod_root || !sibling_path.starts_with(&canonical_mods_root) {
            continue;
        }
        if !grouped_by_character && !lower_tokens.is_empty() {
            let norm_dir: String = dir_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            if !lower_tokens.iter().any(|tok| norm_dir.contains(tok)) {
                continue;
            }
        }
        let mut scan_dirs = vec![sibling_path.clone()];
        if let Ok(subs) = std::fs::read_dir(&sibling_path) {
            for sub in subs.flatten() {
                if sub.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) {
                    let sub_name = sub.file_name().to_string_lossy().to_string();
                    if !is_skipped_dir_name(&sub_name) {
                        if let Ok(sub_canon) = sub.path().canonicalize() {
                            if sub_canon.starts_with(&canonical_mods_root) {
                                scan_dirs.push(sub_canon);
                            }
                        }
                    }
                }
            }
        }
        for candidate_dir in scan_dirs {
            if let Some(draw) = try_build_binary_draw(
                &canonical_mods_root,
                &candidate_dir,
                CROSS_MOD_ASSET_PREFIX,
                game_type,
                manifest,
            )
            .or_else(|| {
                try_build_text_dump_draw(
                    &canonical_mods_root,
                    &candidate_dir,
                    CROSS_MOD_ASSET_PREFIX,
                    game_type,
                    app_data_dir,
                    manifest,
                )
            }) {
                return Some(draw);
            }
        }
    }
    None
}

/// Augments a resolved 3D manifest with a missing vanilla Face/Head mesh from:
/// 1) Local read-only Base Assets folder (`baseasset::`)
/// 2) Cached downloads / imported FrameAnalysis assets (`cachedbaseasset::`)
/// 3) 0-click Cross-Mod Face Reuse from sibling mods (`crossmod::`)
/// 4) Opt-in selective on-demand download (`SRMI` & `WWMI` only)
pub fn augment_manifest_with_base_assets(
    manifest: &mut Mod3dManifest,
    mod_root: &Path,
    mods_root: Option<&Path>,
    game_type: GameType,
    app_data_dir: &Path,
    local_base_assets_dir: Option<&Path>,
    auto_download: bool,
) {
    if !is_missing_target_part(manifest, game_type) {
        return;
    }

    let char_tokens = collect_character_tokens(manifest, mod_root, mods_root);
    let mod_hashes = collect_mod_hashes(mod_root);

    if let Some(local_root) = local_base_assets_dir {
        let draws = try_resolve_from_root(
            local_root,
            BASE_ASSET_PREFIX,
            &mod_hashes,
            &char_tokens,
            game_type,
            app_data_dir,
            manifest,
        );
        if !draws.is_empty() {
            manifest.draws.extend(draws);
            return;
        }
    }

    if let Some(slug) = game_slug(game_type) {
        let game_cache_dir = base_assets_cache_root(app_data_dir).join(slug);
        if game_cache_dir.is_dir() {
            let cached_prefix = format!("{CACHED_BASE_ASSET_PREFIX}{slug}/");
            let draws = try_resolve_from_root(
                &game_cache_dir,
                &cached_prefix,
                &mod_hashes,
                &char_tokens,
                game_type,
                app_data_dir,
                manifest,
            );
            if !draws.is_empty() {
                manifest.draws.extend(draws);
                return;
            }
        }
    }

    if let Some(root) = mods_root {
        if let Some(draw) = try_cross_mod_face_reuse(
            mod_root,
            root,
            &char_tokens,
            game_type,
            app_data_dir,
            manifest,
        ) {
            manifest.draws.push(draw);
            return;
        }
    }

    if game_type == GameType::Gimi {
        if let Some(local_root) = local_base_assets_dir {
            if let Some(fbx) = try_find_fbx_face_in_root(
                mod_root,
                local_root,
                BASE_ASSET_PREFIX,
                &mod_hashes,
                &char_tokens,
                game_type,
                manifest,
            ) {
                manifest.fallback_face_fbx = Some(fbx);
                return;
            }
        }
        if let Some(slug) = game_slug(game_type) {
            let game_cache_dir = base_assets_cache_root(app_data_dir).join(slug);
            if game_cache_dir.is_dir() {
                let cached_prefix = format!("{CACHED_BASE_ASSET_PREFIX}{slug}/");
                if let Some(fbx) = try_find_fbx_face_in_root(
                    mod_root,
                    &game_cache_dir,
                    &cached_prefix,
                    &mod_hashes,
                    &char_tokens,
                    game_type,
                    manifest,
                ) {
                    manifest.fallback_face_fbx = Some(fbx);
                    return;
                }
            }
        }
    }

    if auto_download {
        match try_download_character_assets(game_type, app_data_dir, &char_tokens) {
            Ok(true) => {
                if let Some(slug) = game_slug(game_type) {
                    let game_cache_dir = base_assets_cache_root(app_data_dir).join(slug);
                    let cached_prefix = format!("{CACHED_BASE_ASSET_PREFIX}{slug}/");
                    let draws = try_resolve_from_root(
                        &game_cache_dir,
                        &cached_prefix,
                        &mod_hashes,
                        &char_tokens,
                        game_type,
                        app_data_dir,
                        manifest,
                    );
                    if !draws.is_empty() {
                        manifest.draws.extend(draws);
                        return;
                    }
                    if game_type == GameType::Gimi {
                        manifest.fallback_face_fbx = try_find_fbx_face_in_root(
                            mod_root,
                            &game_cache_dir,
                            &cached_prefix,
                            &mod_hashes,
                            &char_tokens,
                            game_type,
                            manifest,
                        );
                    }
                }
            }
            Ok(false) => {}
            Err(err) => {
                if err.to_ascii_lowercase().contains("rate limit") {
                    manifest.warnings.push(
                        "GitHub rate limit reached — wait and retry, or select a local Base Assets folder in Settings > Integrations."
                            .to_string(),
                    );
                } else {
                    manifest
                        .warnings
                        .push(format!("Base asset auto-download skipped: {err}"));
                }
            }
        }
    }
}

/// Explicit 1-click download of a character's vanilla Face/Head assets (FBX/PNG/DDS + `hash.json`),
/// bypassing the `mod_3d_auto_download_base_assets` setting.
pub fn download_character_face_assets(
    mod_root: &Path,
    mods_root: Option<&Path>,
    game_type: GameType,
    app_data_dir: &Path,
) -> Result<bool, String> {
    let char_tokens = if let Ok(manifest) = super::resolve_mod_3d_manifest(mod_root, game_type) {
        collect_character_tokens(&manifest, mod_root, mods_root)
    } else {
        let mut seen = BTreeSet::new();
        let mut tokens = Vec::new();
        for dir in [mod_root.parent(), Some(mod_root)].into_iter().flatten() {
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                let stripped = name
                    .strip_prefix("DISABLED ")
                    .or_else(|| name.strip_prefix("disabled "))
                    .unwrap_or(name);
                if let Some(tok) = extract_character_token(stripped) {
                    push_token_with_aliases(&mut seen, &mut tokens, tok);
                }
            }
        }
        tokens
    };
    if char_tokens.is_empty() {
        return Ok(false);
    }
    let downloaded = try_download_character_assets(game_type, app_data_dir, &char_tokens)?;
    if downloaded {
        if let Some(slug) = game_slug(game_type) {
            let game_cache_dir = base_assets_cache_root(app_data_dir).join(slug);
            crate::modules::library::application::glossy_skin::face_sync::ensure_cached_face_hash_json(
                &game_cache_dir,
                game_type,
                &char_tokens,
            );
        }
    }
    Ok(downloaded)
}

#[cfg(test)]
mod tests;
