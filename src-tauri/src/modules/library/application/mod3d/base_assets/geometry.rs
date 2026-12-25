use super::super::types::{
    Mod3dBufferRef, Mod3dManifest, Mod3dMeshDraw, Mod3dTextureBinding, Mod3dTextureRole,
};
use super::cache::base_assets_cache_root;
use super::matching::{
    find_asset_diffuse, find_mod_diffuse_override, is_target_file_name, relative_contained_path,
};
use super::CACHED_BASE_ASSET_PREFIX;
use crate::modules::games::api::domain::models::GameType;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn collect_diffuse_textures(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    manifest: &Mod3dManifest,
) -> Vec<Mod3dTextureBinding> {
    if let Some(mod_diffuse) = find_mod_diffuse_override(manifest, game_type) {
        return vec![mod_diffuse];
    }
    find_asset_diffuse(canonical_root, char_dir, prefix, game_type)
        .into_iter()
        .collect()
}

pub(super) fn try_build_binary_draw(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    manifest: &Mod3dManifest,
) -> Option<Mod3dMeshDraw> {
    let entries = std::fs::read_dir(char_dir).ok()?;
    let mut pos_file: Option<(PathBuf, u64)> = None;
    let mut tc_file: Option<(PathBuf, u64)> = None;
    let mut ib_file: Option<(PathBuf, u64)> = None;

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
        if !is_target_file_name(&lower, game_type) {
            continue;
        }
        let path = entry.path();
        if lower.ends_with(".ib") {
            if ib_file.is_none() || lower.contains("facehead") || lower.contains("heada") {
                ib_file = Some((path, meta.len()));
            }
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

    let (pos_path, pos_size) = pos_file?;
    let (ib_path, ib_size) = ib_file?;
    let (_, pos_clean) = relative_contained_path(canonical_root, &pos_path)?;
    let (_, ib_clean) = relative_contained_path(canonical_root, &ib_path)?;

    let tc_ref = tc_file.and_then(|(tc_path, tc_size)| {
        let (_, tc_clean) = relative_contained_path(canonical_root, &tc_path)?;
        Some(Mod3dBufferRef {
            resource_name: "BaseAssetTexcoord".to_string(),
            rel_path: format!("{prefix}{tc_clean}"),
            size_bytes: tc_size,
            stride: None,
            format: None,
        })
    });

    let is_r32 = ib_size % 4 == 0 && pos_size / 40 > 65535;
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

    let char_label = char_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("BaseAsset");
    Some(Mod3dMeshDraw {
        id: format!("baseasset-fill-{char_label}"),
        ini_rel_path: "baseasset".to_string(),
        section_name: format!("{char_label}FaceFill"),
        vertex_buffer: Some(Mod3dBufferRef {
            resource_name: "BaseAssetPosition".to_string(),
            rel_path: format!("{prefix}{pos_clean}"),
            size_bytes: pos_size,
            stride: None,
            format: None,
        }),
        texcoord_buffer: tc_ref,
        blend_buffer: None,
        index_buffer: Some(Mod3dBufferRef {
            resource_name: "BaseAssetIB".to_string(),
            rel_path: format!("{prefix}{ib_clean}"),
            size_bytes: ib_size,
            stride: None,
            format: Some(ib_format.to_string()),
        }),
        index_count: Some(index_count),
        start_index: 0,
        base_vertex: 0,
        is_auto_draw: true,
        textures: collect_diffuse_textures(canonical_root, char_dir, prefix, game_type, manifest),
        condition: None,
    })
}

/// Parses a 3DMigoto text dump pair (`*-vb0=*.txt` + `*-ib=*.txt`) into packed binary
/// vertex buffer (stride 32: pos3f + norm3f + uv2f) and `R32_UINT` index buffer.
pub fn parse_3dmigoto_text_dump_pair(
    vb_text: &str,
    ib_text: &str,
) -> Option<(Vec<u8>, Vec<u8>, u32)> {
    type ParsedVertex = ([f32; 3], [f32; 3], [f32; 2]);
    let mut vertices: BTreeMap<usize, ParsedVertex> = BTreeMap::new();
    let mut max_idx: Option<usize> = None;

    for line in vb_text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("vb0[") {
            continue;
        }
        let close_bracket = trimmed.find(']')?;
        let idx: usize = trimmed[4..close_bracket].trim().parse().ok()?;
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

    let vert_count = max_idx? + 1;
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
            indices.extend_from_slice(&row);
        }
    }
    if indices.is_empty() {
        return None;
    }

    let mut vb_bytes = Vec::with_capacity(vert_count * 32);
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

    let mut ib_bytes = Vec::with_capacity(indices.len() * 4);
    for idx in &indices {
        ib_bytes.extend_from_slice(&idx.to_le_bytes());
    }
    Some((vb_bytes, ib_bytes, indices.len() as u32))
}

