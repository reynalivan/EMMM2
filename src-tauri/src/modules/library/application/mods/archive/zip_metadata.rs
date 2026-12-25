use crate::shared::errors::AppError;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_EOCD_LOCATOR_SIG: u32 = 0x0706_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const CD_FILE_HEADER_SIG: u32 = 0x0201_4b50;

const EOCD_SIZE: usize = 22;
const CD_FILE_HEADER_SIZE: usize = 46;
const ZIP64_EOCD_LOCATOR_SIZE: usize = 20;
const ZIP64_EOCD_SIZE: usize = 56;
const MAX_EOCD_COMMENT: u64 = 65_535;
const MAX_CD_SIZE: u64 = 16 * 1024 * 1024;
const FLAG_UTF8: u16 = 0x0800;

#[rustfmt::skip]
const CP437_HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å',
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ',
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»',
    '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐',
    '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧',
    '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀',
    'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩',
    '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{00A0}',
];

pub(super) struct ZipCdEntry {
    pub(super) local_header_offset: u64,
    pub(super) name: String,
    pub(super) uncompressed_size: u64,
    pub(super) is_dir_name: bool,
}

pub(super) struct ZipCentralDirectory {
    pub(super) entries: Vec<ZipCdEntry>,
    pub(super) total_uncompressed_size: u64,
}

struct CdLocation {
    offset: u64,
    size: u64,
    entries: u64,
}

pub(super) fn read_zip_central_directory(
    archive_path: &Path,
    max_entries: usize,
) -> Result<ZipCentralDirectory, AppError> {
    let mut file = fs::File::open(archive_path)?;
    let total_len = file.seek(SeekFrom::End(0))?;
    let cd = find_cd(&mut file, total_len)?.ok_or_else(corrupt_zip)?;
    if cd.entries > max_entries as u64 {
        return Err(AppError::Validation(
            "Archive entry-count limit exceeded".to_string(),
        ));
    }
    if cd.size > MAX_CD_SIZE
        || cd
            .offset
            .checked_add(cd.size)
            .is_none_or(|end| end > total_len)
    {
        return Err(corrupt_zip());
    }

    file.seek(SeekFrom::Start(cd.offset))?;
    let mut buf = vec![0_u8; cd.size as usize];
    file.read_exact(&mut buf).map_err(|_| corrupt_zip())?;

    let expected_entries = usize::try_from(cd.entries)
        .map_err(|_| AppError::Validation("Archive entry-count limit exceeded".to_string()))?;
    let mut entries = Vec::with_capacity(expected_entries.min(1024));
    let mut total_uncompressed_size = 0_u64;
    let mut pos = 0_usize;

    for _ in 0..expected_entries {
        if pos + CD_FILE_HEADER_SIZE > buf.len() || read_u32(&buf, pos) != CD_FILE_HEADER_SIG {
            return Err(corrupt_zip());
        }
        let flags = read_u16(&buf, pos + 8);
        let compressed_32 = read_u32(&buf, pos + 20);
        let uncompressed_32 = read_u32(&buf, pos + 24);
        let name_len = read_u16(&buf, pos + 28) as usize;
        let extra_len = read_u16(&buf, pos + 30) as usize;
        let comment_len = read_u16(&buf, pos + 32) as usize;
        let offset_32 = read_u32(&buf, pos + 42);

        let name_start = pos + CD_FILE_HEADER_SIZE;
        let name_end = name_start + name_len;
        let extra_end = name_end + extra_len;
        let next_pos = extra_end + comment_len;
        if next_pos > buf.len() {
            return Err(corrupt_zip());
        }

        let name = decode_entry_name(&buf[name_start..name_end], (flags & FLAG_UTF8) != 0)?;
        let (uncompressed_size, local_header_offset) = resolve_zip64_fields(
            &buf[name_end..extra_end],
            uncompressed_32,
            compressed_32,
            offset_32,
        )?;

        total_uncompressed_size = total_uncompressed_size
            .checked_add(uncompressed_size)
            .ok_or_else(|| AppError::Validation("Archive size overflow".to_string()))?;

        let is_dir_name = name.ends_with('/') || name.ends_with('\\');
        entries.push(ZipCdEntry {
            local_header_offset,
            name,
            uncompressed_size,
            is_dir_name,
        });
        pos = next_pos;
    }

    entries.sort_by_key(|entry| entry.local_header_offset);
    // Entries are matched to the extraction stream by position. Two entries sharing one local
    // header can only come from a crafted archive and would desync names from contents.
    if entries
        .windows(2)
        .any(|pair| pair[0].local_header_offset == pair[1].local_header_offset)
    {
        return Err(corrupt_zip());
    }
    Ok(ZipCentralDirectory {
        entries,
        total_uncompressed_size,
    })
}

