use super::super::types::{
    Mod3dBufferRef, Mod3dManifest, Mod3dMeshDraw, Mod3dTextureBinding, Mod3dTextureRole,
};
use super::cache::base_assets_cache_root;
use super::matching::{
    find_asset_diffuse_for_part, find_mod_diffuse_override_for_part, is_part_file_name,
    relative_contained_path, BaseAssetPartKind,
};
use super::CACHED_BASE_ASSET_PREFIX;
use crate::modules::games::api::domain::models::GameType;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn probe_ib_is_r32(ib_path: &Path, ib_size: u64, vcount: usize) -> bool {
    if ib_size < 12 || !ib_size.is_multiple_of(4) {
        return false;
    }
    if vcount > 65_535 {
        return true;
    }
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(ib_path) else {
        return false;
    };
    let to_read = (ib_size as usize).min(720);
    let mut buf = vec![0_u8; to_read];
    if file.read_exact(&mut buf).is_err() {
        return false;
    }
    let count = buf.len() / 4;
    if count < 3 {
        return false;
    }
    let mut oob = 0_usize;
    let mut hi_nonzero = 0_usize;
    for chunk in buf.as_chunks::<4>().0 {
        let v = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
        if vcount > 0 && v >= vcount {
            oob += 1;
        }
        if (v >> 16) != 0 {
            hi_nonzero += 1;
        }
    }
    oob == 0 && hi_nonzero == 0
}

fn collect_diffuse_textures(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    manifest: &Mod3dManifest,
    part: BaseAssetPartKind,
) -> Vec<Mod3dTextureBinding> {
    if let Some(mod_diffuse) = find_mod_diffuse_override_for_part(manifest, game_type, part) {
        return vec![mod_diffuse];
    }
    find_asset_diffuse_for_part(canonical_root, char_dir, prefix, game_type, part)
        .into_iter()
        .collect()
}