pub(super) fn try_build_text_dump_draw(
    canonical_root: &Path,
    char_dir: &Path,
    prefix: &str,
    game_type: GameType,
    app_data_dir: &Path,
    manifest: &Mod3dManifest,
) -> Option<Mod3dMeshDraw> {
    let entries = std::fs::read_dir(char_dir).ok()?;
    let mut vb_path: Option<PathBuf> = None;
    let mut ib_path: Option<PathBuf> = None;

    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !lower.ends_with(".txt") || !is_target_file_name(&lower, game_type) {
            continue;
        }
        if lower.contains("-vb0=") {
            if vb_path.is_none() || lower.contains("facehead") || lower.contains("heada") {
                vb_path = Some(entry.path());
            }
        } else if lower.contains("-ib=")
            && (ib_path.is_none() || lower.contains("facehead") || lower.contains("heada"))
        {
            ib_path = Some(entry.path());
        }
    }

    let vb_path = vb_path?;
    let ib_path = ib_path?;
    let vb_meta = std::fs::metadata(&vb_path).ok()?;
    let ib_meta = std::fs::metadata(&ib_path).ok()?;

    let mut hasher = blake3::Hasher::new();
    hasher.update(vb_path.to_string_lossy().as_bytes());
    hasher.update(&vb_meta.len().to_le_bytes());
    hasher.update(ib_path.to_string_lossy().as_bytes());
    hasher.update(&ib_meta.len().to_le_bytes());
    let key = hasher.finalize().to_hex().to_string();

    let converted_dir = base_assets_cache_root(app_data_dir)
        .join("_converted")
        .join(&key);
    let out_vb = converted_dir.join("mesh.vb");
    let out_ib = converted_dir.join("mesh.ib");

    let (vb_size, ib_size, index_count) = if out_vb.is_file() && out_ib.is_file() {
        let vlen = std::fs::metadata(&out_vb).ok()?.len();
        let ilen = std::fs::metadata(&out_ib).ok()?.len();
        (vlen, ilen, (ilen / 4) as u32)
    } else {
        let vb_text = std::fs::read_to_string(&vb_path).ok()?;
        let ib_text = std::fs::read_to_string(&ib_path).ok()?;
        let (vb_bytes, ib_bytes, count) = parse_3dmigoto_text_dump_pair(&vb_text, &ib_text)?;
        std::fs::create_dir_all(&converted_dir).ok()?;
        std::fs::write(&out_vb, &vb_bytes).ok()?;
        std::fs::write(&out_ib, &ib_bytes).ok()?;
        (vb_bytes.len() as u64, ib_bytes.len() as u64, count)
    };

    let char_label = char_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("BaseAsset");
    Some(Mod3dMeshDraw {
        id: format!("baseasset-txt-{char_label}"),
        ini_rel_path: "baseasset".to_string(),
        section_name: format!("{char_label}FaceFill"),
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
        textures: collect_diffuse_textures(canonical_root, char_dir, prefix, game_type, manifest),
        condition: None,
    })
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exp = ((bits >> 10) & 0x1f) as u32;
    let mant = (bits & 0x3ff) as u32;
    if exp == 0 {
        if mant == 0 {
            return f32::from_bits(sign << 31);
        }
        let mut m = mant;
        let mut e = -14_i32;
        while (m & 0x400) == 0 {
            m <<= 1;
            e -= 1;
        }
        m &= 0x3ff;
        let f_exp = ((e + 127) as u32) << 23;
        return f32::from_bits((sign << 31) | f_exp | (m << 13));
    }
    if exp == 31 {
        return f32::from_bits((sign << 31) | 0x7f80_0000 | (mant << 13));
    }
    let f_exp = (exp + 112) << 23;
    f32::from_bits((sign << 31) | f_exp | (mant << 13))
}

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
    let info = parse_wwmi_fmt(fmt_text)?;
    let (pos_off, pos_fmt) = info.pos_offset.as_ref()?;
    if !pos_fmt.contains("R32G32B32_FLOAT") {
        return None;
    }
    let vert_count = raw_vb.len() / info.stride;
    if vert_count == 0 {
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

    let mut out = Vec::with_capacity(vert_count * 32);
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
        let (Ok(fmt_text), Ok(vb_meta), Ok(ib_meta)) = (
            std::fs::read_to_string(&fmt_path),
            std::fs::metadata(&vb_path),
            std::fs::metadata(&ib_path),
        ) else {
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
