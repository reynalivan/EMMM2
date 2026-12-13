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
pub fn extract_hashes_from_ini_text(text: &str) -> Vec<String> {
    let mut hashes = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();

        // Split on '=' to separate key and value. No pre-filter on the whole
        // line: it would allocate a lowercased copy of every line in the file
        // to answer a question the key check below answers exactly.
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };

        if !key.trim().eq_ignore_ascii_case("hash") {
            continue;
        }

        let value = value.trim();
        if value.is_empty() {
            continue;
        }

        // Normalize and validate hash
        if let Some(normalized) = normalize_hash(value) {
            hashes.push(normalized);
        }
    }

    hashes
}

/// Normalize a hash value to lowercase 8-hex.
///
/// Handles:
/// - Strip `0x` prefix
/// - Trim leading zeros (16-hex -> last 8)
/// - Validate hex characters
fn normalize_hash(raw: &str) -> Option<String> {
    let mut value = raw.trim().to_string();

    // Remove `0x` or `0X` prefix
    if value.len() > 2 && value.to_lowercase().starts_with("0x") {
        value = value[2..].to_string();
    }

    // If 16-hex (32 chars), take last 8
    if value.len() == 16 {
        value = value[8..].to_string();
    }

    // Validate: must be exactly 8 hex digits
    if value.len() != 8 {
        return None;
    }

    let lower = value.to_lowercase();

    // Check all chars are valid hex
    if !lower.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }

    Some(lower)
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
            let mut bytes = Vec::with_capacity(cap);
            File::open(path)?.take(cap as u64).read_to_end(&mut bytes)?;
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