pub(super) fn try_build_binary_draws(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    manifest: &Mod3dManifest,
    override_textures: Option<&[Mod3dTextureBinding]>,
    id_prefix: &str,
) -> Vec<Mod3dMeshDraw> {
    try_build_binary_draws_for_part(
        canonical_root,
        char_dir,
        prefix,
        game_type,
        manifest,
        override_textures,
        id_prefix,
        BaseAssetPartKind::FaceHead,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_build_binary_draws_for_part(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    manifest: &Mod3dManifest,
    override_textures: Option<&[Mod3dTextureBinding]>,
    id_prefix: &str,
    part: BaseAssetPartKind,
) -> Vec<Mod3dMeshDraw> {
    let Ok(entries) = std::fs::read_dir(char_dir) else {
        return Vec::new();
    };
    let mut pos_file: Option<(PathBuf, u64)> = None;
    let mut tc_file: Option<(PathBuf, u64)> = None;
    let mut ib_files: Vec<(String, PathBuf, u64)> = Vec::new();

    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !is_part_file_name(&lower, game_type, part) {
            continue;
        }
        let path = entry.path();
        if lower.ends_with(".ib") {
            ib_files.push((lower, path, meta.len()));
        } else if lower.contains("texcoord") && (lower.ends_with(".buf") || lower.ends_with(".vb"))
        {
            if tc_file.is_none() {
                tc_file = Some((path, meta.len()));
            }
        } else if (lower.contains("position") || lower.ends_with(".vb"))
            && (lower.ends_with(".buf") || lower.ends_with(".vb"))
            && (pos_file.is_none() || lower.contains("position"))
        {
            pos_file = Some((path, meta.len()));
        }
    }

    let Some((pos_path, pos_size)) = pos_file else {
        return Vec::new();
    };
    if ib_files.is_empty() {
        return Vec::new();
    }
    let Some((_, pos_clean)) = relative_contained_path(canonical_root, &pos_path) else {
        return Vec::new();
    };
    ib_files.sort_by(|a, b| a.0.cmp(&b.0));

    let pos_stride: u32 = [40_u32, 32, 28, 24, 12]
        .into_iter()
        .find(|&s| pos_size >= s as u64 && pos_size.is_multiple_of(s as u64))
        .unwrap_or(40);
    let est_vcount = (pos_size / pos_stride as u64) as usize;

    // Reject tiny non-humanoid props (e.g. `CitlaliIdlePillowFacePosition.buf` 14 verts at waist
    // height `Y=0.68..0.82m`) from ever hijacking FaceHead cross-mod reuse!
    if part == BaseAssetPartKind::FaceHead {
        if est_vcount < 150 {
            return Vec::new();
        }
        if let Ok(vb_bytes) = std::fs::read(&pos_path) {
            let is_z_up = matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi);
            let step = (est_vcount / 256).max(1);
            let mut max_y = f32::NEG_INFINITY;
            for vi in (0..est_vcount).step_by(step) {
                let off = vi * pos_stride as usize;
                let (Some(bx), Some(by), Some(bz)) = (
                    vb_bytes.get(off..off + 4).and_then(|s| s.try_into().ok()),
                    vb_bytes
                        .get(off + 4..off + 8)
                        .and_then(|s| s.try_into().ok()),
                    vb_bytes
                        .get(off + 8..off + 12)
                        .and_then(|s| s.try_into().ok()),
                ) else {
                    continue;
                };
                let ry = f32::from_le_bytes(by);
                let rz = f32::from_le_bytes(bz);
                let _ = f32::from_le_bytes(bx);
                let cy = if is_z_up { rz } else { ry };
                if cy.is_finite() {
                    max_y = max_y.max(cy);
                }
            }
            if !max_y.is_finite() || max_y < 0.90 {
                return Vec::new();
            }
        }
    }

    let tc_ref = tc_file.and_then(|(tc_path, tc_size)| {
        let (_, tc_clean) = relative_contained_path(canonical_root, &tc_path)?;
        let tc_stride = (est_vcount > 0 && tc_size.is_multiple_of(est_vcount as u64))
            .then(|| (tc_size / est_vcount as u64) as u32)
            .filter(|s| (4..=64).contains(s));
        Some(Mod3dBufferRef {
            resource_name: "BaseAssetTexcoord".to_string(),
            rel_path: format!("{prefix}{tc_clean}"),
            size_bytes: tc_size,
            stride: tc_stride,
            format: None,
        })
    });

    let textures = match override_textures {
        Some(t) => t.to_vec(),
        None => {
            collect_diffuse_textures(canonical_root, char_dir, prefix, game_type, manifest, part)
        }
    };
    let char_label = char_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("BaseAsset");
    let fill_suffix = match part {
        BaseAssetPartKind::FaceHead => "FaceFill",
        BaseAssetPartKind::Hair => "HairFill",
    };

    let mut draws = Vec::with_capacity(ib_files.len());
    for (idx, (_, ib_path, ib_size)) in ib_files.into_iter().enumerate() {
        let Some((_, ib_clean)) = relative_contained_path(canonical_root, &ib_path) else {
            continue;
        };
        let is_r32 = probe_ib_is_r32(&ib_path, ib_size, est_vcount);
        let ib_format = if is_r32 {
            "DXGI_FORMAT_R32_UINT"
        } else {
            "DXGI_FORMAT_R16_UINT"
        };
        let index_count = if is_r32 {
            (ib_size / 4) as u32
        } else {
            (ib_size / 2) as u32
        };
        let part_stem = ib_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(match part {
                BaseAssetPartKind::FaceHead => "Face",
                BaseAssetPartKind::Hair => "Hair",
            });
        draws.push(Mod3dMeshDraw {
            id: format!("{id_prefix}-{char_label}-{idx}"),
            ini_rel_path: "baseasset".to_string(),
            section_name: format!("{part_stem}{fill_suffix}"),
            vertex_buffer: Some(Mod3dBufferRef {
                resource_name: "BaseAssetPosition".to_string(),
                rel_path: format!("{prefix}{pos_clean}"),
                size_bytes: pos_size,
                stride: Some(pos_stride),
                format: None,
            }),
            texcoord_buffer: tc_ref.clone(),
            blend_buffer: None,
            index_buffer: Some(Mod3dBufferRef {
                resource_name: format!("BaseAssetIB_{idx}"),
                rel_path: format!("{prefix}{ib_clean}"),
                size_bytes: ib_size,
                stride: None,
                format: Some(ib_format.to_string()),
            }),
            index_count: Some(index_count),
            start_index: 0,
            base_vertex: 0,
            is_auto_draw: true,
            textures: textures.clone(),
            condition: None,
        });
    }
    draws
}

const MAX_TEXT_DUMP_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TEXT_DUMP_VERTICES: usize = 500_000;
const MAX_TEXT_DUMP_INDICES: usize = 3_000_000;