fn find_cd<R: Read + Seek>(reader: &mut R, total_len: u64) -> Result<Option<CdLocation>, AppError> {
    if total_len < EOCD_SIZE as u64 {
        return Ok(None);
    }
    let window = (MAX_EOCD_COMMENT + EOCD_SIZE as u64).min(total_len);
    let window_start = total_len - window;
    reader.seek(SeekFrom::Start(window_start))?;
    let mut buf = vec![0_u8; window as usize];
    reader.read_exact(&mut buf).map_err(|_| corrupt_zip())?;

    let sig = EOCD_SIG.to_le_bytes();
    let Some(eocd_rel) = buf.windows(EOCD_SIZE).rposition(|w| w[..4] == sig) else {
        return Ok(None);
    };
    let eocd = &buf[eocd_rel..];
    let entries_u16 = read_u16(eocd, 10);
    let size_u32 = read_u32(eocd, 12);
    let offset_u32 = read_u32(eocd, 16);

    if entries_u16 != 0xFFFF && size_u32 != 0xFFFF_FFFF && offset_u32 != 0xFFFF_FFFF {
        return Ok(Some(CdLocation {
            offset: offset_u32 as u64,
            size: size_u32 as u64,
            entries: entries_u16 as u64,
        }));
    }

    let eocd_abs = window_start + eocd_rel as u64;
    if eocd_abs < ZIP64_EOCD_LOCATOR_SIZE as u64 {
        return Ok(None);
    }
    reader.seek(SeekFrom::Start(eocd_abs - ZIP64_EOCD_LOCATOR_SIZE as u64))?;
    let mut loc = [0_u8; ZIP64_EOCD_LOCATOR_SIZE];
    reader.read_exact(&mut loc).map_err(|_| corrupt_zip())?;
    if read_u32(&loc, 0) != ZIP64_EOCD_LOCATOR_SIG {
        return Ok(None);
    }
    let zip64_eocd_offset = read_u64(&loc, 8);
    if zip64_eocd_offset
        .checked_add(ZIP64_EOCD_SIZE as u64)
        .is_none_or(|end| end > total_len)
    {
        return Err(corrupt_zip());
    }
    reader.seek(SeekFrom::Start(zip64_eocd_offset))?;
    let mut zeocd = [0_u8; ZIP64_EOCD_SIZE];
    reader.read_exact(&mut zeocd).map_err(|_| corrupt_zip())?;
    if read_u32(&zeocd, 0) != ZIP64_EOCD_SIG {
        return Ok(None);
    }
    Ok(Some(CdLocation {
        entries: read_u64(&zeocd, 24),
        size: read_u64(&zeocd, 40),
        offset: read_u64(&zeocd, 48),
    }))
}

fn resolve_zip64_fields(
    extra: &[u8],
    uncompressed_32: u32,
    compressed_32: u32,
    offset_32: u32,
) -> Result<(u64, u64), AppError> {
    let need_uncompressed = uncompressed_32 == 0xFFFF_FFFF;
    let need_compressed = compressed_32 == 0xFFFF_FFFF;
    let need_offset = offset_32 == 0xFFFF_FFFF;
    if !need_uncompressed && !need_compressed && !need_offset {
        return Ok((uncompressed_32 as u64, offset_32 as u64));
    }

    let mut pos = 0_usize;
    while pos + 4 <= extra.len() {
        let header_id = read_u16(extra, pos);
        let data_size = read_u16(extra, pos + 2) as usize;
        let data_start = pos + 4;
        let data_end = data_start + data_size;
        if data_end > extra.len() {
            return Err(corrupt_zip());
        }
        if header_id == 0x0001 {
            let mut cursor = data_start;
            let uncompressed = if need_uncompressed {
                read_u64_checked(extra, &mut cursor, data_end)?
            } else {
                uncompressed_32 as u64
            };
            if need_compressed {
                let _ = read_u64_checked(extra, &mut cursor, data_end)?;
            }
            let offset = if need_offset {
                read_u64_checked(extra, &mut cursor, data_end)?
            } else {
                offset_32 as u64
            };
            return Ok((uncompressed, offset));
        }
        pos = data_end;
    }
    Err(corrupt_zip())
}

fn read_u64_checked(buf: &[u8], cursor: &mut usize, end: usize) -> Result<u64, AppError> {
    if *cursor + 8 > end {
        return Err(corrupt_zip());
    }
    let value = read_u64(buf, *cursor);
    *cursor += 8;
    Ok(value)
}

fn decode_entry_name(raw: &[u8], is_utf8: bool) -> Result<String, AppError> {
    if is_utf8 {
        return std::str::from_utf8(raw).map(str::to_owned).map_err(|_| {
            AppError::Validation("ZIP archive contains invalid UTF-8 entry name".to_string())
        });
    }
    let mut decoded = String::with_capacity(raw.len());
    for &byte in raw {
        if byte < 0x80 {
            decoded.push(byte as char);
        } else {
            decoded.push(CP437_HIGH[(byte - 0x80) as usize]);
        }
    }
    Ok(decoded)
}

fn corrupt_zip() -> AppError {
    AppError::Validation("ZIP archive is corrupt".to_string())
}

fn read_u16(buf: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(buf[offset..offset + 2].try_into().unwrap())
}

fn read_u32(buf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(buf[offset..offset + 4].try_into().unwrap())
}

fn read_u64(buf: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(buf[offset..offset + 8].try_into().unwrap())
}
