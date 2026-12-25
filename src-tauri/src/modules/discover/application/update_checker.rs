use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Semaphore;

use crate::modules::browser::api::BrowserDownloadDto;
use crate::modules::discover::adapters::sqlite::mod_update_checks::{
    dismiss_mod_update as db_dismiss, get_mod_update_gb_item, list_mod_updates as db_list,
    list_mods_with_gb_provenance, list_stored_check_states, persist_update_policy_state,
    prune_orphaned_mod_updates, upsert_mod_update_check, PolicyStatePatch, UpsertModUpdateRow,
};
use crate::modules::discover::application::{client, download};
use crate::modules::discover::domain::{
    compute_mod_fingerprint, diff_mod_files, evaluate_ignore_decision, evaluate_local_modification,
    filter_newer_non_replacement_files, match_dropped_archive_md5, should_clear_accepted_changes,
    AcceptedLocalChanges, DiscoverDownloadRequest, LocalModificationState, ModContentFingerprint,
    ModUpdateCheckDto, ModUpdateCheckSummaryDto, ModUpdateConfidence, ModUpdateDiffDto,
    ModUpdateFileChangeKind, ModUpdateFileEntryDto, ModUpdateStatus, UpdateIgnoreState,
};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;

const MAX_CONCURRENT_CHECKS: usize = 4;
const RECENT_CHECK_COOLDOWN_MINUTES: i64 = 15;
const INDEX_SNAPSHOT_CLOCK_SKEW_SECS: u64 = 300;
const UPDATES_CHANGED_EVENT: &str = "mod-updates:changed";
const UPDATES_PROGRESS_EVENT: &str = "mod-updates:progress";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModUpdateProgressPayload<'a> {
    game_id: &'a str,
    checked: u32,
    total: u32,
    updates_found: u32,
}

fn checked_recently(last_checked_at: &str) -> bool {
    DateTime::parse_from_rfc3339(last_checked_at)
        .ok()
        .is_some_and(|dt| {
            Utc::now().signed_duration_since(dt.with_timezone(&Utc))
                < Duration::minutes(RECENT_CHECK_COOLDOWN_MINUTES)
        })
}

fn should_skip_via_index_snapshot(
    snapshot: Option<&client::ModIndexSnapshot>,
    gb_item_id: u64,
    prev_status: Option<ModUpdateStatus>,
    prev_remote_date_modified: Option<u64>,
    prev_last_checked_at: Option<&str>,
    needs_dropped_md5_match: bool,
) -> bool {
    if needs_dropped_md5_match || prev_status == Some(ModUpdateStatus::Error) {
        return false;
    }
    let Some(snap) = snapshot.filter(|s| !s.timestamps.is_empty()) else {
        return false;
    };
    let Some(prev_remote_ts) = prev_remote_date_modified.filter(|&ts| ts > 0) else {
        return false;
    };
    if let Some(&remote_ts) = snap.timestamps.get(&gb_item_id) {
        return remote_ts > 0 && remote_ts <= prev_remote_ts;
    }
    if snap.reached_end {
        return true;
    }
    if snap.oldest_ts == 0 {
        return false;
    }
    prev_last_checked_at
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|dt| dt.timestamp())
        .is_some_and(|checked_ts| {
            checked_ts > 0
                && (checked_ts as u64).saturating_sub(INDEX_SNAPSHOT_CLOCK_SKEW_SECS)
                    > snap.oldest_ts
        })
}