/// Parses a 3DMigoto text dump pair (`*-vb0=*.txt` + `*-ib=*.txt`) into packed binary
/// vertex buffer (stride 32: pos3f + norm3f + uv2f) and `R32_UINT` index buffer.
pub fn parse_3dmigoto_text_dump_pair(
    vb_text: &str,
    ib_text: &str,
) -> Option<(Vec<u8>, Vec<u8>, u32)> {
    if vb_text.len() as u64 > MAX_TEXT_DUMP_BYTES || ib_text.len() as u64 > MAX_TEXT_DUMP_BYTES {
        return None;
    }
    type ParsedVertex = ([f32; 3], [f32; 3], [f32; 2]);
    let mut vertices: BTreeMap<usize, ParsedVertex> = BTreeMap::new();
    let mut max_idx: Option<usize> = None;

    for line in vb_text.lines() {
        let trimmed = line.trim();
        let bracket_start = if trimmed.starts_with("vb0[") || trimmed.starts_with("vb1[") {
            4
        } else {
            continue;
        };
        let close_bracket = trimmed.find(']')?;
        let idx: usize = trimmed[bracket_start..close_bracket].trim().parse().ok()?;
        if idx >= MAX_TEXT_DUMP_VERTICES {
            return None;
        }
        let rest = &trimmed[close_bracket + 1..];
        let Some((_, rhs)) = rest.split_once(':') else {
            continue;
        };
        let label = rest
            .split('+')
            .nth(1)
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .trim();
        let semantic = label
            .split_whitespace()
            .nth(1)
            .unwrap_or("")
            .to_ascii_uppercase();
        let nums: Vec<f32> = rhs
            .split(',')
            .filter_map(|p| p.trim().parse::<f32>().ok())
            .collect();
        let entry = vertices
            .entry(idx)
            .or_insert(([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0]));
        if semantic.starts_with("POSITION") && nums.len() >= 3 {
            entry.0 = [nums[0], nums[1], nums[2]];
            max_idx = Some(max_idx.map_or(idx, |m| m.max(idx)));
        } else if semantic.starts_with("NORMAL") && nums.len() >= 3 {
            entry.1 = [nums[0], nums[1], nums[2]];
        } else if semantic == "TEXCOORD" && nums.len() >= 2 {
            entry.2 = [nums[0], nums[1]];
        }
    }

    let vert_count = max_idx?.checked_add(1)?;
    if vert_count > MAX_TEXT_DUMP_VERTICES {
        return None;
    }
    let mut indices = Vec::<u32>::new();
    for line in ib_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("byte offset")
            || trimmed.starts_with("first index")
            || trimmed.starts_with("index count")
            || trimmed.starts_with("topology")
            || trimmed.starts_with("format")
        {
            continue;
        }
        let row: Vec<u32> = trimmed
            .split_whitespace()
            .filter_map(|tok| tok.parse::<u32>().ok())
            .collect();
        if row.len() == 3 {
            if indices.len().checked_add(3)? > MAX_TEXT_DUMP_INDICES {
                return None;
            }
            indices.extend_from_slice(&row);
        }
    }
    if indices.is_empty() {
        return None;
    }

    let vb_len = vert_count.checked_mul(32)?;
    let mut vb_bytes = Vec::new();
    vb_bytes.try_reserve_exact(vb_len).ok()?;
    for i in 0..vert_count {
        let (pos, norm, uv) =
            vertices
                .get(&i)
                .copied()
                .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0]));
        for v in pos.into_iter().chain(norm).chain(uv) {
            vb_bytes.extend_from_slice(&v.to_le_bytes());
        }
    }

    let ib_len = indices.len().checked_mul(4)?;
    let mut ib_bytes = Vec::new();
    ib_bytes.try_reserve_exact(ib_len).ok()?;
    for idx in &indices {
        ib_bytes.extend_from_slice(&idx.to_le_bytes());
    }
    Some((vb_bytes, ib_bytes, indices.len() as u32))
}

