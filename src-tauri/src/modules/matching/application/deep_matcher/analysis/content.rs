//! Deep content signal extraction for staged matcher.
//!
//! Provides:
//! - Robust hash extraction from INI text with fallback decoding
//! - INI structural tokenization (stubs for Task 7+)
//! - Deep signal collector with budgets (stubs for Task 8+)

use crate::shared::errors::ScannerError;
use std::fs::File;
use std::io::Read;
use std::path::Path;
mod signal_collector;
mod tokenizer;

pub use signal_collector::{
    collect_deep_signals, FolderSignals, FULL_MAX_INI_FILES, FULL_MAX_NAME_ITEMS,
    FULL_MAX_TOTAL_INI_BYTES, QUICK_MAX_INI_BYTES_PER_FILE, QUICK_MAX_INI_FILES,
    QUICK_MAX_NAME_ITEMS,
};
pub use tokenizer::{
    extract_structural_ini_tokens, IniTokenBuckets, IniTokenizationConfig, PreparedTokenFilters,
};

/// Extract hashes from raw INI text.
///
/// Accepts:
/// - `hash = d94c8962` (plain 8-hex)
/// - `hash=0xd94c8962` (0x prefix)
/// - `hash = 00000000d94c8962` (16-hex, takes last 8)
///
/// Returns lowercase 8-hex strings only. Invalid tokens ignored.
///
/// # Covers: Task 6 - Hash Extraction
fn is_shader_override_section(section_name: &str) -> bool {
    section_name
        .trim()
        .get(..14)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("shaderoverride"))
}

fn strip_ini_inline_comment(value: &str) -> &str {
    let cutoff = value.find([';', '#']).unwrap_or(value.len());
    value[..cutoff].trim()
}

pub fn extract_hashes_from_ini_text(text: &str) -> Vec<String> {
    let mut hashes = Vec::new();
    let mut in_shader_override = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with(';')
            || trimmed.starts_with('#')
            || trimmed.starts_with("//")
        {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix('[') {
            if let Some(header) = rest.split(']').next() {
                in_shader_override = is_shader_override_section(header);
                continue;
            }
        }

        if in_shader_override {
            continue;
        }

        // Split on '=' to separate key and value. No pre-filter on the whole
        // line: it would allocate a lowercased copy of every line in the file
        // to answer a question the key check below answers exactly.
        let Some((key, raw_value)) = trimmed.split_once('=') else {
            continue;
        };

        if !key.trim().eq_ignore_ascii_case("hash") {
            continue;
        }

        let value = strip_ini_inline_comment(raw_value);
        if value.is_empty() {
            continue;
        }

        // Normalize and validate single or comma-separated hashes
        if let Some(normalized) = super::indexes::normalize_hash(value) {
            hashes.push(normalized);
        } else if value.contains(',') {
            for part in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(normalized) = super::indexes::normalize_hash(part) {
                    hashes.push(normalized);
                }
            }
        }
    }

    hashes
}

#[cfg(test)]
fn normalize_hash(raw: &str) -> Option<String> {
    super::indexes::normalize_hash(raw)
}

/// Decode INI file content with UTF-8 first, then UTF-16 LE / lossy fallback.
///
/// Tries:
/// 1. UTF-8 decode
/// 2. UTF-16 LE decode
/// 3. UTF-8 lossy conversion
///
/// Never panics; always returns a usable string.
///
/// # Covers: Task 6 - INI Decode Fallback
pub fn decode_ini_content(path: &Path) -> Result<String, ScannerError> {
    decode_ini_content_with_cap(path, None)
}

pub(crate) fn decode_ini_content_with_cap(
    path: &Path,
    max_bytes: Option<usize>,
) -> Result<String, ScannerError> {
    let bytes = match max_bytes {
        Some(cap) => {
            let file = File::open(path)?;
            let reserve = file
                .metadata()
                .ok()
                .map(|m| m.len().min(cap as u64) as usize)
                .unwrap_or(0);
            let mut bytes = Vec::with_capacity(reserve);
            file.take(cap as u64).read_to_end(&mut bytes)?;
            bytes
        }
        None => std::fs::read(path)?,
    };

    Ok(decode_ini_bytes(&bytes))
}

fn decode_ini_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    // Try UTF-8 first
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }

    // Try UTF-16 LE only when BOM-prefixed or exhibiting a UTF-16 LE NUL-byte pattern.
    if is_likely_utf16_le(bytes) {
        let utf16_bytes = if bytes.starts_with(&[0xFF, 0xFE]) {
            &bytes[2..]
        } else {
            bytes
        };
        if let Ok(text) = decode_utf16_le(utf16_bytes) {
            return text;
        }
    }

    // Fall back to lossy UTF-8
    String::from_utf8_lossy(bytes).to_string()
}

fn is_likely_utf16_le(bytes: &[u8]) -> bool {
    if !bytes.len().is_multiple_of(2) || bytes.len() < 2 {
        return false;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return true;
    }
    let sample_pairs = (bytes.len() / 2).min(32);
    if sample_pairs < 2 {
        return false;
    }
    let odd_nuls = (0..sample_pairs).filter(|&i| bytes[i * 2 + 1] == 0).count();
    odd_nuls * 2 >= sample_pairs
}

/// Decode UTF-16 LE bytes to String.
fn decode_utf16_le(bytes: &[u8]) -> Result<String, ScannerError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(ScannerError::Validation(
            "Odd byte count for UTF-16".to_string(),
        ));
    }

    let mut result = String::new();
    for chunk in bytes.as_chunks::<2>().0 {
        let word = u16::from_le_bytes([chunk[0], chunk[1]]);
        match char::from_u32(word as u32) {
            Some(c) => result.push(c),
            None => {
                // Replace invalid surrogates with replacement char
                result.push('\u{FFFD}');
            }
        }
    }

    Ok(result)
}

#[cfg(test)]
#[path = "../tests/analysis/content_tests.rs"]
mod tests;
