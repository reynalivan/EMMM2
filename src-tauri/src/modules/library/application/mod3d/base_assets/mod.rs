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
    is_cross_mod_skipped_dir_name, is_disabled_or_hidden_entry, push_token_with_aliases,
    strip_disabled_prefix_ci,
};

use super::head_anchor::solve_head_anchor;
use super::types::{Mod3dFbxFaceFill, Mod3dManifest, Mod3dMeshDraw};
use crate::modules::games::api::domain::models::GameType;
use download::try_download_character_assets;
use geometry::{
    probe_efmi_vb0_bounds, try_build_binary_draws, try_build_binary_draws_for_part,
    try_build_efmi_template_face_draws_in_dir, try_build_text_dump_draws_for_part,
    try_build_wwmi_component_draws,
};
use matching::{
    collect_character_tokens, find_asset_diffuse, find_mod_diffuse_override, game_slug,
    is_missing_srmi_hair, is_missing_target_part, is_skipped_dir_name, relative_contained_path,
    BaseAssetPartKind,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const BASE_ASSET_PREFIX: &str = "baseasset::";
pub const CACHED_BASE_ASSET_PREFIX: &str = "cachedbaseasset::";
pub const CROSS_MOD_ASSET_PREFIX: &str = "crossmod::";

#[allow(clippy::too_many_arguments)]
fn try_resolve_from_root(
    root: &Path,
    prefix: &str,
    mod_hashes: &BTreeSet<String>,
    char_tokens: &[String],
    game_type: GameType,
    app_data_dir: &Path,
    manifest: &Mod3dManifest,
    part: BaseAssetPartKind,
) -> Vec<Mod3dMeshDraw> {
    let Ok(canonical_root) = root.canonicalize() else {
        return Vec::new();
    };
    let Some(char_dir) = find_matching_character_dir(&canonical_root, mod_hashes, char_tokens)
    else {
        return Vec::new();
    };
    if part == BaseAssetPartKind::FaceHead && matches!(game_type, GameType::Wwmi | GameType::Efmi) {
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
    let id_prefix = match part {
        BaseAssetPartKind::FaceHead => "baseasset-fill",
        BaseAssetPartKind::Hair => "baseasset-hair",
    };
    let binary = try_build_binary_draws_for_part(
        &canonical_root,
        &char_dir,
        prefix,
        game_type,
        manifest,
        None,
        id_prefix,
        part,
    );
    if !binary.is_empty() {
        return binary;
    }
    try_build_text_dump_draws_for_part(
        &canonical_root,
        &char_dir,
        prefix,
        game_type,
        app_data_dir,
        manifest,
        part,
    )
}

pub(super) fn infer_gimi_archetype(char_tokens: &[String]) -> &'static str {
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
        "clorinde",
        "navia",
        "xianyun",
        "xilonen",
        "chasca",
        "mavuika",
        "escoffier",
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

/// Canonical Genshin 4.x+ (Fontaine/Natlan/Nod-Krai) characters using the updated Face_Diffuse
/// UV atlas (`Face_Eye` centered around U=0.55) instead of the classic 1.0–3.x atlas (`U=0.43`).
const MODERN_4X_GIMI_CHARS: &[&str] = &[
    "arlecchino",
    "clorinde",
    "chiori",
    "chevreuse",
    "columbina",
    "aino",
    "navia",
    "furina",
    "neuvillette",
    "wriothesley",
    "xianyun",
    "gaming",
    "sigewinne",
    "emilie",
    "mualani",
    "kinich",
    "kachina",
    "xilonen",
    "chasca",
    "ororon",
    "mavuika",
    "citlali",
    "lanyan",
    "mizuki",
    "varesa",
    "iansan",
    "escoffier",
    "ifa",
    "skirk",
    "jahoda",
    "dahlia",
    "lauma",
    "flins",
    "nefer",
    "varka",
];

fn is_modern_4x_gimi_char(char_tokens: &[String]) -> bool {
    char_tokens
        .iter()
        .any(|tok| MODERN_4X_GIMI_CHARS.contains(&tok.to_ascii_lowercase().as_str()))
}

fn is_modern_4x_fbx_filename(lower: &str) -> bool {
    MODERN_4X_GIMI_CHARS.iter().any(|tag| lower.contains(tag))
}

/// Finds a cached Genshin `.fbx` template in `canonical_root` whose Face UV generation (4.x+ vs
/// classic 1.x–3.x) and body archetype best match `char_tokens`. Matching UV generation ensures
/// irises land on the eye submesh rather than white sclera, while the frontend neck-anchored
/// alignment scales/positions cross-archetype templates cleanly onto the character's head cavity.
fn find_fallback_template_fbx(canonical_root: &Path, char_tokens: &[String]) -> Option<PathBuf> {
    let preferred = infer_gimi_archetype(char_tokens);
    let preferred_tag = format!("_{preferred}_");
    let wants_modern_uv = is_modern_4x_gimi_char(char_tokens);
    let mut best: Option<(u16, PathBuf)> = None;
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
                if !lower.ends_with(".fbx") || lower.contains("_kanban") {
                    continue;
                }
                let is_cutscene = lower.starts_with("cs_");
                let fbx_is_modern = is_modern_4x_fbx_filename(&lower);
                // Prioritize exact body archetype first so tall Lady skulls never protrude above Girl hair domes;
                // use UV generation (4.x+ vs classic) to break ties among same-archetype templates.
                let arch_score: u16 = if lower.contains(&preferred_tag) {
                    160
                } else if (preferred == "loli" && lower.contains("_girl_"))
                    || (preferred == "girl" && lower.contains("_lady_"))
                    || (preferred == "lady" && lower.contains("_girl_"))
                    || (preferred == "male" && lower.contains("_boy_"))
                    || (preferred == "boy" && lower.contains("_male_"))
                {
                    90
                } else if lower.contains("_girl_") || lower.contains("_lady_") {
                    50
                } else {
                    10
                };
                let uv_bonus: u16 = if fbx_is_modern == wants_modern_uv {
                    40
                } else {
                    0
                };
                let mut score: u16 = arch_score + uv_bonus;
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

#[allow(clippy::too_many_arguments)]
fn try_find_fbx_face_in_root(
    mod_root: &Path,
    root: &Path,
    prefix: &str,
    mod_hashes: &BTreeSet<String>,
    char_tokens: &[String],
    game_type: GameType,
    manifest: &Mod3dManifest,
    allow_template_fallback: bool,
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
                    // Reject posed gacha splash-art `*_Kanban.fbx` (e.g. `Varesa_Kanban.fbx` whose
                    // posed head floats above her gameplay horns!).
                    if lower.contains("_kanban") {
                        continue;
                    }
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
    // Consume canonical `ModProfile::own_face_diffuse_rel` universally across ALL games
    // (covers named `*Face*Diffuse*.dds`, GIMI 4.x/5.x swapped-slot sRGB `*Face*NormalMap.dds`,
    // SRMI/ZZMI/EFMI own faces, and falls back to `.png` face diffuses on disk if present).
    let disk_mod_face =
        crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type)
            .ok()
            .and_then(|p| p.own_face_diffuse_rel.clone())
            .or_else(|| {
                if game_type != GameType::Gimi {
                    return None;
                }
                let canon_mod = mod_root.canonicalize().ok()?;
                let mut best: Option<(usize, String)> = None;
                for f in std::fs::read_dir(&canon_mod).ok()?.flatten() {
                    if !f.file_type().ok().is_some_and(|t| t.is_file()) {
                        continue;
                    }
                    let lower = f.file_name().to_string_lossy().to_ascii_lowercase();
                    if lower.contains("face")
                        && lower.contains("diffuse")
                        && lower.ends_with(".png")
                    {
                        if let Some((_, rel)) = relative_contained_path(&canon_mod, &f.path()) {
                            let len = lower.len();
                            if best.as_ref().is_none_or(|(blen, _)| len < *blen) {
                                best = Some((len, rel));
                            }
                        }
                    }
                }
                best.map(|(_, rel)| rel)
            });
    let diffuse_rel_path = if mod_root.join(sidecar_face).is_file() {
        Some(sidecar_face.to_string())
    } else if let Some(mod_diffuse) = find_mod_diffuse_override(manifest, game_type) {
        Some(mod_diffuse.rel_path)
    } else if let Some(rel) = disk_mod_face {
        Some(rel)
    } else if let Some(diff) = diffuse_path {
        relative_contained_path(&canonical_root, &diff).map(|(_, clean)| format!("{prefix}{clean}"))
    } else {
        None
    };

    // Newer characters (e.g. Aino, Columbina, Chiori, Arlecchino) often only have FaceDiffuse.dds
    // without a dedicated GI-Assets `.fbx`; reuse a cached archetype template `.fbx` ONLY when
    // `allow_template_fallback` is true (so exact character FBX downloads like Klee/Nahida/Qiqi run first!).
    let resolved_fbx = match fbx_path {
        Some(path) => path,
        None if allow_template_fallback && diffuse_rel_path.is_some() => {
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

fn try_cross_mod_part_reuse(
    mod_root: &Path,
    mods_root: &Path,
    char_tokens: &[String],
    game_type: GameType,
    app_data_dir: &Path,
    manifest: &Mod3dManifest,
    part: BaseAssetPartKind,
) -> Vec<Mod3dMeshDraw> {
    let Ok(canonical_mods_root) = mods_root.canonicalize() else {
        return Vec::new();
    };
    let Ok(canonical_mod_root) = mod_root.canonicalize() else {
        return Vec::new();
    };
    let Ok(rel_from_mods) = canonical_mod_root.strip_prefix(&canonical_mods_root) else {
        return Vec::new();
    };
    let mut comps = rel_from_mods.components();
    let Some(first_comp) = comps.next() else {
        return Vec::new();
    };
    let grouped_by_character = comps.next().is_some();
    let lower_tokens: Vec<String> = char_tokens.iter().map(|t| t.to_ascii_lowercase()).collect();

    // Candidate parent containers: direct character folder (when grouped) + top-level mods_root
    // (covers sibling `DISABLED <char>/` or `SkinSelectImpact/<char>/` folders on SRMI/ZZMI).
    let mut parent_roots: Vec<(PathBuf, bool)> = Vec::new();
    if grouped_by_character {
        parent_roots.push((canonical_mods_root.join(first_comp), true));
    }
    parent_roots.push((canonical_mods_root.clone(), false));
    let ssi = canonical_mods_root.join("SkinSelectImpact");
    if ssi.is_dir() {
        parent_roots.push((ssi, false));
    }

    let id_prefix = match part {
        BaseAssetPartKind::FaceHead => "baseasset-crossmod",
        BaseAssetPartKind::Hair => "baseasset-crossmod-hair",
    };

    for (sibling_parent, is_grouped) in parent_roots {
        let Ok(entries) = std::fs::read_dir(&sibling_parent) else {
            continue;
        };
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
            if sibling_path == canonical_mod_root || !sibling_path.starts_with(&canonical_mods_root)
            {
                continue;
            }
            if !is_grouped && !lower_tokens.is_empty() {
                let norm_dir: String = strip_disabled_prefix_ci(&dir_name)
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .collect::<String>()
                    .to_ascii_lowercase();
                if !lower_tokens.iter().any(|tok| norm_dir.contains(tok)) {
                    continue;
                }
            }
            // Scan up to 2 levels deep inside sibling character/mod folder (e.g. `<mod>/0Default/`).
            let mut scan_dirs = vec![sibling_path.clone()];
            if let Ok(subs) = std::fs::read_dir(&sibling_path) {
                for sub in subs.flatten() {
                    if sub.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) {
                        let sub_name = sub.file_name().to_string_lossy().to_string();
                        if !is_cross_mod_skipped_dir_name(&sub_name) {
                            if let Ok(sub_canon) = sub.path().canonicalize() {
                                if sub_canon != canonical_mod_root
                                    && sub_canon.starts_with(&canonical_mods_root)
                                {
                                    scan_dirs.push(sub_canon.clone());
                                    if let Ok(subs2) = std::fs::read_dir(&sub_canon) {
                                        for sub2 in subs2.flatten() {
                                            if sub2
                                                .file_type()
                                                .is_ok_and(|t| t.is_dir() && !t.is_symlink())
                                            {
                                                let s2_name =
                                                    sub2.file_name().to_string_lossy().to_string();
                                                if !is_skipped_dir_name(&s2_name) {
                                                    if let Ok(s2_canon) = sub2.path().canonicalize()
                                                    {
                                                        if s2_canon
                                                            .starts_with(&canonical_mods_root)
                                                        {
                                                            scan_dirs.push(s2_canon);
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let draw_matches_character = |draws: &[Mod3dMeshDraw]| -> bool {
                if part != BaseAssetPartKind::FaceHead || lower_tokens.is_empty() {
                    return true;
                }
                // Reject cross-character crossover faces (`HyacineFacePosition.buf` inside
                // `Barbara/DISABLED barbaraHyacine...`) whose VB stem names a foreign character.
                draws.iter().all(|d| {
                    let Some(vb) = d.vertex_buffer.as_ref() else {
                        return true;
                    };
                    let base = vb
                        .rel_path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&vb.rel_path)
                        .to_ascii_lowercase();
                    let norm_base: String =
                        base.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                    let stem = norm_base
                        .split("face")
                        .next()
                        .or_else(|| norm_base.split("head").next())
                        .unwrap_or(&norm_base);
                    stem.len() < 3
                        || stem.chars().all(|c| c.is_ascii_hexdigit())
                        || lower_tokens
                            .iter()
                            .any(|tok| norm_base.contains(tok) || stem.contains(tok))
                })
            };
            for candidate_dir in scan_dirs {
                let binary = try_build_binary_draws_for_part(
                    &canonical_mods_root,
                    &candidate_dir,
                    CROSS_MOD_ASSET_PREFIX,
                    game_type,
                    manifest,
                    None,
                    id_prefix,
                    part,
                );
                if !binary.is_empty() && draw_matches_character(&binary) {
                    return binary;
                }
                let txt = try_build_text_dump_draws_for_part(
                    &canonical_mods_root,
                    &candidate_dir,
                    CROSS_MOD_ASSET_PREFIX,
                    game_type,
                    app_data_dir,
                    manifest,
                    part,
                );
                if !txt.is_empty() && draw_matches_character(&txt) {
                    return txt;
                }
            }
        }
    }
    Vec::new()
}

/// Standard ZZZ (`ZZMI`) characters share a unified Face UV atlas (`FaceA` skin + `FaceB` brows +
/// `FaceC` irises) while `ZZ-Model-Importer-Assets` provides `<Char>FaceADiffuse.dds` without a
/// Face mesh. Pairs THIS character's real `FaceADiffuse.dds` with any reusable ZZZ Face mesh
/// found in `mods_root` or `base_assets_cache` (aligned onto the character's head cavity in TS).
fn try_zzmi_template_face_draws(
    mods_root: Option<&Path>,
    local_base_assets_dir: Option<&Path>,
    app_data_dir: &Path,
    mod_hashes: &BTreeSet<String>,
    char_tokens: &[String],
    manifest: &Mod3dManifest,
) -> Vec<Mod3dMeshDraw> {
    // 1. Resolve THIS character's real `FaceADiffuse.dds` (mod override -> local -> cached ZZMI).
    let mut face_tex = find_mod_diffuse_override(manifest, GameType::Zzmi);
    if face_tex.is_none() {
        if let Some(local_root) = local_base_assets_dir {
            if let Ok(canon) = local_root.canonicalize() {
                if let Some(cdir) = find_matching_character_dir(&canon, mod_hashes, char_tokens) {
                    face_tex = find_asset_diffuse(&canon, &cdir, BASE_ASSET_PREFIX, GameType::Zzmi);
                }
            }
        }
    }
    if face_tex.is_none() {
        let game_cache_dir = base_assets_cache_root(app_data_dir).join("zzmi");
        if let Ok(canon) = game_cache_dir.canonicalize() {
            if let Some(cdir) = find_matching_character_dir(&canon, mod_hashes, char_tokens) {
                face_tex = find_asset_diffuse(
                    &canon,
                    &cdir,
                    &format!("{CACHED_BASE_ASSET_PREFIX}zzmi/"),
                    GameType::Zzmi,
                );
            }
        }
    }
    let Some(diffuse) = face_tex else {
        return Vec::new();
    };
    let tex_slice = [diffuse];

    // 2. Find any ZZZ Face binary mesh (`*FacePosition.buf` + `*Face*.ib`) in cache or `mods_root`.
    let scan_root_for_template = |root: &Path, prefix: &str| -> Vec<Mod3dMeshDraw> {
        let Ok(canon_root) = root.canonicalize() else {
            return Vec::new();
        };
        let mut queue = std::collections::VecDeque::from([(canon_root.clone(), 0_usize)]);
        let mut checked = 0_usize;
        while let Some((dir, depth)) = queue.pop_front() {
            if checked > 2500 {
                break;
            }
            checked += 1;
            let draws = try_build_binary_draws(
                &canon_root,
                &dir,
                prefix,
                GameType::Zzmi,
                manifest,
                Some(&tex_slice),
                "baseasset-zzmi-template",
            );
            if !draws.is_empty() {
                return draws;
            }
            if depth >= 3 {
                continue;
            }
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    if entry
                        .file_type()
                        .is_ok_and(|t| t.is_dir() && !t.is_symlink())
                    {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if !is_cross_mod_skipped_dir_name(&name) {
                            queue.push_back((entry.path(), depth + 1));
                        }
                    }
                }
            }
        }
        Vec::new()
    };

    let cache_dir = base_assets_cache_root(app_data_dir).join("zzmi");
    if cache_dir.is_dir() {
        let draws = scan_root_for_template(&cache_dir, &format!("{CACHED_BASE_ASSET_PREFIX}zzmi/"));
        if !draws.is_empty() {
            return draws;
        }
    }
    if let Some(mroot) = mods_root {
        let draws = scan_root_for_template(mroot, CROSS_MOD_ASSET_PREFIX);
        if !draws.is_empty() {
            return draws;
        }
    }
    Vec::new()
}

/// Detects whether an EFMI mod already ships its own anterior eye plane (`Chen Qianyu Component3`:
/// ~208 verts at eye height `Y=1.50..1.52, Z>=0.04`) so the EFMI template face only injects the
/// face skin shell without duplicating eyes on top of the mod's eyes.
fn efmi_mod_has_own_eye_mesh(
    manifest: &Mod3dManifest,
    mod_root: &Path,
    head_anchor: Option<super::types::Mod3dHeadAnchor>,
) -> bool {
    let Some(anchor) = head_anchor else {
        return false;
    };
    let eye_lo = anchor.neck_center[1] + 0.04;
    let eye_hi = anchor.crown_y - 0.02;
    for draw in &manifest.draws {
        let Some(ref vb) = draw.vertex_buffer else {
            continue;
        };
        if vb.rel_path.starts_with(BASE_ASSET_PREFIX)
            || vb.rel_path.starts_with(CACHED_BASE_ASSET_PREFIX)
            || vb.rel_path.starts_with(CROSS_MOD_ASSET_PREFIX)
        {
            continue;
        }
        let stride = vb.stride.unwrap_or(16) as usize;
        let path = mod_root.join(&vb.rel_path);
        let Some((vcount, min, max)) = probe_efmi_vb0_bounds(&path, stride) else {
            continue;
        };
        let sy = max[1] - min[1];
        let sx = max[0] - min[0];
        if (40..=600).contains(&vcount)
            && (0.012..=0.075).contains(&sy)
            && (0.045..=0.14).contains(&sx)
            && min[1] >= eye_lo
            && max[1] <= eye_hi
            && max[2] >= 0.04
        {
            return true;
        }
    }
    false
}

/// Endfield (`EFMI`) female characters share a compatible anime face topology (`Component1` face
/// shell + optional `Component5` eye plane). When an EFMI mod omits the vanilla face (`Ardelia`,
/// `Chen Qianyu`, `Gilberta`), reuse a clean EFMI face template from local/cached base assets or
/// a sibling EFMI mod (`Perlica`) and align it onto `head_anchor` in frontend `placeFaceMeshes`.
fn try_efmi_template_face_draws(
    mod_root: &Path,
    mods_root: Option<&Path>,
    local_base_assets_dir: Option<&Path>,
    app_data_dir: &Path,
    include_eyes: bool,
) -> Vec<Mod3dMeshDraw> {
    let canon_self = mod_root.canonicalize().ok();
    let scan_root = |root: &Path, prefix: &str| -> Vec<Mod3dMeshDraw> {
        let Ok(canon_root) = root.canonicalize() else {
            return Vec::new();
        };
        let mut queue = std::collections::VecDeque::from([(canon_root.clone(), 0_usize)]);
        let mut checked = 0_usize;
        while let Some((dir, depth)) = queue.pop_front() {
            if checked > 1_500 {
                break;
            }
            checked += 1;
            if canon_self.as_ref().is_some_and(|s| s == &dir) {
                continue;
            }
            let draws =
                try_build_efmi_template_face_draws_in_dir(&canon_root, &dir, prefix, include_eyes);
            if !draws.is_empty() {
                return draws;
            }
            if depth >= 3 {
                continue;
            }
            if let Ok(rd) = std::fs::read_dir(&dir) {
                let mut children: Vec<PathBuf> = rd
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
                    .filter(|e| {
                        let name = e.file_name().to_string_lossy().to_string();
                        !is_cross_mod_skipped_dir_name(&name)
                    })
                    .map(|e| e.path())
                    .collect();
                children.sort_by(|a, b| {
                    let an = a
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    let bn = b
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    (an.starts_with("disabled"), an).cmp(&(bn.starts_with("disabled"), bn))
                });
                for child in children {
                    queue.push_back((child, depth + 1));
                }
            }
        }
        Vec::new()
    };

    if let Some(local_root) = local_base_assets_dir {
        let draws = scan_root(local_root, BASE_ASSET_PREFIX);
        if !draws.is_empty() {
            return draws;
        }
    }
    let cache_dir = base_assets_cache_root(app_data_dir).join("efmi");
    if cache_dir.is_dir() {
        let draws = scan_root(&cache_dir, &format!("{CACHED_BASE_ASSET_PREFIX}efmi/"));
        if !draws.is_empty() {
            return draws;
        }
    }
    if let Some(mroot) = mods_root {
        let draws = scan_root(mroot, CROSS_MOD_ASSET_PREFIX);
        if !draws.is_empty() {
            return draws;
        }
    }
    Vec::new()
}

/// Resolves the canonical EFMI template face albedo texture path (e.g. `Perlica`'s
/// `Components-1 Diffuse.dds`) so `face_sync` can tan injected EFMI template faces in sync with
/// `Ardelia`, `Chen Qianyu`, and `Gilberta`'s bodies.
pub(crate) fn find_efmi_template_face_albedo_path(
    mod_root: &Path,
    mods_root: Option<&Path>,
    local_base_assets_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
) -> Option<PathBuf> {
    let dummy_app_data = PathBuf::new();
    let app_dir = app_data_dir.unwrap_or(&dummy_app_data);
    let draws =
        try_efmi_template_face_draws(mod_root, mods_root, local_base_assets_dir, app_dir, false);
    draws
        .first()
        .and_then(|d| d.textures.first())
        .map(|t| PathBuf::from(&t.abs_path))
        .filter(|p| p.is_file())
}

#[allow(clippy::too_many_arguments)]
fn try_find_fbx_face_across_roots(
    mod_root: &Path,
    local_base_assets_dir: Option<&Path>,
    app_data_dir: &Path,
    mod_hashes: &BTreeSet<String>,
    char_tokens: &[String],
    game_type: GameType,
    manifest: &Mod3dManifest,
    allow_template_fallback: bool,
) -> Option<Mod3dFbxFaceFill> {
    if let Some(local_root) = local_base_assets_dir {
        if let Some(fbx) = try_find_fbx_face_in_root(
            mod_root,
            local_root,
            BASE_ASSET_PREFIX,
            mod_hashes,
            char_tokens,
            game_type,
            manifest,
            allow_template_fallback,
        ) {
            return Some(fbx);
        }
    }
    if let Some(slug) = game_slug(game_type) {
        let game_cache_dir = base_assets_cache_root(app_data_dir).join(slug);
        if game_cache_dir.is_dir() {
            let cached_prefix = format!("{CACHED_BASE_ASSET_PREFIX}{slug}/");
            return try_find_fbx_face_in_root(
                mod_root,
                &game_cache_dir,
                &cached_prefix,
                mod_hashes,
                char_tokens,
                game_type,
                manifest,
                allow_template_fallback,
            );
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
    // Profile at most once (needed for entity gating + GIMI unbound Face diffuse guard).
    let needs_profile = manifest.mod_profile.is_none() || game_type == GameType::Gimi;
    let profile = if needs_profile {
        crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type).ok()
    } else {
        None
    };

    // V4 Entity Gate: never inject humanoid faces/hair onto partners, summons, weapons,
    // hair-only caps, creatures, props, or texture-only mods.
    if let Some(summary) = manifest.mod_profile.as_ref() {
        if !summary.entity_kind.allows_face_injection() {
            return;
        }
    } else if let Some(ref prof) = profile {
        if prof.entity_kind
            != crate::modules::library::application::mod_profile::ModEntityKind::TextureOverrideOnly
            && !prof.entity_kind.allows_face_injection()
        {
            return;
        }
    }

    let head_anchor = solve_head_anchor(manifest, mod_root, game_type, profile.as_deref());
    let has_own_face = head_anchor.is_some_and(|a| a.has_built_in_face);
    manifest.head_anchor = head_anchor;

    let missing_face = is_missing_target_part(manifest, game_type) && !has_own_face;
    let wants_srmi_hair = game_type == GameType::Srmi && is_missing_srmi_hair(manifest);
    if !missing_face && !wants_srmi_hair {
        return;
    }

    let char_tokens = collect_character_tokens(manifest, mod_root, mods_root);
    let mod_hashes = collect_mod_hashes(mod_root);
    let mut download_attempted = false;

    if missing_face {
        let mut face_resolved = false;
        if let Some(local_root) = local_base_assets_dir {
            let draws = try_resolve_from_root(
                local_root,
                BASE_ASSET_PREFIX,
                &mod_hashes,
                &char_tokens,
                game_type,
                app_data_dir,
                manifest,
                BaseAssetPartKind::FaceHead,
            );
            if !draws.is_empty() {
                manifest.draws.extend(draws);
                face_resolved = true;
            }
        }

        if !face_resolved {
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
                        BaseAssetPartKind::FaceHead,
                    );
                    if !draws.is_empty() {
                        manifest.draws.extend(draws);
                        face_resolved = true;
                    }
                }
            }
        }

        // On GIMI, try EXACT character `.fbx` BEFORE sibling cross-mod reuse so characters like
        // `Barbara` always get their canonical `Barbara.fbx` rather than a shorter crossover mod
        // face (`HyacineFacePosition.buf` inside a sibling DISABLED folder).
        if !face_resolved && game_type == GameType::Gimi {
            if let Some(fbx) = try_find_fbx_face_across_roots(
                mod_root,
                local_base_assets_dir,
                app_data_dir,
                &mod_hashes,
                &char_tokens,
                game_type,
                manifest,
                false,
            ) {
                manifest.fallback_face_fbx = Some(fbx);
                face_resolved = true;
            }
        }

        if !face_resolved {
            if let Some(root) = mods_root {
                let draws = try_cross_mod_part_reuse(
                    mod_root,
                    root,
                    &char_tokens,
                    game_type,
                    app_data_dir,
                    manifest,
                    BaseAssetPartKind::FaceHead,
                );
                if !draws.is_empty() {
                    manifest.draws.extend(draws);
                    face_resolved = true;
                }
            }
        }

        if !face_resolved && game_type == GameType::Zzmi {
            let draws = try_zzmi_template_face_draws(
                mods_root,
                local_base_assets_dir,
                app_data_dir,
                &mod_hashes,
                &char_tokens,
                manifest,
            );
            if !draws.is_empty() {
                manifest.draws.extend(draws);
                face_resolved = true;
            }
        }

        if !face_resolved && game_type == GameType::Efmi {
            let include_eyes = !efmi_mod_has_own_eye_mesh(manifest, mod_root, head_anchor);
            let draws = try_efmi_template_face_draws(
                mod_root,
                mods_root,
                local_base_assets_dir,
                app_data_dir,
                include_eyes,
            );
            if !draws.is_empty() {
                manifest.draws.extend(draws);
                face_resolved = true;
            }
        }

        if !face_resolved && game_type == GameType::Gimi {
            // Pass 1: try EXACT character `.fbx` first (before falling back to archetype templates)
            // so characters like Klee/Nahida/Qiqi/Sigewinne download their real `.fbx` when auto_download is on.
            let allow_pre_fallback = !auto_download;
            if let Some(fbx) = try_find_fbx_face_across_roots(
                mod_root,
                local_base_assets_dir,
                app_data_dir,
                &mod_hashes,
                &char_tokens,
                game_type,
                manifest,
                allow_pre_fallback,
            ) {
                manifest.fallback_face_fbx = Some(fbx);
                face_resolved = true;
            }
        }

        if !face_resolved && auto_download {
            download_attempted = true;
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
                            BaseAssetPartKind::FaceHead,
                        );
                        if !draws.is_empty() {
                            manifest.draws.extend(draws);
                            face_resolved = true;
                        }
                        if !face_resolved && game_type == GameType::Zzmi {
                            let zz_draws = try_zzmi_template_face_draws(
                                mods_root,
                                local_base_assets_dir,
                                app_data_dir,
                                &mod_hashes,
                                &char_tokens,
                                manifest,
                            );
                            if !zz_draws.is_empty() {
                                manifest.draws.extend(zz_draws);
                                face_resolved = true;
                            }
                        }
                        if !face_resolved && game_type == GameType::Gimi {
                            manifest.fallback_face_fbx = try_find_fbx_face_in_root(
                                mod_root,
                                &game_cache_dir,
                                &cached_prefix,
                                &mod_hashes,
                                &char_tokens,
                                game_type,
                                manifest,
                                true,
                            );
                            if manifest.fallback_face_fbx.is_some() {
                                face_resolved = true;
                            }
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
            // Pass 2: if exact character `.fbx` isn't in GI-Assets (e.g. Aino/Columbina/Iansan/Zibai),
            // cleanly fall back to matching-archetype cached template `.fbx`.
            if !face_resolved && game_type == GameType::Gimi {
                if let Some(slug) = game_slug(game_type) {
                    let game_cache_dir = base_assets_cache_root(app_data_dir).join(slug);
                    if game_cache_dir.is_dir() {
                        let cached_prefix = format!("{CACHED_BASE_ASSET_PREFIX}{slug}/");
                        manifest.fallback_face_fbx = try_find_fbx_face_in_root(
                            mod_root,
                            &game_cache_dir,
                            &cached_prefix,
                            &mod_hashes,
                            &char_tokens,
                            game_type,
                            manifest,
                            true,
                        );
                    }
                }
            }
        }
    }

    // SRMI Hair Pairing: body-only SRMI mods receive vanilla HeadA/HeadB AND HairA so
    // character previews are never bald (local -> cached -> cross-mod sibling -> auto-download).
    if game_type == GameType::Srmi && is_missing_srmi_hair(manifest) {
        let mut hair_resolved = false;
        if let Some(local_root) = local_base_assets_dir {
            let draws = try_resolve_from_root(
                local_root,
                BASE_ASSET_PREFIX,
                &mod_hashes,
                &char_tokens,
                game_type,
                app_data_dir,
                manifest,
                BaseAssetPartKind::Hair,
            );
            if !draws.is_empty() {
                manifest.draws.extend(draws);
                hair_resolved = true;
            }
        }
        if !hair_resolved {
            let game_cache_dir = base_assets_cache_root(app_data_dir).join("srmi");
            if game_cache_dir.is_dir() {
                let draws = try_resolve_from_root(
                    &game_cache_dir,
                    &format!("{CACHED_BASE_ASSET_PREFIX}srmi/"),
                    &mod_hashes,
                    &char_tokens,
                    game_type,
                    app_data_dir,
                    manifest,
                    BaseAssetPartKind::Hair,
                );
                if !draws.is_empty() {
                    manifest.draws.extend(draws);
                    hair_resolved = true;
                }
            }
        }
        if !hair_resolved {
            if let Some(root) = mods_root {
                let draws = try_cross_mod_part_reuse(
                    mod_root,
                    root,
                    &char_tokens,
                    game_type,
                    app_data_dir,
                    manifest,
                    BaseAssetPartKind::Hair,
                );
                if !draws.is_empty() {
                    manifest.draws.extend(draws);
                    hair_resolved = true;
                }
            }
        }
        if !hair_resolved && auto_download && !download_attempted {
            if let Ok(true) = try_download_character_assets(game_type, app_data_dir, &char_tokens) {
                let game_cache_dir = base_assets_cache_root(app_data_dir).join("srmi");
                let draws = try_resolve_from_root(
                    &game_cache_dir,
                    &format!("{CACHED_BASE_ASSET_PREFIX}srmi/"),
                    &mod_hashes,
                    &char_tokens,
                    game_type,
                    app_data_dir,
                    manifest,
                    BaseAssetPartKind::Hair,
                );
                if !draws.is_empty() {
                    manifest.draws.extend(draws);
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
                let stripped = strip_disabled_prefix_ci(name);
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