pub(super) fn try_build_text_dump_draws_for_part(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    app_data_dir: &Path,
    manifest: &Mod3dManifest,
    part: BaseAssetPartKind,
) -> Vec<Mod3dMeshDraw> {
    let Ok(entries) = std::fs::read_dir(char_dir) else {
        return Vec::new();
    };
    // Group text dump parts by prefix (e.g. `kafkaheada` = face skin, `kafkaheadb` = irises/eyes,
    // `kafkahaira` = hair mesh) so SRMI/HIMI characters render face, eyes, AND hair cleanly.
    #[derive(Default)]
    struct DumpPart {
        vb0: Option<PathBuf>,
        vb1: Option<PathBuf>,
        ib: Option<PathBuf>,
    }
    let mut parts: BTreeMap<String, DumpPart> = BTreeMap::new();

    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !lower.ends_with(".txt") || !is_part_file_name(&lower, game_type, part) {
            continue;
        }
        if let Some((part_key, _)) = lower.split_once("-vb0=") {
            parts.entry(part_key.to_string()).or_default().vb0 = Some(entry.path());
        } else if let Some((part_key, _)) = lower.split_once("-vb1=") {
            parts.entry(part_key.to_string()).or_default().vb1 = Some(entry.path());
        } else if let Some((part_key, _)) = lower.split_once("-ib=") {
            parts.entry(part_key.to_string()).or_default().ib = Some(entry.path());
        }
    }

    let textures =
        collect_diffuse_textures(canonical_root, char_dir, prefix, game_type, manifest, part);
    let char_label = char_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("BaseAsset");
    let fill_suffix = match part {
        BaseAssetPartKind::FaceHead => "FaceFill",
        BaseAssetPartKind::Hair => "HairFill",
    };
    let mut draws = Vec::new();

    for (part_key, part) in parts {
        let (Some(vb_path), Some(ib_path)) = (part.vb0, part.ib) else {
            continue;
        };
        let (Ok(vb_meta), Ok(ib_meta)) = (std::fs::metadata(&vb_path), std::fs::metadata(&ib_path))
        else {
            continue;
        };
        if vb_meta.len() > MAX_TEXT_DUMP_BYTES || ib_meta.len() > MAX_TEXT_DUMP_BYTES {
            continue;
        }
        let vb1_len = part
            .vb1
            .as_ref()
            .and_then(|p1| std::fs::metadata(p1).ok())
            .map(|m| m.len())
            .unwrap_or(0);
        if vb1_len > MAX_TEXT_DUMP_BYTES
            || vb_meta.len().saturating_add(vb1_len) > MAX_TEXT_DUMP_BYTES
        {
            continue;
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update(vb_path.to_string_lossy().as_bytes());
        hasher.update(&vb_meta.len().to_le_bytes());
        if let Some(ref p1) = part.vb1 {
            hasher.update(p1.to_string_lossy().as_bytes());
            hasher.update(&vb1_len.to_le_bytes());
        }
        hasher.update(ib_path.to_string_lossy().as_bytes());
        hasher.update(&ib_meta.len().to_le_bytes());
        let key = hasher.finalize().to_hex().to_string();

        let converted_dir = base_assets_cache_root(app_data_dir)
            .join("_converted")
            .join(&key);
        let out_vb = converted_dir.join("mesh.vb");
        let out_ib = converted_dir.join("mesh.ib");

        let (vb_size, ib_size, index_count) = if out_vb.is_file() && out_ib.is_file() {
            let (Ok(vm), Ok(im)) = (std::fs::metadata(&out_vb), std::fs::metadata(&out_ib)) else {
                continue;
            };
            (vm.len(), im.len(), (im.len() / 4) as u32)
        } else {
            let Ok(mut vb_text) = std::fs::read_to_string(&vb_path) else {
                continue;
            };
            if let Some(ref p1) = part.vb1 {
                if let Ok(vb1_text) = std::fs::read_to_string(p1) {
                    vb_text.push('\n');
                    vb_text.push_str(&vb1_text);
                }
            }
            let Ok(ib_text) = std::fs::read_to_string(&ib_path) else {
                continue;
            };
            let Some((vb_bytes, ib_bytes, count)) =
                parse_3dmigoto_text_dump_pair(&vb_text, &ib_text)
            else {
                continue;
            };
            if std::fs::create_dir_all(&converted_dir).is_err()
                || std::fs::write(&out_vb, &vb_bytes).is_err()
                || std::fs::write(&out_ib, &ib_bytes).is_err()
            {
                continue;
            }
            (vb_bytes.len() as u64, ib_bytes.len() as u64, count)
        };

        draws.push(Mod3dMeshDraw {
            id: format!("baseasset-txt-{char_label}-{part_key}"),
            ini_rel_path: "baseasset".to_string(),
            section_name: format!("{char_label}_{part_key}{fill_suffix}"),
            vertex_buffer: Some(Mod3dBufferRef {
                resource_name: "BaseAssetTxtVB".to_string(),
                rel_path: format!("{CACHED_BASE_ASSET_PREFIX}_converted/{key}/mesh.vb"),
                size_bytes: vb_size,
                stride: Some(32),
                format: None,
            }),
            texcoord_buffer: None,
            blend_buffer: None,
            index_buffer: Some(Mod3dBufferRef {
                resource_name: "BaseAssetTxtIB".to_string(),
                rel_path: format!("{CACHED_BASE_ASSET_PREFIX}_converted/{key}/mesh.ib"),
                size_bytes: ib_size,
                stride: None,
                format: Some("DXGI_FORMAT_R32_UINT".to_string()),
            }),
            index_count: Some(index_count),
            start_index: 0,
            base_vertex: 0,
            is_auto_draw: true,
            textures: textures.clone(),
            condition: None,
        });
    }
    draws
}

use super::super::mesh_decoder::f16_to_f32;

#[derive(Debug, Default)]
struct WwmiFmtInfo {
    stride: usize,
    ib_format: String,
    pos_offset: Option<(usize, String)>,
    norm_offset: Option<(usize, String)>,
    uv_offset: Option<(usize, String)>,
}

