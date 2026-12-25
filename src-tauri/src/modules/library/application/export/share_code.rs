//! Compact bounded share-code encoder/decoder for modpacks (GameBanana item IDs only).

use crate::shared::errors::AppError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const SHARE_CODE_PREFIX: &str = "EMMM1:";
const MAX_SHARE_CODE_BYTES: usize = 16 * 1024;
const MAX_SHARE_IDS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModpackSharePayload {
    pub v: u8,
    pub g: String,
    pub ids: Vec<u32>,
}

/// Encode validated positive GameBanana IDs into a compact offline `EMMM1:` share code.
pub fn encode_share_code(game_id: &str, gb_item_ids: &[u64]) -> Result<Option<String>, AppError> {
    let trimmed_game = game_id.trim();
    if trimmed_game.is_empty() {
        return Err(AppError::Validation(
            "Share code game id cannot be empty".to_string(),
        ));
    }

    let mut unique = BTreeSet::new();
    for id in gb_item_ids {
        if *id > 0 && *id <= u32::MAX as u64 {
            unique.insert(*id as u32);
        }
        if unique.len() > MAX_SHARE_IDS {
            return Err(AppError::Validation(format!(
                "Share code supports at most {MAX_SHARE_IDS} unique GameBanana mod IDs"
            )));
        }
    }

    if unique.is_empty() {
        return Ok(None);
    }

    let payload = ModpackSharePayload {
        v: 1,
        g: trimmed_game.to_string(),
        ids: unique.into_iter().collect(),
    };
    let json = serde_json::to_vec(&payload)
        .map_err(|err| AppError::Internal(format!("Failed to serialize share code: {err}")))?;
    let encoded = format!("{SHARE_CODE_PREFIX}{}", URL_SAFE_NO_PAD.encode(json));
    if encoded.len() > MAX_SHARE_CODE_BYTES {
        return Err(AppError::Validation(
            "Generated share code exceeds maximum safe payload size".to_string(),
        ));
    }
    Ok(Some(encoded))
}

/// Decode and strictly validate an `EMMM1:` share code without network access.
pub fn decode_share_code(raw: &str) -> Result<ModpackSharePayload, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Share code is empty".to_string()));
    }
    if trimmed.len() > MAX_SHARE_CODE_BYTES {
        return Err(AppError::Validation(
            "Share code exceeds maximum allowed length".to_string(),
        ));
    }
    let body = trimmed.strip_prefix(SHARE_CODE_PREFIX).ok_or_else(|| {
        AppError::Validation("Invalid share code prefix (expected EMMM1:)".to_string())
    })?;
    let bytes = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| AppError::Validation("Share code base64 payload is corrupted".to_string()))?;
    let payload: ModpackSharePayload = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::Validation("Share code JSON payload is invalid".to_string()))?;
    if payload.v != 1 {
        return Err(AppError::Validation(format!(
            "Unsupported share code version: {}",
            payload.v
        )));
    }
    if payload.g.trim().is_empty() {
        return Err(AppError::Validation(
            "Share code is missing game identifier".to_string(),
        ));
    }
    if payload.ids.is_empty() || payload.ids.len() > MAX_SHARE_IDS {
        return Err(AppError::Validation(format!(
            "Share code must contain between 1 and {MAX_SHARE_IDS} IDs"
        )));
    }
    let mut seen = BTreeSet::new();
    for id in &payload.ids {
        if *id == 0 {
            return Err(AppError::Validation(
                "Share code contains invalid zero mod ID".to_string(),
            ));
        }
        seen.insert(*id);
    }
    Ok(ModpackSharePayload {
        v: 1,
        g: payload.g.trim().to_string(),
        ids: seen.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_deduplicated_positive_ids() {
        let code = encode_share_code("gimi", &[42, 0, 7, 42, 100])
            .unwrap()
            .expect("share code");
        assert!(code.starts_with("EMMM1:"));
        let decoded = decode_share_code(&code).unwrap();
        assert_eq!(
            decoded,
            ModpackSharePayload {
                v: 1,
                g: "gimi".to_string(),
                ids: vec![7, 42, 100],
            }
        );
    }

    #[test]
    fn rejects_invalid_prefix_and_oversized_payload() {
        assert!(decode_share_code("BAD:abc").is_err());
        let huge = format!("EMMM1:{}", "A".repeat(MAX_SHARE_CODE_BYTES + 10));
        assert!(decode_share_code(&huge).is_err());
        assert_eq!(encode_share_code("gimi", &[]).unwrap(), None);
    }
}
