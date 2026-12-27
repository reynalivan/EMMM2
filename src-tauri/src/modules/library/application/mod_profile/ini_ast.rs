//! Stage 1: AST-assisted 3DMigoto INI Call-Graph Analyzer powered by `tree-sitter-migoto`.
//!
//! Resolves cross-INI `namespace` prefixes, transitive `run = CommandList*` call chains
//! (cycle-guarded BFS up to depth 8), `[TextureOverride*]` `hash = <8hex>` tags, GPU slot
//! bindings (`ps-t0..t8`, `this`), ZZMI 1.0 `Resource_<8hex>` underscore aliases, and
//! VB0/Texcoord/Blend/IB buffer graphs in a single bounded pass.

use super::types::{DrawCallBinding, ProfileIniBufferGraph};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::ini::document::{list_ini_files, read_ini_document};
use crate::modules::library::application::ini::syntax::{
    extract_section_header, strip_3dmigoto_comment,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use tree_sitter::Parser;

const MAX_COMMANDLIST_DEPTH: usize = 8;

#[derive(Debug, Clone, Default)]
pub(super) struct IniResourceDecl {
    pub rel_path: String,
    pub stride: Option<usize>,
    pub format: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct RawSectionBlock {
    ini_idx: usize,
    namespace_lower: String,
    section_lower: String,
    hash: Option<String>,
    vb0_refs: Vec<String>,
    texcoord_refs: Vec<String>,
    blend_refs: Vec<String>,
    ib_refs: Vec<String>,
    /// `(slot, raw_resource_expr)`
    slot_refs: Vec<(String, String)>,
    run_targets: Vec<String>,
    has_draw: bool,
    has_orfix_run: bool,
    has_slotfix_run: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct IniProfileScan {
    pub ini_count: usize,
    pub has_orfix: bool,
    pub has_slotfix: bool,
    pub has_draw_type_guards: bool,
    pub has_lod_duplicates: bool,
    pub is_lod_only: bool,
    pub has_empty_default_swapvar: bool,
    pub has_ref_resources: bool,
    pub has_resource_underscore_typo: bool,
    pub has_component_sections: bool,
    pub has_body_draw: bool,
    pub has_hair_draw: bool,
    pub has_face_draw: bool,
    pub has_weapon_draw: bool,
    pub draw_section_count: usize,
    pub active_ini_rel_paths: Vec<String>,
    pub all_section_names: Vec<String>,
    /// Lowercase normalized texture rel_path -> primary bound GPU slot (`ps-t0..t8`, `this`)
    pub texture_slots: BTreeMap<String, String>,
    /// Lowercase normalized texture rel_path -> true if bound inside a draw call that runs ORFix
    pub texture_in_orfix_draw: BTreeSet<String>,
    /// Lowercase normalized texture rel_path -> exact slot (`ps-t0`/`ps-t1`/`ps-t2`) inside a
    /// GIMI 3-slot ORFix draw (`ps-t0=NormalMap`, `ps-t1=Diffuse`, `ps-t2=LightMap`).
    pub texture_three_slot_orfix: BTreeMap<String, String>,
    /// Lowercase normalized texture rel_path -> all declared INI resource paths
    pub ini_referenced_textures: BTreeSet<String>,
    /// Lowercase normalized texture rel_path -> original-case rel_path (preserves INI-referenced
    /// textures even inside `DISABLED .../` variant subfolders like SRMI `bronya`).
    pub ini_referenced_textures_cased: BTreeMap<String, String>,
    /// Lowercase normalized texture rel_path declared inside a dedicated `*hair*.ini` file
    /// (e.g. `ZZMI Nicole` `Head/hair 6847bbbd.ini` -> `Head/6847bbbd-1-DiffuseMap.dds`).
    pub texture_in_hair_ini: BTreeSet<String>,
    /// Fully expanded draw-call bindings (including transitive `run = CommandList*`)
    pub draw_calls: Vec<DrawCallBinding>,
    pub buffer_graph: ProfileIniBufferGraph,
}

fn strip_ref_prefix(raw: &str) -> &str {
    let trimmed = raw.trim().trim_matches('"');
    let stripped = trimmed
        .strip_prefix("ref ")
        .or_else(|| trimmed.strip_prefix("REF "))
        .or_else(|| trimmed.strip_prefix("Ref "))
        .unwrap_or(trimmed);
    stripped.split(';').next().unwrap_or(stripped).trim()
}

fn resolve_contained_rel(
    canonical_root: &Path,
    ini_dir: &Path,
    raw_filename: &str,
) -> Option<String> {
    let clean = raw_filename.trim().trim_matches('"').replace('\\', "/");
    if clean.is_empty() || clean.starts_with('/') || clean.contains("..") {
        return None;
    }
    let trimmed = clean.trim_start_matches("./");
    let joined = ini_dir.join(trimmed);
    if let Ok(canon) = joined.canonicalize() {
        if canon.starts_with(canonical_root) && canon.is_file() {
            let rel = canon
                .strip_prefix(canonical_root)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            return Some(rel);
        }
    }
    // Merged mod packs sometimes prefix their base variant folder with `DISABLED ` on disk
    // while `merged.ini` still references `.\01 variant\foo.dds` (e.g. SRMI Bronya).
    if let Some((first_seg, rest)) = trimmed.split_once('/') {
        let disabled_joined = ini_dir.join(format!("DISABLED {first_seg}/{rest}"));
        if let Ok(canon) = disabled_joined.canonicalize() {
            if canon.starts_with(canonical_root) && canon.is_file() {
                let rel = canon
                    .strip_prefix(canonical_root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                return Some(rel);
            }
        }
    }
    let rel_dir = ini_dir.strip_prefix(canonical_root).ok()?;
    let rel = rel_dir.join(trimmed);
    let s = rel.to_string_lossy().replace('\\', "/");
    (!s.contains("..")).then_some(s)
}

fn is_hex8_suffix(name: &str) -> bool {
    let after = name
        .strip_prefix("resource_")
        .or_else(|| name.strip_prefix("resource"))
        .unwrap_or("");
    let prefix8: String = after.chars().take(8).collect();
    prefix8.len() == 8 && prefix8.chars().all(|c| c.is_ascii_hexdigit())
}

fn normalize_namespace_ref(raw: &str) -> String {
    strip_ref_prefix(raw)
        .replace('/', "\\")
        .trim_start_matches('\\')
        .to_ascii_lowercase()
}

fn lookup_resource<'a>(
    local_resources: &'a BTreeMap<String, IniResourceDecl>,
    global_resources: &'a BTreeMap<String, IniResourceDecl>,
    raw_name: &str,
) -> Option<(&'a IniResourceDecl, bool)> {
    let key = strip_ref_prefix(raw_name).to_ascii_lowercase();
    if let Some(found) = local_resources.get(&key) {
        return Some((found, false));
    }
    if let Some(rest) = key.strip_prefix("resource_") {
        let alt = format!("resource{rest}");
        if let Some(found) = local_resources.get(&alt) {
            return Some((found, true));
        }
    }
    // Cross-INI namespace lookup (`\Namespace\ResourceFoo` or bare global fallback).
    let norm = normalize_namespace_ref(raw_name);
    if let Some(found) = global_resources.get(&norm) {
        return Some((found, false));
    }
    if let Some((_, tail)) = norm.rsplit_once('\\') {
        if let Some(found) = local_resources.get(tail) {
            return Some((found, false));
        }
        if let Some(rest) = tail.strip_prefix("resource_") {
            let alt = format!("resource{rest}");
            if let Some(found) = local_resources.get(&alt) {
                return Some((found, true));
            }
        }
        if let Some(found) = global_resources.get(tail) {
            return Some((found, false));
        }
    }
    None
}

/// Walks a `tree-sitter-migoto` AST to quickly verify structural flags (`ORFix`, `SlotFix`,
/// `DRAW_TYPE`, `ref`) without false positives inside comments or string literals.
fn scan_ast_flags(source: &str, scan: &mut IniProfileScan) -> bool {
    let mut parser = Parser::new();
    let language: tree_sitter::Language = tree_sitter_migoto::LANGUAGE.into();
    if parser.set_language(&language).is_err() {
        return false;
    }
    let Some(tree) = parser.parse(source, None) else {
        return false;
    };
    let root = tree.root_node();
    let bytes = source.as_bytes();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let kind = node.kind();
        if kind.contains("comment") {
            continue;
        }
        if node.child_count() == 0 {
            if let Ok(tok) = node.utf8_text(bytes) {
                if tok.eq_ignore_ascii_case("draw_type") {
                    scan.has_draw_type_guards = true;
                } else if tok.eq_ignore_ascii_case("ref") {
                    scan.has_ref_resources = true;
                } else if tok.to_ascii_lowercase().contains("orfix") {
                    scan.has_orfix = true;
                } else if tok.to_ascii_lowercase().contains("slotfix") {
                    scan.has_slotfix = true;
                }
            }
            continue;
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            stack.push(child);
        }
    }
    !root.has_error()
}

fn is_valid_hex8(raw: &str) -> bool {
    raw.len() == 8 && raw.chars().all(|c| c.is_ascii_hexdigit())
}

pub(super) fn analyze_mod_inis(
    canonical_root: &Path,
    game_type: GameType,
) -> (IniProfileScan, Vec<PathBuf>) {
    let Ok(ini_files) = list_ini_files(canonical_root) else {
        return (IniProfileScan::default(), Vec::new());
    };
    let mut scan = IniProfileScan::default();
    let mut active_inis = Vec::new();
    let mut has_non_lod = false;
    let mut has_lod = false;

    let mut non_lod_has_draws = false;
    for ini_path in ini_files {
        let rel = ini_path
            .strip_prefix(canonical_root)
            .unwrap_or(&ini_path)
            .to_string_lossy()
            .replace('\\', "/");
        let lower = rel.to_ascii_lowercase();
        if lower.split('/').any(|seg| seg.starts_with("disabled")) {
            continue;
        }
        let fname = lower.rsplit('/').next().unwrap_or(&lower);
        let is_helper_ini = matches!(fname, "ibskip.ini" | "vscheck.ini" | "help.ini");
        if lower.contains("lod") {
            has_lod = true;
        } else {
            has_non_lod = true;
            if !is_helper_ini {
                non_lod_has_draws = true;
            }
        }
        scan.active_ini_rel_paths.push(rel);
        active_inis.push(ini_path);
    }
    scan.has_lod_duplicates = non_lod_has_draws && has_lod;
    scan.is_lod_only = has_lod && !non_lod_has_draws;
    let _ = has_non_lod;

    let mut swapvar_has_zero_branch = false;
    let mut swapvar_has_nonzero_branch = false;
    let mut declared_swapvar_default_zero = false;

    // Per-INI local resource tables + global namespace-indexed resource table.
    let mut per_ini_resources: Vec<BTreeMap<String, IniResourceDecl>> = Vec::new();
    let mut global_resources: BTreeMap<String, IniResourceDecl> = BTreeMap::new();
    let mut raw_sections: Vec<RawSectionBlock> = Vec::new();
    // Key -> index into `raw_sections` for CommandLists (local `ini_idx::sec`, `ns\sec`, and bare `sec`).
    let mut cmdlist_local_idx: BTreeMap<(usize, String), usize> = BTreeMap::new();
    let mut cmdlist_global_idx: BTreeMap<String, usize> = BTreeMap::new();

    for ini_path in &active_inis {
        let rel_lower = ini_path
            .strip_prefix(canonical_root)
            .unwrap_or(ini_path)
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if scan.has_lod_duplicates && rel_lower.contains("lod") {
            continue;
        }
        let Ok(doc) = read_ini_document(ini_path) else {
            continue;
        };
        let ini_idx = per_ini_resources.len();
        scan.ini_count += 1;
        let ini_dir = ini_path.parent().unwrap_or(canonical_root);
        let joined = doc.raw_lines.join("\n");
        let _ast_clean = scan_ast_flags(&joined, &mut scan);

        let mut resources: BTreeMap<String, IniResourceDecl> = BTreeMap::new();
        let mut namespace_lower = String::new();
        let mut cur_section_lower = String::new();
        let mut section_names_seen: BTreeSet<String> = BTreeSet::new();
        let mut cur_block: Option<RawSectionBlock> = None;
        let mut cur_cond_swapvar: Option<i32> = None;

        let commit_block = |blk_opt: &mut Option<RawSectionBlock>,
                            raw_sections: &mut Vec<RawSectionBlock>,
                            cmd_local: &mut BTreeMap<(usize, String), usize>,
                            cmd_global: &mut BTreeMap<String, usize>| {
            let Some(blk) = blk_opt.take() else {
                return;
            };
            if blk.section_lower.is_empty()
                || blk.section_lower.starts_with("resource")
                || blk.section_lower == "constants"
                || blk.section_lower == "present"
                || blk.section_lower.starts_with("key")
            {
                return;
            }
            let idx = raw_sections.len();
            if blk.section_lower.starts_with("commandlist") {
                cmd_local.insert((blk.ini_idx, blk.section_lower.clone()), idx);
                if !blk.namespace_lower.is_empty() {
                    cmd_global.insert(
                        format!("{}\\{}", blk.namespace_lower, blk.section_lower),
                        idx,
                    );
                }
                cmd_global.entry(blk.section_lower.clone()).or_insert(idx);
            }
            raw_sections.push(blk);
        };

        for raw_line in &doc.raw_lines {
            let code = strip_3dmigoto_comment(raw_line);
            if code.is_empty() {
                continue;
            }
            if let Some(sec) = extract_section_header(code) {
                commit_block(
                    &mut cur_block,
                    &mut raw_sections,
                    &mut cmdlist_local_idx,
                    &mut cmdlist_global_idx,
                );
                cur_section_lower = sec.to_ascii_lowercase();
                cur_cond_swapvar = None;
                if cur_section_lower.ends_with("_lod0") {
                    let base = cur_section_lower.trim_end_matches("_lod0").to_string();
                    if section_names_seen.contains(&base) {
                        scan.has_lod_duplicates = true;
                    }
                }
                section_names_seen.insert(cur_section_lower.clone());
                cur_block = Some(RawSectionBlock {
                    ini_idx,
                    namespace_lower: namespace_lower.clone(),
                    section_lower: cur_section_lower.clone(),
                    ..Default::default()
                });
                continue;
            }
            let code_low = code.to_ascii_lowercase();
            if code_low.starts_with("if ") || code_low.starts_with("elif ") {
                if code_low.contains("draw_type") {
                    scan.has_draw_type_guards = true;
                }
                if code_low.contains("$swapvar") {
                    if code_low.contains("$swapvar == 0") || code_low.contains("$swapvar==0") {
                        cur_cond_swapvar = Some(0);
                    } else {
                        cur_cond_swapvar = Some(1);
                    }
                }
                continue;
            }
            if code_low == "endif" || code_low == "else" {
                cur_cond_swapvar = None;
                continue;
            }

            let Some((k, v)) = code.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            let val_low = val.to_ascii_lowercase();

            if cur_section_lower.is_empty() && key == "namespace" {
                namespace_lower = val_low.replace('/', "\\").trim_matches('\\').to_string();
                continue;
            }

            if cur_section_lower.starts_with("resource") {
                let entry = resources.entry(cur_section_lower.clone()).or_default();
                if key == "filename" {
                    if let Some(rel) = resolve_contained_rel(canonical_root, ini_dir, val) {
                        entry.rel_path = rel;
                    }
                } else if key == "stride" {
                    entry.stride = val.parse::<usize>().ok();
                } else if key == "format" {
                    entry.format = Some(val.to_ascii_uppercase());
                }
                continue;
            }

            if cur_section_lower == "constants" && key.contains("$swapvar") && val.trim() == "0" {
                declared_swapvar_default_zero = true;
                continue;
            }

            if val_low.starts_with("ref ") {
                scan.has_ref_resources = true;
            }

            let Some(blk) = cur_block.as_mut() else {
                continue;
            };

            if key == "hash" {
                let clean_h = val_low.trim().to_string();
                if is_valid_hex8(&clean_h) {
                    blk.hash = Some(clean_h);
                }
            } else if key == "run" {
                if val_low.contains("orfix") {
                    scan.has_orfix = true;
                    blk.has_orfix_run = true;
                }
                if val_low.contains("slotfix") {
                    scan.has_slotfix = true;
                    blk.has_slotfix_run = true;
                }
                let norm_target = normalize_namespace_ref(val);
                if norm_target.contains("commandlist")
                    && !norm_target.contains("\\global\\orfix")
                    && !norm_target.contains("slotfix")
                {
                    blk.run_targets.push(norm_target);
                }
            } else if key == "drawindexed" || key == "drawindexedinstanced" || key == "draw" {
                let is_zero = val.starts_with("0,") || val == "0";
                if !is_zero {
                    blk.has_draw = true;
                    match cur_cond_swapvar {
                        Some(0) => swapvar_has_zero_branch = true,
                        Some(_) => swapvar_has_nonzero_branch = true,
                        None => {}
                    }
                }
            } else if key == "vb0" {
                blk.vb0_refs.push(val.to_string());
            } else if key == "vb2" {
                blk.blend_refs.push(val.to_string());
            } else if key == "vb1" {
                if game_type == GameType::Gimi
                    && (cur_section_lower.contains("blend") || val_low.contains("blend"))
                {
                    blk.blend_refs.push(val.to_string());
                } else {
                    blk.texcoord_refs.push(val.to_string());
                }
            } else if key == "ib" {
                blk.ib_refs.push(val.to_string());
            } else if key.starts_with("ps-t") || key == "this" {
                blk.slot_refs.push((key, val.to_string()));
            }
        }
        commit_block(
            &mut cur_block,
            &mut raw_sections,
            &mut cmdlist_local_idx,
            &mut cmdlist_global_idx,
        );

        let ini_file_low = rel_lower
            .rsplit('/')
            .next()
            .unwrap_or(&rel_lower)
            .to_string();
        let is_dedicated_hair_ini = ini_file_low.contains("hair")
            && !ini_file_low.contains("body")
            && !ini_file_low.contains("face");

        // Register resource strides/formats/textures into buffer_graph & global namespace map.
        for (res_name, decl) in &resources {
            if decl.rel_path.is_empty() {
                continue;
            }
            let rel_low = decl.rel_path.to_ascii_lowercase();
            if let Some(st) = decl.stride {
                scan.buffer_graph.strides.insert(rel_low.clone(), st);
            }
            if let Some(ref fmt) = decl.format {
                scan.buffer_graph
                    .ib_formats
                    .insert(rel_low.clone(), fmt.clone());
            }
            if rel_low.ends_with(".dds") || rel_low.ends_with(".png") {
                if is_dedicated_hair_ini {
                    scan.texture_in_hair_ini.insert(rel_low.clone());
                }
                scan.ini_referenced_textures.insert(rel_low.clone());
                scan.ini_referenced_textures_cased
                    .entry(rel_low)
                    .or_insert_with(|| decl.rel_path.clone());
            }
            if !namespace_lower.is_empty() {
                global_resources.insert(format!("{namespace_lower}\\{res_name}"), decl.clone());
            }
            global_resources
                .entry(res_name.clone())
                .or_insert_with(|| decl.clone());
        }
        per_ini_resources.push(resources);
    }

    // Track which CommandLists were transitively reached from a `[TextureOverride*]`.
    let mut visited_cmdlists_global: BTreeSet<usize> = BTreeSet::new();

    // Expand every `[TextureOverride*]` (and later any unreferenced drawing `[CommandList*]`)
    // across `run = CommandList*` edges with cycle-safe BFS up to MAX_COMMANDLIST_DEPTH.
    let resolve_cmdlist_idx = |caller_ini: usize, target: &str| -> Option<usize> {
        if let Some(&idx) = cmdlist_local_idx.get(&(caller_ini, target.to_string())) {
            return Some(idx);
        }
        if let Some(&idx) = cmdlist_global_idx.get(target) {
            return Some(idx);
        }
        if let Some((_, tail)) = target.rsplit_once('\\') {
            if let Some(&idx) = cmdlist_local_idx.get(&(caller_ini, tail.to_string())) {
                return Some(idx);
            }
            if let Some(&idx) = cmdlist_global_idx.get(tail) {
                return Some(idx);
            }
        }
        None
    };

    let expand_root_section = |root_idx: usize,
                               scan: &mut IniProfileScan,
                               track_visited: &mut BTreeSet<usize>| {
        let root_sec = &raw_sections[root_idx];
        let mut binding = DrawCallBinding {
            section_name: root_sec.section_lower.clone(),
            hash: root_sec.hash.clone(),
            ..Default::default()
        };

        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        let mut local_seen: BTreeSet<usize> = BTreeSet::new();
        queue.push_back((root_idx, 0));
        local_seen.insert(root_idx);

        while let Some((sec_idx, depth)) = queue.pop_front() {
            let blk = &raw_sections[sec_idx];
            if sec_idx != root_idx {
                track_visited.insert(sec_idx);
            }
            if blk.has_draw {
                binding.has_draw = true;
            }
            if blk.has_orfix_run {
                binding.has_orfix_run = true;
            }
            let local_res = &per_ini_resources[blk.ini_idx];

            for vb0_expr in &blk.vb0_refs {
                if binding.vb0_rel.is_none() {
                    if let Some((decl, _)) = lookup_resource(local_res, &global_resources, vb0_expr)
                    {
                        if !decl.rel_path.is_empty() {
                            binding.vb0_rel = Some(decl.rel_path.to_ascii_lowercase());
                        }
                    }
                }
            }
            for tc_expr in &blk.texcoord_refs {
                if binding.texcoord_rel.is_none() {
                    if let Some((decl, _)) = lookup_resource(local_res, &global_resources, tc_expr)
                    {
                        if !decl.rel_path.is_empty() {
                            binding.texcoord_rel = Some(decl.rel_path.to_ascii_lowercase());
                        }
                    }
                }
            }
            for bl_expr in &blk.blend_refs {
                if binding.blend_rel.is_none() {
                    if let Some((decl, _)) = lookup_resource(local_res, &global_resources, bl_expr)
                    {
                        if !decl.rel_path.is_empty() {
                            binding.blend_rel = Some(decl.rel_path.to_ascii_lowercase());
                        }
                    }
                }
            }
            for ib_expr in &blk.ib_refs {
                if let Some((decl, _)) = lookup_resource(local_res, &global_resources, ib_expr) {
                    if !decl.rel_path.is_empty() {
                        let rl = decl.rel_path.to_ascii_lowercase();
                        if !binding.ib_rels.contains(&rl) {
                            binding.ib_rels.push(rl);
                        }
                    }
                }
            }
            for (slot, tex_expr) in &blk.slot_refs {
                let expr_low = tex_expr.to_ascii_lowercase();
                if let Some((decl, used_typo_alias)) =
                    lookup_resource(local_res, &global_resources, tex_expr)
                {
                    if used_typo_alias
                        || (expr_low.starts_with("resource_") && is_hex8_suffix(&expr_low))
                    {
                        scan.has_resource_underscore_typo = true;
                    }
                    if !decl.rel_path.is_empty() {
                        let rl = decl.rel_path.to_ascii_lowercase();
                        binding
                            .slot_textures
                            .entry(slot.clone())
                            .or_insert_with(|| rl.clone());
                        scan.texture_slots.entry(rl).or_insert_with(|| slot.clone());
                    }
                }
            }

            if depth < MAX_COMMANDLIST_DEPTH {
                for target in &blk.run_targets {
                    if let Some(next_idx) = resolve_cmdlist_idx(blk.ini_idx, target) {
                        if local_seen.insert(next_idx) {
                            queue.push_back((next_idx, depth + 1));
                        }
                    }
                }
            }
        }

        // Record GIMI 3-slot (NormalMap/Diffuse/LightMap) & ORFix membership per texture.
        // Many GIMI 4.x/5.x mods (e.g. Lan Yan, Zibai, Kirara Phantom) use the 3-slot layout
        // `ps-t0=NormalMap, ps-t1=Diffuse, ps-t2=LightMap` even without an explicit `run = ORFix`.
        let has_three_slots = binding.slot_textures.contains_key("ps-t0")
            && binding.slot_textures.contains_key("ps-t1")
            && binding.slot_textures.contains_key("ps-t2");
        let is_three_slot_ndlm = has_three_slots
            && (binding.has_orfix_run
                || binding
                    .slot_textures
                    .get("ps-t0")
                    .is_some_and(|t| t.contains("normal"))
                || binding
                    .slot_textures
                    .get("ps-t1")
                    .is_some_and(|t| t.contains("diffuse"))
                || binding.slot_textures.get("ps-t2").is_some_and(|t| {
                    t.contains("lightmap") || (t.contains("shadow") && !t.contains("ramp"))
                }));
        if binding.has_orfix_run || is_three_slot_ndlm {
            for (slot, tex_rel) in &binding.slot_textures {
                if binding.has_orfix_run {
                    scan.texture_in_orfix_draw.insert(tex_rel.clone());
                }
                if is_three_slot_ndlm && matches!(slot.as_str(), "ps-t0" | "ps-t1" | "ps-t2") {
                    scan.texture_three_slot_orfix
                        .entry(tex_rel.clone())
                        .or_insert_with(|| slot.clone());
                }
            }
        }

        // Populate buffer_graph from expanded draw binding.
        if let Some(ref v0) = binding.vb0_rel {
            scan.buffer_graph.vb0_rels.insert(v0.clone());
            if let Some(ref bl) = binding.blend_rel {
                scan.buffer_graph.blend_rels.insert(bl.clone());
                scan.buffer_graph
                    .vb0_to_blend
                    .entry(v0.clone())
                    .or_insert_with(|| bl.clone());
            }
            if !binding.ib_rels.is_empty() {
                let entry = scan.buffer_graph.vb0_to_ibs.entry(v0.clone()).or_default();
                for ib in &binding.ib_rels {
                    if !entry.contains(ib) {
                        entry.push(ib.clone());
                    }
                }
            }
        }

        let sec_low = &binding.section_name;
        scan.all_section_names.push(sec_low.clone());
        if binding.has_draw {
            scan.draw_section_count += 1;
            if sec_low.contains("component") {
                scan.has_component_sections = true;
            }
            if sec_low.contains("face") {
                scan.has_face_draw = true;
            }
            if sec_low.contains("hair") || sec_low.contains("bang") {
                scan.has_hair_draw = true;
            }
            if sec_low.contains("weapon")
                || sec_low.contains("sword")
                || sec_low.contains("lance")
                || sec_low.contains("gun")
            {
                scan.has_weapon_draw = true;
            }
            if sec_low.contains("body")
                || sec_low.contains("dress")
                || sec_low.contains("legs")
                || sec_low.contains("component")
                || !sec_low.contains("face")
            {
                scan.has_body_draw = true;
            }
        }

        if binding.has_draw
            || binding.vb0_rel.is_some()
            || !binding.slot_textures.is_empty()
            || !binding.ib_rels.is_empty()
        {
            scan.draw_calls.push(binding);
        }
    };

    // Pass A: Expand all `[TextureOverride*]` sections.
    for (idx, sec) in raw_sections.iter().enumerate() {
        if sec.section_lower.starts_with("textureoverride") {
            expand_root_section(idx, &mut scan, &mut visited_cmdlists_global);
        }
    }
    // Pass B: Expand any standalone `[CommandList*]` not called by a `TextureOverride`
    // (some merged/helper INIs bind textures or draws directly inside a CommandList).
    for (idx, sec) in raw_sections.iter().enumerate() {
        if sec.section_lower.starts_with("commandlist") && !visited_cmdlists_global.contains(&idx) {
            expand_root_section(idx, &mut scan, &mut visited_cmdlists_global);
        }
    }

    scan.has_empty_default_swapvar =
        declared_swapvar_default_zero && !swapvar_has_zero_branch && swapvar_has_nonzero_branch;

    (scan, active_inis)
}