fn parse_wwmi_fmt(fmt_text: &str) -> Option<WwmiFmtInfo> {
    let mut info = WwmiFmtInfo {
        stride: 0,
        ib_format: "DXGI_FORMAT_R16_UINT".to_string(),
        pos_offset: None,
        norm_offset: None,
        uv_offset: None,
    };
    let mut cur_semantic = String::new();
    let mut cur_index: u32 = 0;
    let mut cur_format = String::new();
    let mut cur_offset: Option<usize> = None;

    let flush_element =
        |info: &mut WwmiFmtInfo, sem: &str, idx: u32, fmt: &str, off: Option<usize>| {
            let Some(offset) = off else {
                return;
            };
            if sem.eq_ignore_ascii_case("POSITION") && idx == 0 {
                info.pos_offset = Some((offset, fmt.to_ascii_uppercase()));
            } else if sem.eq_ignore_ascii_case("NORMAL") && idx == 0 {
                info.norm_offset = Some((offset, fmt.to_ascii_uppercase()));
            } else if sem.eq_ignore_ascii_case("TEXCOORD") && idx == 0 {
                info.uv_offset = Some((offset, fmt.to_ascii_uppercase()));
            }
        };

    for raw in fmt_text.lines() {
        let line = raw.trim();
        if line.starts_with("element[") {
            flush_element(&mut info, &cur_semantic, cur_index, &cur_format, cur_offset);
            cur_semantic.clear();
            cur_index = 0;
            cur_format.clear();
            cur_offset = None;
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let val = v.trim();
        match k.trim() {
            "stride" => info.stride = val.parse().unwrap_or(0),
            "format" if !val.is_empty() => info.ib_format = val.to_string(),
            "SemanticName" => cur_semantic = val.to_string(),
            "SemanticIndex" => cur_index = val.parse().unwrap_or(0),
            "Format" => cur_format = val.to_string(),
            "AlignedByteOffset" => cur_offset = val.parse().ok(),
            _ => {}
        }
    }
    flush_element(&mut info, &cur_semantic, cur_index, &cur_format, cur_offset);
    if info.stride == 0 || info.pos_offset.is_none() {
        return None;
    }
    Some(info)
}

/// Converts a WWMI `Component N.vb` using its `Component N.fmt` descriptor into a packed
/// stride-32 vertex buffer (`pos3f + norm3f + uv2f`) compatible with the frontend decoder.
pub fn parse_wwmi_fmt_and_convert_vb(fmt_text: &str, raw_vb: &[u8]) -> Option<(Vec<u8>, String)> {
    if raw_vb.len() as u64 > MAX_TEXT_DUMP_BYTES {
        return None;
    }
    let info = parse_wwmi_fmt(fmt_text)?;
    let (pos_off, pos_fmt) = info.pos_offset.as_ref()?;
    if !pos_fmt.contains("R32G32B32_FLOAT") {
        return None;
    }
    let vert_count = raw_vb.len() / info.stride;
    if vert_count == 0 || vert_count > MAX_TEXT_DUMP_VERTICES {
        return None;
    }
    let read_f32 = |slice: &[u8], off: usize| -> f32 {
        slice
            .get(off..off + 4)
            .and_then(|b| b.try_into().ok())
            .map(f32::from_le_bytes)
            .unwrap_or(0.0)
    };
    let read_u16 = |slice: &[u8], off: usize| -> u16 {
        slice
            .get(off..off + 2)
            .and_then(|b| b.try_into().ok())
            .map(u16::from_le_bytes)
            .unwrap_or(0)
    };

    let out_len = vert_count.checked_mul(32)?;
    let mut out = Vec::new();
    out.try_reserve_exact(out_len).ok()?;
    for i in 0..vert_count {
        let base = i * info.stride;
        let row = &raw_vb[base..base + info.stride];
        let pos = [
            read_f32(row, *pos_off),
            read_f32(row, *pos_off + 4),
            read_f32(row, *pos_off + 8),
        ];
        let norm = match info.norm_offset.as_ref() {
            Some((off, fmt)) if fmt.contains("R8G8B8A8_SNORM") => [
                (row.get(*off).copied().unwrap_or(0) as i8) as f32 / 127.0,
                (row.get(*off + 1).copied().unwrap_or(0) as i8) as f32 / 127.0,
                (row.get(*off + 2).copied().unwrap_or(0) as i8) as f32 / 127.0,
            ],
            Some((off, fmt)) if fmt.contains("R32G32B32_FLOAT") => [
                read_f32(row, *off),
                read_f32(row, *off + 4),
                read_f32(row, *off + 8),
            ],
            _ => [0.0, 0.0, 1.0],
        };
        let uv = match info.uv_offset.as_ref() {
            Some((off, fmt)) if fmt.contains("R16G16_FLOAT") => [
                f16_to_f32(read_u16(row, *off)),
                f16_to_f32(read_u16(row, *off + 2)),
            ],
            Some((off, fmt)) if fmt.contains("R32G32_FLOAT") => {
                [read_f32(row, *off), read_f32(row, *off + 4)]
            }
            _ => [0.0, 0.0],
        };
        for v in pos.into_iter().chain(norm).chain(uv) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    Some((out, info.ib_format))
}

fn find_wwmi_component_diffuse(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    comp_idx: u32,
) -> Option<Mod3dTextureBinding> {
    let entries = std::fs::read_dir(char_dir).ok()?;
    let target_token = format!("-{comp_idx}");
    let first_token = format!("components-{comp_idx} ");
    let mut best: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !(lower.ends_with(".dds") || lower.ends_with(".png")) {
            continue;
        }
        if lower.starts_with(&first_token)
            || (lower.starts_with("components-") && lower.contains(&target_token))
        {
            best = Some(entry.path());
            if lower.starts_with(&first_token) {
                break;
            }
        }
    }
    let (abs, clean_rel) = relative_contained_path(canonical_root, &best?)?;
    Some(Mod3dTextureBinding {
        role: Mod3dTextureRole::Diffuse,
        rel_path: format!("{prefix}{clean_rel}"),
        abs_path: abs.to_string_lossy().to_string(),
    })
}

pub(super) fn try_build_wwmi_component_draws(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    app_data_dir: &Path,
    manifest: &Mod3dManifest,
) -> Vec<Mod3dMeshDraw> {
    let Ok(entries) = std::fs::read_dir(char_dir) else {
        return Vec::new();
    };
    let mut indices = BTreeSet::new();
    for entry in entries.flatten() {
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if let Some(num_str) = lower
            .strip_prefix("component ")
            .and_then(|rest| rest.strip_suffix(".fmt"))
        {
            if let Ok(idx) = num_str.trim().parse::<u32>() {
                indices.insert(idx);
            }
        }
    }
    let char_label = char_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("WwmiAsset");
    let mut draws = Vec::new();
    for comp_idx in indices {
        let comp_marker_space = format!("component {comp_idx}");
        let comp_marker_under = format!("component_{comp_idx}");
        let already_present = manifest.draws.iter().any(|draw| {
            let sec = draw.section_name.to_ascii_lowercase();
            let id = draw.id.to_ascii_lowercase();
            sec.contains(&comp_marker_space)
                || sec.contains(&comp_marker_under)
                || id.contains(&comp_marker_space)
                || id.contains(&comp_marker_under)
        });
        if already_present {
            continue;
        }
        let fmt_path = char_dir.join(format!("Component {comp_idx}.fmt"));
        let vb_path = char_dir.join(format!("Component {comp_idx}.vb"));
        let ib_path = char_dir.join(format!("Component {comp_idx}.ib"));
        if !(fmt_path.is_file() && vb_path.is_file() && ib_path.is_file()) {
            continue;
        }
        let (Ok(fmt_meta), Ok(vb_meta), Ok(ib_meta)) = (
            std::fs::metadata(&fmt_path),
            std::fs::metadata(&vb_path),
            std::fs::metadata(&ib_path),
        ) else {
            continue;
        };
        if fmt_meta.len() > MAX_TEXT_DUMP_BYTES
            || vb_meta.len() > MAX_TEXT_DUMP_BYTES
            || ib_meta.len() > MAX_TEXT_DUMP_BYTES
        {
            continue;
        }
        let Ok(fmt_text) = std::fs::read_to_string(&fmt_path) else {
            continue;
        };
        let Some((_, ib_clean)) = relative_contained_path(canonical_root, &ib_path) else {
            continue;
        };

        let mut hasher = blake3::Hasher::new();
        hasher.update(vb_path.to_string_lossy().as_bytes());
        hasher.update(&vb_meta.len().to_le_bytes());
        hasher.update(fmt_text.as_bytes());
        let key = hasher.finalize().to_hex().to_string();

        let converted_dir = base_assets_cache_root(app_data_dir)
            .join("_converted")
            .join(&key);
        let out_vb = converted_dir.join(format!("component_{comp_idx}.vb"));
        let (vb_size, ib_format) = if out_vb.is_file() {
            let Some(info) = parse_wwmi_fmt(&fmt_text) else {
                continue;
            };
            let vlen = std::fs::metadata(&out_vb).map(|m| m.len()).unwrap_or(0);
            (vlen, info.ib_format)
        } else {
            let Ok(raw_vb) = std::fs::read(&vb_path) else {
                continue;
            };
            let Some((packed_vb, fmt_str)) = parse_wwmi_fmt_and_convert_vb(&fmt_text, &raw_vb)
            else {
                continue;
            };
            if std::fs::create_dir_all(&converted_dir).is_err()
                || std::fs::write(&out_vb, &packed_vb).is_err()
            {
                continue;
            }
            (packed_vb.len() as u64, fmt_str)
        };
        let index_count = if ib_format.contains("R32") {
            (ib_meta.len() / 4) as u32
        } else {
            (ib_meta.len() / 2) as u32
        };
        let textures = find_wwmi_component_diffuse(canonical_root, char_dir, prefix, comp_idx)
            .into_iter()
            .collect();
        draws.push(Mod3dMeshDraw {
            id: format!("baseasset-wwmi-{char_label}-component-{comp_idx}"),
            ini_rel_path: "baseasset".to_string(),
            section_name: format!("{char_label}Component{comp_idx}Fill"),
            vertex_buffer: Some(Mod3dBufferRef {
                resource_name: format!("WwmiComponent{comp_idx}VB"),
                rel_path: format!(
                    "{CACHED_BASE_ASSET_PREFIX}_converted/{key}/component_{comp_idx}.vb"
                ),
                size_bytes: vb_size,
                stride: Some(32),
                format: None,
            }),
            texcoord_buffer: None,
            blend_buffer: None,
            index_buffer: Some(Mod3dBufferRef {
                resource_name: format!("WwmiComponent{comp_idx}IB"),
                rel_path: format!("{prefix}{ib_clean}"),
                size_bytes: ib_meta.len(),
                stride: None,
                format: Some(ib_format),
            }),
            index_count: Some(index_count),
            start_index: 0,
            base_vertex: 0,
            is_auto_draw: true,
            textures,
            condition: None,
        });
    }
    draws
}

/// Probes canonical Y-up bounds `(min, max)` of a stride-16 EFMI Z-up position buffer (`Component*_VB0.buf`).
pub(super) fn probe_efmi_vb0_bounds(
    vb_path: &Path,
    stride: usize,
) -> Option<(usize, [f32; 3], [f32; 3])> {
    if stride < 12 {
        return None;
    }
    let bytes = std::fs::read(vb_path).ok()?;
    let vcount = bytes.len() / stride;
    if vcount < 16 {
        return None;
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let step = (vcount / 2_000).max(1);
    for vi in (0..vcount).step_by(step) {
        let off = vi * stride;
        let rx = f32::from_le_bytes(bytes.get(off..off + 4)?.try_into().ok()?);
        let ry = f32::from_le_bytes(bytes.get(off + 4..off + 8)?.try_into().ok()?);
        let rz = f32::from_le_bytes(bytes.get(off + 8..off + 12)?.try_into().ok()?);
        if !rx.is_finite() || !ry.is_finite() || !rz.is_finite() {
            continue;
        }
        let p = [rx, rz, -ry];
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    if !min[0].is_finite() || !max[1].is_finite() {
        return None;
    }
    Some((vcount, min, max))
}

fn find_efmi_component_albedo(
    canonical_root: &Path,
    textures_dir: &Path,
    prefix: &str,
    comp_idx: u32,
) -> Option<Mod3dTextureBinding> {
    use super::super::texture_cache::probe_dds_dxgi_format;
    let entries = std::fs::read_dir(textures_dir).ok()?;
    let comp_str = comp_idx.to_string();
    let mut best: Option<(u8, u64, PathBuf)> = None;
    for entry in entries.flatten() {
        if !entry
            .file_type()
            .is_ok_and(|t| t.is_file() && !t.is_symlink())
        {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !(fname.ends_with(".dds") || fname.ends_with(".png")) {
            continue;
        }
        if fname.contains("normal") || fname.contains("light") {
            continue;
        }
        let Some(after) = fname.strip_prefix("components-") else {
            continue;
        };
        let nums = after.split_whitespace().next().unwrap_or(after);
        if !nums.split('-').any(|n| n == comp_str) {
            continue;
        }
        let path = entry.path();
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        // Prefer confirmed sRGB albedo DDS (`DXGI 99/29/72/78`) and explicit `Diffuse`/`Albedo`
        // filenames (`Components-1 Diffuse.dds`) over auxiliary `t=` / normal maps (`BC5 83/84`).
        let dxgi = if fname.ends_with(".dds") {
            probe_dds_dxgi_format(&path)
        } else {
            None
        };
        if matches!(dxgi, Some(80..=84)) {
            continue;
        }
        let name_bonus: u8 = if fname.contains("diffuse") || fname.contains("albedo") {
            3
        } else {
            0
        };
        let rank: u8 = name_bonus
            + if matches!(dxgi, Some(99 | 29 | 72 | 78)) || fname.ends_with(".png") {
                3
            } else if matches!(dxgi, Some(98 | 28 | 71 | 77)) {
                1
            } else {
                2
            };
        if best
            .as_ref()
            .is_none_or(|(br, bs, _)| (rank, size) > (*br, *bs))
        {
            best = Some((rank, size, path));
        }
    }
    let (_, _, best_path) = best?;
    let (abs, clean_rel) = relative_contained_path(canonical_root, &best_path)?;
    Some(Mod3dTextureBinding {
        role: Mod3dTextureRole::Diffuse,
        rel_path: format!("{prefix}{clean_rel}"),
        abs_path: abs.to_string_lossy().to_string(),
    })
}

/// Inspects an EFMI mod folder (`Meshes/ComponentN_VB0.buf` + `Textures/Components-N *.dds`,
/// such as `Perlica`) to extract a reusable Endfield anime template face shell (and optional eye
/// plane when the target mod lacks its own eyes).
pub(super) fn try_build_efmi_template_face_draws_in_dir(
    canonical_root: &Path,
    mod_dir: &Path,
    prefix: &str,
    include_eyes: bool,
) -> Vec<Mod3dMeshDraw> {
    let meshes_dir = mod_dir.join("Meshes");
    let textures_dir = mod_dir.join("Textures");
    if !meshes_dir.is_dir() || !textures_dir.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(&meshes_dir) else {
        return Vec::new();
    };
    let mut comp_indices = BTreeSet::new();
    for entry in entries.flatten() {
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if let Some(num_str) = lower
            .strip_prefix("component")
            .and_then(|r| r.strip_suffix("_vb0.buf"))
        {
            if let Ok(idx) = num_str.parse::<u32>() {
                comp_indices.insert(idx);
            }
        }
    }
    if comp_indices.is_empty() {
        return Vec::new();
    }

    struct Candidate {
        idx: u32,
        vcount: usize,
        min: [f32; 3],
        max: [f32; 3],
        vb0: PathBuf,
        vb1: PathBuf,
        ib: PathBuf,
        tex: Mod3dTextureBinding,
    }

    let mut cands = Vec::new();
    for idx in comp_indices {
        let vb0 = meshes_dir.join(format!("Component{idx}_VB0.buf"));
        let vb1 = meshes_dir.join(format!("Component{idx}_VB1.buf"));
        let ib = meshes_dir.join(format!("Component{idx}_IB.buf"));
        if !(vb0.is_file() && vb1.is_file() && ib.is_file()) {
            continue;
        }
        let Some((vcount, min, max)) = probe_efmi_vb0_bounds(&vb0, 16) else {
            continue;
        };
        let Some(tex) = find_efmi_component_albedo(canonical_root, &textures_dir, prefix, idx)
        else {
            continue;
        };
        cands.push(Candidate {
            idx,
            vcount,
            min,
            max,
            vb0,
            vb1,
            ib,
            tex,
        });
    }

    let face_cand = cands.iter().find(|c| {
        let sx = c.max[0] - c.min[0];
        let sy = c.max[1] - c.min[1];
        let cx = (c.min[0] + c.max[0]) * 0.5;
        (700..=5_000).contains(&c.vcount)
            && cx.abs() <= 0.035
            && c.min[1] >= 1.0
            && (0.12..=0.30).contains(&sy)
            && (0.09..=0.24).contains(&sx)
            && c.max[2] >= 0.045
    });
    let Some(face) = face_cand else {
        return Vec::new();
    };

    let char_label = mod_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("EfmiTemplate");

    let build_draw =
        |cand: &Candidate, part_tag: &str, section_suffix: &str| -> Option<Mod3dMeshDraw> {
            let (_, vb0_clean) = relative_contained_path(canonical_root, &cand.vb0)?;
            let (_, vb1_clean) = relative_contained_path(canonical_root, &cand.vb1)?;
            let (_, ib_clean) = relative_contained_path(canonical_root, &cand.ib)?;
            let vb0_size = std::fs::metadata(&cand.vb0).ok()?.len();
            let vb1_size = std::fs::metadata(&cand.vb1).ok()?.len();
            let ib_size = std::fs::metadata(&cand.ib).ok()?.len();
            let tc_stride = (cand.vcount > 0 && vb1_size.is_multiple_of(cand.vcount as u64))
                .then(|| (vb1_size / cand.vcount as u64) as u32)
                .filter(|s| (4..=64).contains(s));
            let is_r32 = probe_ib_is_r32(&cand.ib, ib_size, cand.vcount);
            let (ib_format, index_count) = if is_r32 {
                ("DXGI_FORMAT_R32_UINT", (ib_size / 4) as u32)
            } else {
                ("DXGI_FORMAT_R16_UINT", (ib_size / 2) as u32)
            };
            Some(Mod3dMeshDraw {
                id: format!("baseasset-efmi-template-{char_label}-{part_tag}"),
                ini_rel_path: "baseasset".to_string(),
                section_name: format!("{char_label}{section_suffix}"),
                vertex_buffer: Some(Mod3dBufferRef {
                    resource_name: format!("EfmiTemplateVB0_{}", cand.idx),
                    rel_path: format!("{prefix}{vb0_clean}"),
                    size_bytes: vb0_size,
                    stride: Some(16),
                    format: None,
                }),
                texcoord_buffer: Some(Mod3dBufferRef {
                    resource_name: format!("EfmiTemplateVB1_{}", cand.idx),
                    rel_path: format!("{prefix}{vb1_clean}"),
                    size_bytes: vb1_size,
                    stride: tc_stride,
                    format: None,
                }),
                blend_buffer: None,
                index_buffer: Some(Mod3dBufferRef {
                    resource_name: format!("EfmiTemplateIB_{}", cand.idx),
                    rel_path: format!("{prefix}{ib_clean}"),
                    size_bytes: ib_size,
                    stride: None,
                    format: Some(ib_format.to_string()),
                }),
                index_count: Some(index_count),
                start_index: 0,
                base_vertex: 0,
                is_auto_draw: true,
                textures: vec![cand.tex.clone()],
                condition: None,
            })
        };

    let mut out = Vec::new();
    if let Some(d) = build_draw(face, "face", "FaceTemplateFill") {
        out.push(d);
    } else {
        return Vec::new();
    }

    if include_eyes {
        if let Some(eyes) = cands.iter().find(|c| {
            c.idx != face.idx && {
                let sx = c.max[0] - c.min[0];
                let sy = c.max[1] - c.min[1];
                (40..=600).contains(&c.vcount)
                    && (0.012..=0.065).contains(&sy)
                    && (0.045..=0.14).contains(&sx)
                    && c.min[1] >= face.min[1] + 0.03
                    && c.max[1] <= face.max[1] - 0.03
                    && c.max[2] >= 0.04
            }
        }) {
            if let Some(d) = build_draw(eyes, "eyes", "EyeTemplateFill") {
                out.push(d);
            }
        }
    }

    out
}
