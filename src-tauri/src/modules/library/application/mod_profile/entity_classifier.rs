//! Stage 2B: Entity-Kind Classifier (`ModEntityKind`).
//!
//! Cleanly separates humanoid characters (`HumanoidFull`, `HumanoidHeadless`,
//! `HumanoidPartialBody`) from non-humanoid 3D entities (`PartnerOrSummon`,
//! `CreatureOrCentaur`, `HairOnly`, `WeaponOnly`, `PropOrAccessory`, `LodCompanion`,
//! `TextureOverrideOnly`) so downstream 3D Face Injection, Body Shape, and Material Studio
//! switch on explicit domain types instead of ad-hoc heuristics.

use super::geometry_probe::GeometryProbeResult;
use super::ini_ast::IniProfileScan;
use super::types::{BodyArchetype, ModEntityKind};
use crate::modules::games::api::domain::models::GameType;
use std::path::Path;

const PARTNER_SUMMON_TOKENS: &[&str] = &[
    "yuegui",
    "guoba",
    "baronbunny",
    "dodoco",
    "ushi",
    "bangboo",
    "numby",
    "lightninglord",
    "pet",
    "summon",
    "mascot",
    "familiar",
    "companion",
    "plushie",
    "drone",
    "turret",
];

const CREATURE_EXPLICIT_TOKENS: &[&str] = &[
    "deerform",
    "centaur",
    "rollact",
    "spiritenvoy",
    "quadruped",
    "foxform",
];

const CREATURE_ANIMAL_TOKENS: &[&str] = &["wolf", "dragon", "beast", "horse", "deer"];

const WEAPON_ONLY_TOKENS: &[&str] = &[
    "weapon",
    "sword",
    "claymore",
    "polearm",
    "greatsword",
    "lance",
    "spear",
    "catalyst",
    "gun",
    "blade",
    "scythe",
    "staff",
    "shield",
    "sheathe",
    "axe",
    "bow",
];

const WEAPON_CJK_SUBSTRINGS: &[&str] = &["钟剑", "武器", "大剑", "长枪", "法器"];

const PROP_ACCESSORY_TOKENS: &[&str] = &[
    "helmet", "glider", "wings", "wing", "halo", "backpack", "glasses", "visor", "hat", "prop",
];

const HAIR_ONLY_TOKENS: &[&str] = &["hair", "bang", "bangs", "ponytail", "ahoge", "wig"];

fn tokenize_alnum_camel(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = raw.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(cur.to_ascii_lowercase());
                cur.clear();
            }
            continue;
        }
        let prev = i.checked_sub(1).and_then(|p| chars.get(p).copied());
        let next = chars.get(i + 1).copied();
        let camel_break = ch.is_ascii_uppercase()
            && prev.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || (p.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase()))
            });
        if camel_break && !cur.is_empty() {
            tokens.push(cur.to_ascii_lowercase());
            cur.clear();
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        tokens.push(cur.to_ascii_lowercase());
    }
    tokens
}

