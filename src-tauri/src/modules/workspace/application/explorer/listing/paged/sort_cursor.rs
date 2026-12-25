use super::{
    CandidateSortKey, ExplorerCursor, ListingCandidate, CURSOR_VERSION,
    MAX_RESOLVED_SELECTION_PATHS,
};
use crate::modules::workspace::domain::workspace::{
    WorkspaceExplorerQuery, WorkspaceExplorerSortField, WorkspaceExplorerSortOrder,
};
use crate::shared::errors::AppError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use std::cmp::Ordering;
use std::path::Path;

pub(super) fn compare_candidates(
    left: &ListingCandidate,
    right: &ListingCandidate,
    query: &WorkspaceExplorerQuery,
) -> Ordering {
    compare_sort_keys(&left.sort_key, &right.sort_key, query)
}

pub(super) fn compare_sort_keys(
    left: &CandidateSortKey,
    right: &CandidateSortKey,
    query: &WorkspaceExplorerQuery,
) -> Ordering {
    right
        .is_enabled
        .cmp(&left.is_enabled)
        .then_with(|| right.is_favorite.cmp(&left.is_favorite))
        .then_with(|| right.is_container.cmp(&left.is_container))
        .then_with(|| {
            let ordering = match query.sort_field {
                WorkspaceExplorerSortField::Name => left.name_key.cmp(&right.name_key),
                WorkspaceExplorerSortField::ModifiedAt => left.modified_at.cmp(&right.modified_at),
                WorkspaceExplorerSortField::SizeBytes => left.size_bytes.cmp(&right.size_bytes),
            };
            apply_sort_order(ordering, query.sort_order)
        })
        .then_with(|| apply_sort_order(left.name_key.cmp(&right.name_key), query.sort_order))
        .then_with(|| left.path_key.cmp(&right.path_key))
}

pub(super) fn apply_sort_order(
    ordering: Ordering,
    sort_order: WorkspaceExplorerSortOrder,
) -> Ordering {
    match sort_order {
        WorkspaceExplorerSortOrder::Asc => ordering,
        WorkspaceExplorerSortOrder::Desc => ordering.reverse(),
    }
}

pub(super) fn physical_path_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

pub(super) fn query_fingerprint(query: &WorkspaceExplorerQuery) -> Result<String, AppError> {
    let bytes = serde_json::to_vec(query).map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

pub(super) fn encode_cursor(
    query_fingerprint: &str,
    snapshot_id: &str,
    offset: usize,
) -> Result<String, AppError> {
    let payload = ExplorerCursor {
        version: CURSOR_VERSION,
        query_fingerprint: query_fingerprint.to_string(),
        snapshot_id: snapshot_id.to_string(),
        offset,
    };
    let bytes =
        serde_json::to_vec(&payload).map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn decode_cursor(
    cursor: &str,
    query_fingerprint: &str,
) -> Result<ExplorerCursor, AppError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| AppError::ExplorerSnapshotExpired)?;
    let payload = serde_json::from_slice::<ExplorerCursor>(&bytes)
        .map_err(|_| AppError::ExplorerSnapshotExpired)?;
    if payload.version != CURSOR_VERSION || payload.query_fingerprint != query_fingerprint {
        return Err(AppError::ExplorerSnapshotExpired);
    }
    Ok(payload)
}

pub(super) fn selection_limit_error() -> AppError {
    AppError::Validation(format!(
        "Bulk operations support at most {MAX_RESOLVED_SELECTION_PATHS} paths"
    ))
}