pub async fn check_mod_updates(
    app: &AppHandle,
    db: &SqlitePool,
    game_id: &str,
    mod_ids: Option<&[String]>,
    force: bool,
) -> Result<ModUpdateCheckSummaryDto, AppError> {
    let _ = prune_orphaned_mod_updates(db, game_id).await;
    let mods_root = app
        .try_state::<ConfigService>()
        .and_then(|cfg| cfg.mods_root_for(game_id));
    let candidates =
        list_mods_with_gb_provenance(db, game_id, mods_root.as_deref(), mod_ids).await?;
    let existing_states = list_stored_check_states(db, game_id).await?;
    let mut peer_file_ids_by_gb_item: std::collections::HashMap<
        u64,
        std::collections::BTreeSet<u64>,
    > = std::collections::HashMap::new();
    for prov in &candidates {
        if let Some(fid) = prov.local_file_id {
            peer_file_ids_by_gb_item
                .entry(prov.gb_item_id)
                .or_default()
                .insert(fid);
        }
    }
    let mod_paths_by_id: std::collections::HashMap<String, String> = {
        use sqlx::Row;
        let rows = sqlx::query("SELECT id, folder_path FROM mods WHERE game_id = ?")
            .bind(game_id)
            .fetch_all(db)
            .await
            .unwrap_or_default();
        rows.into_iter()
            .filter_map(|r| {
                Some((
                    r.try_get::<String, _>("id").ok()?,
                    r.try_get::<String, _>("folder_path").ok()?,
                ))
            })
            .collect()
    };
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_CHECKS));

    let mut handles = Vec::with_capacity(candidates.len());
    let mut skipped_recent: u32 = 0;

    // Fast pre-index pass so automatic checks avoid hammering /ProfilePage for unchanged mods.
    let index_snapshot: Option<client::ModIndexSnapshot> = if !force && !candidates.is_empty() {
        let game_type = crate::modules::games::api::sqlite::game::get_game_type(db, game_id)
            .await
            .ok()
            .flatten();
        if let Some(gt) = game_type {
            let gb_game_id = crate::modules::matching::api::deep_matcher::analysis::gamebanana::GameBananaGame::from_game_type(gt).game_id();
            if gb_game_id > 0 {
                client::get_game_mod_index_snapshot(gb_game_id, 3)
                    .await
                    .ok()
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    for prov in candidates {
        if !force {
            if let Some(prev) = existing_states.get(&prov.mod_id) {
                if prev.status != ModUpdateStatus::Error && checked_recently(&prev.last_checked_at)
                {
                    skipped_recent = skipped_recent.saturating_add(1);
                    continue;
                }
                let needs_md5_match =
                    prov.local_file_md5.is_none() && prev.dropped_archive_md5.is_some();
                if should_skip_via_index_snapshot(
                    index_snapshot.as_ref(),
                    prov.gb_item_id,
                    Some(prev.status),
                    prev.remote_date_modified,
                    Some(&prev.last_checked_at),
                    needs_md5_match,
                ) {
                    skipped_recent = skipped_recent.saturating_add(1);
                    continue;
                }
            }
        }
        let permit = Arc::clone(&semaphore);
        let prev = existing_states.get(&prov.mod_id);
        let prev_status = prev.map(|s| s.status);
        let prev_remote_mod = prev.and_then(|s| s.remote_date_modified);
        let prev_diff_json = prev.map(|s| s.diff_json.clone());
        let prev_ignore = UpdateIgnoreState {
            ignored_signature: prev.and_then(|s| s.ignored_signature.clone()),
            prearmed_next_update: prev.is_some_and(|s| s.prearmed_next_update),
        };
        let prev_baseline = prev.and_then(|s| {
            Some(ModContentFingerprint {
                content_mtime_secs: s.baseline_content_mtime?,
                ini_blake3: s.baseline_ini_hash.clone()?,
            })
        });
        let prev_accepted = prev.and_then(|s| {
            Some(AcceptedLocalChanges {
                content_mtime_secs: s.accepted_local_mtime?,
                ini_blake3: s.accepted_local_ini_hash.clone()?,
            })
        });
        let prev_dropped_md5 = prev.and_then(|s| s.dropped_archive_md5.clone());
        let mod_folder_path = mod_paths_by_id.get(&prov.mod_id).cloned();
        handles.push(tokio::spawn(async move {
            let _guard = permit.acquire_owned().await.ok();
            let result = client::get_mod_detail(prov.gb_item_id).await;
            let disk_fp = mod_folder_path
                .map(std::path::PathBuf::from)
                .and_then(|p| compute_mod_fingerprint(&p));
            (
                prov,
                prev_status,
                prev_remote_mod,
                prev_diff_json,
                prev_ignore,
                prev_baseline,
                prev_accepted,
                prev_dropped_md5,
                disk_fp,
                result,
            )
        }));
    }

    let total = handles.len() as u32;
    let mut checked: u32 = 0;
    let mut updates_found_live: u32 = 0;
    let mut errors: u32 = 0;

    for handle in handles {
        let Ok((
            mut prov,
            prev_status,
            prev_remote_mod,
            prev_diff_json,
            prev_ignore,
            prev_baseline,
            prev_accepted,
            prev_dropped_md5,
            disk_fp,
            result,
        )) = handle.await
        else {
            errors = errors.saturating_add(1);
            checked = checked.saturating_add(1);
            continue;
        };
        checked = checked.saturating_add(1);
        let now = Utc::now().to_rfc3339();

        match result {
            Ok(detail) => {
                // Identify manually dropped archive MD5 against remote file list if unlinked.
                let matched_dropped = if prov.local_file_md5.is_none() {
                    prev_dropped_md5
                        .as_deref()
                        .and_then(|md5| match_dropped_archive_md5(md5, &detail.files))
                } else {
                    None
                };
                if let Some(matched) = matched_dropped {
                    prov.local_file_id = Some(matched.id);
                    prov.local_file_md5 = matched.md5.clone();
                    prov.local_date_added = Some(matched.date_added);
                }

                let (diff, confidence) = diff_mod_files(&prov, &detail);
                let has_updates = diff.has_updates();
                let new_diff_json = serde_json::to_string(&diff).unwrap_or_default();
                let candidate_ids: Vec<u64> = diff
                    .added
                    .iter()
                    .chain(diff.changed.iter())
                    .map(|f| f.file_id)
                    .collect();
                let ignore_eval = evaluate_ignore_decision(&prev_ignore, &candidate_ids);
                let still_dismissed = ignore_eval.should_suppress
                    || (prev_status == Some(ModUpdateStatus::Dismissed)
                        && prev_remote_mod == Some(detail.date_modified)
                        && prev_diff_json.as_deref() == Some(new_diff_json.as_str()));
                let status = if !has_updates {
                    ModUpdateStatus::UpToDate
                } else if still_dismissed {
                    ModUpdateStatus::Dismissed
                } else {
                    updates_found_live = updates_found_live.saturating_add(1);
                    ModUpdateStatus::Available
                };

                let (clear_accepted, modified_locally, seed_baseline) = match disk_fp.as_ref() {
                    Some(cur) => {
                        let clear = should_clear_accepted_changes(cur, prev_accepted.as_ref());
                        let effective_accepted = if clear { None } else { prev_accepted.as_ref() };
                        let mod_state = evaluate_local_modification(
                            cur,
                            prev_baseline.as_ref(),
                            effective_accepted,
                        );
                        (
                            clear,
                            mod_state == LocalModificationState::ModifiedLocally,
                            if prev_baseline.is_none() {
                                Some(cur)
                            } else {
                                None
                            },
                        )
                    }
                    None => (false, false, None),
                };

                let direct_ids: std::collections::BTreeSet<u64> =
                    candidate_ids.iter().copied().collect();
                let mut peer_ids = peer_file_ids_by_gb_item
                    .get(&prov.gb_item_id)
                    .cloned()
                    .unwrap_or_default();
                if let Some(own_id) = prov.local_file_id {
                    peer_ids.remove(&own_id);
                }
                let empty_dismissed = std::collections::BTreeSet::new();
                let newer_files: Vec<ModUpdateFileEntryDto> = filter_newer_non_replacement_files(
                    &detail.files,
                    prov.local_date_added.unwrap_or(0),
                    &direct_ids,
                    &peer_ids,
                    &empty_dismissed,
                )
                .into_iter()
                .map(|f| ModUpdateFileEntryDto {
                    file_id: f.id,
                    file_name: f.file_name.clone(),
                    filesize: f.filesize,
                    download_url: f.download_url.clone(),
                    md5: f.md5.clone(),
                    date_added: f.date_added,
                    change_kind: ModUpdateFileChangeKind::Added,
                })
                .collect();
                let newer_json =
                    serde_json::to_string(&newer_files).unwrap_or_else(|_| "[]".into());

                upsert_mod_update_check(
                    db,
                    &UpsertModUpdateRow {
                        mod_id: &prov.mod_id,
                        game_id: &prov.game_id,
                        gb_item_id: prov.gb_item_id,
                        local_file_id: prov.local_file_id,
                        local_file_md5: prov.local_file_md5.as_deref(),
                        local_date_added: prov.local_date_added,
                        local_version: prov.local_version.as_deref(),
                        remote_date_modified: Some(detail.date_modified),
                        remote_version: detail.version.as_deref(),
                        diff: &diff,
                        status,
                        confidence,
                        last_checked_at: &now,
                        last_error: None,
                    },
                )
                .await?;

                persist_update_policy_state(
                    db,
                    &prov.mod_id,
                    &PolicyStatePatch {
                        baseline_content_mtime: seed_baseline.map(|fp| fp.content_mtime_secs),
                        baseline_ini_hash: seed_baseline.map(|fp| fp.ini_blake3.as_str()),
                        clear_accepted,
                        ignored_signature: ignore_eval.next_state.ignored_signature.as_deref(),
                        prearmed_next_update: ignore_eval.next_state.prearmed_next_update,
                        modified_locally,
                        available_newer_files_json: &newer_json,
                        clear_dropped_md5: matched_dropped.is_some(),
                    },
                )
                .await?;
            }
            Err(err) => {
                errors = errors.saturating_add(1);
                let empty_diff = ModUpdateDiffDto::default();
                let message = err.to_string();
                upsert_mod_update_check(
                    db,
                    &UpsertModUpdateRow {
                        mod_id: &prov.mod_id,
                        game_id: &prov.game_id,
                        gb_item_id: prov.gb_item_id,
                        local_file_id: prov.local_file_id,
                        local_file_md5: prov.local_file_md5.as_deref(),
                        local_date_added: prov.local_date_added,
                        local_version: prov.local_version.as_deref(),
                        remote_date_modified: prev_remote_mod,
                        remote_version: None,
                        diff: &empty_diff,
                        status: ModUpdateStatus::Error,
                        confidence: ModUpdateConfidence::TimestampOnly,
                        last_checked_at: &now,
                        last_error: Some(&message),
                    },
                )
                .await?;
            }
        }

        let _ = app.emit(
            UPDATES_PROGRESS_EVENT,
            ModUpdateProgressPayload {
                game_id,
                checked,
                total,
                updates_found: updates_found_live,
            },
        );
    }

    let items = db_list(db, game_id).await?;
    let updates_found = items
        .iter()
        .filter(|item| item.status == ModUpdateStatus::Available)
        .count() as u32;

    if checked > 0 {
        let _ = app.emit(UPDATES_CHANGED_EVENT, game_id);
    }

    Ok(ModUpdateCheckSummaryDto {
        checked,
        updates_found,
        errors,
        skipped_recent,
        items,
    })
}

pub async fn list_mod_updates(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<ModUpdateCheckDto>, AppError> {
    db_list(db, game_id).await
}

pub async fn dismiss_mod_update(
    app: &AppHandle,
    db: &SqlitePool,
    mod_id: &str,
) -> Result<bool, AppError> {
    let updated = db_dismiss(db, mod_id).await?;
    if updated {
        if let Some((game_id, _)) = get_mod_update_gb_item(db, mod_id).await? {
            let _ = app.emit(UPDATES_CHANGED_EVENT, game_id);
        }
    }
    Ok(updated)
}

pub async fn download_mod_update_file(
    app: &AppHandle,
    db: &SqlitePool,
    mod_id: &str,
    file_id: u64,
) -> Result<BrowserDownloadDto, AppError> {
    let (game_id, gb_item_id) = get_mod_update_gb_item(db, mod_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Mod update entry '{mod_id}'")))?;
    let detail = client::get_mod_detail(gb_item_id).await?;
    let file = detail
        .files
        .into_iter()
        .find(|entry| entry.id == file_id)
        .ok_or_else(|| {
            AppError::NotFound(format!("File #{file_id} on GameBanana mod #{gb_item_id}"))
        })?;

    download::enqueue_discover_download(
        app,
        db,
        DiscoverDownloadRequest {
            game_id,
            mod_id: detail.id,
            file_id: file.id,
            download_url: file.download_url,
            file_name: file.file_name,
            mod_name: detail.name,
            author_name: Some(detail.author_name),
            category_name: Some(detail.category_name),
            thumbnail_url: detail.thumbnail_url,
            preferred_object_id: None,
            file_md5: file.md5,
            date_added: Some(file.date_added),
            date_modified: Some(detail.date_modified),
            version: detail.version,
            replaces_mod_id: Some(mod_id.to_string()),
            expected_file_size: (file.filesize > 0).then_some(file.filesize),
        },
    )
    .await
}

static AUTO_UPDATE_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Pure UTC calendar-day schedule predicate for opt-in GameBanana update sweeps.
pub fn should_run_auto_update(
    config: &crate::modules::settings::api::config::DiscoverAutoUpdateConfig,
    today_utc: chrono::NaiveDate,
) -> bool {
    if !config.enabled {
        return false;
    }
    let interval = u64::from(config.interval_days.clamp(1, 365));
    let Some(last_raw) = config
        .last_run_utc_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return true;
    };
    let Ok(last_date) = chrono::NaiveDate::parse_from_str(last_raw, "%Y-%m-%d") else {
        return true;
    };
    let Some(due_date) = last_date.checked_add_days(chrono::Days::new(interval)) else {
        return false;
    };
    today_utc >= due_date
}

/// Spawn the delayed opt-in startup auto-update sweep; cancels promptly on exit flag.
pub fn spawn_auto_update_scheduler(app: AppHandle, stop_flag: Arc<std::sync::atomic::AtomicBool>) {
    tauri::async_runtime::spawn(async move {
        for _ in 0..15 {
            if stop_flag.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        let (Some(cfg), Some(pool)) = (
            app.try_state::<ConfigService>(),
            app.try_state::<SqlitePool>(),
        ) else {
            return;
        };
        let settings = cfg.get_settings();
        let today = Utc::now().date_naive();
        if !should_run_auto_update(&settings.discover_auto_update, today) {
            return;
        }
        if AUTO_UPDATE_IN_FLIGHT
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            return;
        }
        struct InFlightGuard;
        impl Drop for InFlightGuard {
            fn drop(&mut self) {
                AUTO_UPDATE_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
            }
        }
        let _in_flight_guard = InFlightGuard;
        let game_ids: Vec<String> = if settings.discover_auto_update.check_all_games {
            settings.games.iter().map(|g| g.id.clone()).collect()
        } else if let Some(active) = settings.active_game_id.clone() {
            vec![active]
        } else {
            Vec::new()
        };
        let mut all_ok = !game_ids.is_empty();
        for game_id in game_ids {
            if stop_flag.load(std::sync::atomic::Ordering::Acquire) {
                all_ok = false;
                break;
            }
            match check_mod_updates(&app, pool.inner(), &game_id, None, false).await {
                Ok(summary) => {
                    if summary.checked > 0 && summary.errors == summary.checked {
                        log::warn!(
                            "Scheduled GameBanana update check errored for all {} mod(s) in '{game_id}'",
                            summary.checked
                        );
                        all_ok = false;
                    }
                }
                Err(err) => {
                    log::warn!("Scheduled GameBanana update check failed for '{game_id}': {err}");
                    all_ok = false;
                }
            }
        }
        drop(_in_flight_guard);
        if all_ok && !stop_flag.load(std::sync::atomic::Ordering::Acquire) {
            let today_str = today.format("%Y-%m-%d").to_string();
            if let Err(err) = cfg.update_settings(|s| {
                s.discover_auto_update.last_run_utc_date = Some(today_str);
                Ok(())
            }) {
                log::warn!("Failed to persist scheduled GameBanana auto-update date: {err}");
            }
        }
    });
}

#[cfg(test)]
mod auto_update_tests {
    use super::{should_run_auto_update, should_skip_via_index_snapshot};
    use crate::modules::discover::application::client::ModIndexSnapshot;
    use crate::modules::discover::domain::ModUpdateStatus;
    use crate::modules::settings::api::config::DiscoverAutoUpdateConfig;
    use chrono::NaiveDate;

    #[test]
    fn skips_unchanged_mods_via_index_snapshot_safely() {
        let mut snap = ModIndexSnapshot {
            oldest_ts: 1_700_000_000,
            reached_end: false,
            ..Default::default()
        };
        snap.timestamps.insert(10, 1_700_000_500);
        snap.timestamps.insert(20, 1_700_001_000);

        // Seen in index with identical timestamp -> skip.
        assert!(should_skip_via_index_snapshot(
            Some(&snap),
            10,
            Some(ModUpdateStatus::UpToDate),
            Some(1_700_000_500),
            Some("2023-11-15T00:00:00Z"),
            false
        ));
        // Seen in index with newer timestamp -> check.
        assert!(!should_skip_via_index_snapshot(
            Some(&snap),
            20,
            Some(ModUpdateStatus::UpToDate),
            Some(1_700_000_500),
            Some("2023-11-15T00:00:00Z"),
            false
        ));
        // Not in index, last checked AFTER oldest_ts -> cannot have risen into top window -> skip.
        assert!(should_skip_via_index_snapshot(
            Some(&snap),
            999,
            Some(ModUpdateStatus::UpToDate),
            Some(1_600_000_000),
            Some("2023-11-15T00:00:00Z"),
            false
        ));
        // Not in index, last checked BEFORE oldest_ts -> must check.
        assert!(!should_skip_via_index_snapshot(
            Some(&snap),
            999,
            Some(ModUpdateStatus::UpToDate),
            Some(1_600_000_000),
            Some("2023-11-10T00:00:00Z"),
            false
        ));
        // Never skip Error rows or pending dropped MD5 matches.
        assert!(!should_skip_via_index_snapshot(
            Some(&snap),
            10,
            Some(ModUpdateStatus::Error),
            Some(1_700_000_500),
            Some("2023-11-15T00:00:00Z"),
            false
        ));
        assert!(!should_skip_via_index_snapshot(
            Some(&snap),
            10,
            Some(ModUpdateStatus::UpToDate),
            Some(1_700_000_500),
            Some("2023-11-15T00:00:00Z"),
            true
        ));
        // Empty snapshot must never skip mods even if reached_end is set.
        let empty_snap = ModIndexSnapshot {
            reached_end: true,
            ..Default::default()
        };
        assert!(!should_skip_via_index_snapshot(
            Some(&empty_snap),
            10,
            Some(ModUpdateStatus::UpToDate),
            Some(1_700_000_500),
            Some("2023-11-15T00:00:00Z"),
            false
        ));
    }

    #[test]
    fn evaluates_calendar_day_boundaries_and_clamps_interval() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        assert!(!should_run_auto_update(
            &DiscoverAutoUpdateConfig::default(),
            today
        ));
        let due_none = DiscoverAutoUpdateConfig {
            enabled: true,
            interval_days: 7,
            last_run_utc_date: None,
            check_all_games: true,
        };
        assert!(should_run_auto_update(&due_none, today));

        let not_due = DiscoverAutoUpdateConfig {
            enabled: true,
            interval_days: 7,
            last_run_utc_date: Some("2026-12-14".into()),
            check_all_games: true,
        };
        assert!(!should_run_auto_update(&not_due, today));

        let exact_due = DiscoverAutoUpdateConfig {
            enabled: true,
            interval_days: 7,
            last_run_utc_date: Some("2026-12-13".into()),
            check_all_games: true,
        };
        assert!(should_run_auto_update(&exact_due, today));

        let clamped_zero = DiscoverAutoUpdateConfig {
            enabled: true,
            interval_days: 0,
            last_run_utc_date: Some("2026-12-20".into()),
            check_all_games: true,
        };
        assert!(!should_run_auto_update(&clamped_zero, today));

        let corrupt = DiscoverAutoUpdateConfig {
            enabled: true,
            interval_days: 7,
            last_run_utc_date: Some("not-a-date".into()),
            check_all_games: true,
        };
        assert!(should_run_auto_update(&corrupt, today));
    }
}