fn token_base(tok: &str) -> &str {
    tok.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn contains_any_token(tokens: &[String], table: &[&str]) -> bool {
    tokens.iter().any(|t| {
        let base = token_base(t);
        table.contains(&base) || table.contains(&t.as_str())
    })
}

fn contains_any_joined(tokens: &[String], table: &[&str]) -> bool {
    if contains_any_token(tokens, table) {
        return true;
    }
    tokens.windows(2).any(|w| {
        let joined = format!("{}{}", token_base(&w[0]), token_base(&w[1]));
        table.contains(&joined.as_str())
    })
}

pub(super) fn classify_mod_entity(
    canonical_root: &Path,
    _game_type: GameType,
    ini_scan: &IniProfileScan,
    geo: &GeometryProbeResult,
) -> ModEntityKind {
    // 1. LOD-only companion folder (e.g. EFMI `ardeliaLOD/`).
    if ini_scan.is_lod_only {
        return ModEntityKind::LodCompanion;
    }

    // 2. Texture-only recolor mod without any mesh buffers.
    if geo.body_archetype == BodyArchetype::TextureOverrideOnly {
        return ModEntityKind::TextureOverrideOnly;
    }

    let mod_folder_name = canonical_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let folder_tokens = tokenize_alnum_camel(mod_folder_name);

    let mut ini_and_section_tokens = Vec::new();
    for p in &ini_scan.active_ini_rel_paths {
        let fname = p.rsplit('/').next().unwrap_or(p);
        ini_and_section_tokens.extend(tokenize_alnum_camel(fname));
    }
    for sec in &ini_scan.all_section_names {
        ini_and_section_tokens.extend(tokenize_alnum_camel(sec));
    }

    let mut all_tokens = folder_tokens.clone();
    all_tokens.extend(ini_and_section_tokens.iter().cloned());

    let metrics = &geo.metrics;
    let has_full_humanoid_span = metrics.norm_h >= 0.92 && metrics.norm_max_y >= 1.05;

    // 3. 3D Partner / Summon / Mascot (e.g. Yaoyao `Kawaii Yuegui`, Guoba, Baron Bunny, Bangboo).
    // Guard against full-body humanoid mods that merely bundle a side summon section.
    let folder_is_partner = contains_any_joined(&folder_tokens, PARTNER_SUMMON_TOKENS)
        && !folder_tokens.iter().any(|t| {
            matches!(
                token_base(t),
                "body" | "dress" | "outfit" | "bikini" | "swimsuit" | "skin" | "lingerie"
            )
        });
    if folder_is_partner
        || (contains_any_joined(&all_tokens, PARTNER_SUMMON_TOKENS) && !has_full_humanoid_span)
    {
        return ModEntityKind::PartnerOrSummon;
    }

    // 4. Creature / Centaur / Quadruped alt-form (e.g. `LaumaDeerFormMod`, `Lauma RollAct`).
    // Use strict quadruped depth threshold (>= 1.55m and >= 92% of height) so tailed/winged
    // humanoids (e.g. ZZMI Ellen shark tail, EFMI Leavatain cape/wings, GIMI Xilonen) stay Humanoid.
    let has_quadruped_depth = metrics.norm_depth >= 1.55
        && metrics.norm_depth >= metrics.norm_h * 0.92
        && metrics.norm_h >= 1.05;
    if contains_any_joined(&all_tokens, CREATURE_EXPLICIT_TOKENS)
        || has_quadruped_depth
        || (contains_any_joined(&folder_tokens, CREATURE_ANIMAL_TOKENS) && !has_full_humanoid_span)
    {
        return ModEntityKind::CreatureOrCentaur;
    }

    // 5. Hair-only cap / bangs / wig mod (e.g. `Nekomata da11fd85_hair`, `MavuikaHair2Mod`).
    let folder_is_hair_only = contains_any_token(&folder_tokens, HAIR_ONLY_TOKENS)
        && !folder_tokens.iter().any(|t| {
            matches!(
                token_base(t),
                "body" | "swimsuit" | "bikini" | "outfit" | "skin" | "dress" | "thicc" | "longhair"
            )
        });
    let elevated_hair_cap =
        metrics.vb_count > 0 && metrics.norm_h <= 0.62 && metrics.norm_min_y >= 0.78;
    if geo.body_archetype == BodyArchetype::FloatingHairCap
        || elevated_hair_cap
        || (folder_is_hair_only && !has_full_humanoid_span)
    {
        return ModEntityKind::HairOnly;
    }

    // 6. Weapon-only mod (e.g. ZZMI `Piper/派派钟剑`, `Nekomata/74688145_weapon`).
    let folder_has_cjk_weapon = WEAPON_CJK_SUBSTRINGS
        .iter()
        .any(|sub| mod_folder_name.contains(sub));
    let folder_has_weapon = contains_any_token(&folder_tokens, WEAPON_ONLY_TOKENS);
    let all_vbs_weapon = metrics.vb_count > 0 && metrics.has_weapon && !metrics.has_torso_or_legs;
    if all_vbs_weapon || folder_has_cjk_weapon || (folder_has_weapon && !has_full_humanoid_span) {
        return ModEntityKind::WeaponOnly;
    }

    // 7. Prop / Helmet / Wings / Accessory-only mod (e.g. `MavuikaHelmet`).
    let folder_has_prop = contains_any_token(&folder_tokens, PROP_ACCESSORY_TOKENS);
    if folder_has_prop && !has_full_humanoid_span {
        return ModEntityKind::PropOrAccessory;
    }

    // 8. Partial humanoid body part (e.g. legs-only / boots-only below waist, max height < 1.02m).
    if metrics.vb_count > 0 && metrics.norm_h < 0.88 && metrics.norm_max_y < 1.02 {
        return ModEntityKind::HumanoidPartialBody;
    }

    // 9. Full vs Headless humanoid character.
    match geo.body_archetype {
        BodyArchetype::FullHeadless => ModEntityKind::HumanoidHeadless,
        BodyArchetype::BodyPartOnly => ModEntityKind::HumanoidPartialBody,
        BodyArchetype::FloatingHairCap => ModEntityKind::HairOnly,
        BodyArchetype::TextureOverrideOnly => ModEntityKind::TextureOverrideOnly,
        BodyArchetype::FullWithHair | BodyArchetype::WeaponAttached => ModEntityKind::HumanoidFull,
    }
}
