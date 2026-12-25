use super::*;

pub(super) async fn catalog_app_data_dir(pool: &SqlitePool) -> Result<PathBuf, AppError> {
    let rows = sqlx::query("PRAGMA database_list").fetch_all(pool).await?;
    let file = rows
        .iter()
        .find(|row| row.try_get::<String, _>("name").ok().as_deref() == Some("main"))
        .and_then(|row| row.try_get::<String, _>("file").ok())
        .filter(|file| !file.trim().is_empty())
        .ok_or_else(|| {
            AppError::Internal("Could not resolve the app data directory".to_string())
        })?;
    PathBuf::from(file)
        .parent()
        .map(PathBuf::from)
        .ok_or_else(|| AppError::Internal("App database has no parent directory".to_string()))
}

pub(super) fn kv_entries_from_catalog(
    entries: Vec<crate::modules::workspace::api::scanner::master_db::CatalogKeyviewerEntry>,
    preflight: &RuntimePreflight,
) -> Vec<matcher::KvObjectEntry> {
    entries
        .into_iter()
        .filter(|entry| !entry.object_type.eq_ignore_ascii_case("other"))
        .filter_map(|entry| {
            let mut skin_hashes: HashMap<String, Vec<String>> = HashMap::new();
            let runtime_targets: Vec<RuntimeTarget> = entry
                .runtime_targets
                .into_iter()
                .filter_map(|mut target| {
                    let callback_slot = target_callback_slot(&target)?;
                    if target_is_supported_by_runtime(&target, preflight) {
                        target.hash = target.hash.to_ascii_lowercase();
                        target.slot = Some(callback_slot);
                        Some(target)
                    } else {
                        None
                    }
                })
                .collect();
            for target in &runtime_targets {
                skin_hashes
                    .entry(target.variant.clone())
                    .or_default()
                    .push(target.hash.to_ascii_lowercase());
            }
            for hashes in skin_hashes.values_mut() {
                hashes.sort_unstable();
                hashes.dedup();
            }
            let code_hashes: Vec<String> = skin_hashes
                .values()
                .flatten()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            (!code_hashes.is_empty()).then_some(matcher::KvObjectEntry {
                name: entry.name,
                object_type: entry.object_type,
                code_hashes,
                skin_hashes,
                runtime_targets,
                tags: entry.aliases,
                thumbnail_path: None,
            })
        })
        .collect()
}

pub(super) fn section_mentions_object(section_name: &str, object_name: &str) -> bool {
    let normalized_section: String = section_name
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let normalized_object: String = object_name
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    !normalized_object.is_empty() && normalized_section.contains(&normalized_object)
}

pub async fn keyviewer_preview(
    pool: &SqlitePool,
    settings: &crate::modules::settings::api::config::AppSettings,
    game_id: &str,
) -> Result<KeyViewerPreviewDto, AppError> {
    let game = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} was not found")))?;
    let game_type = game.game_type;
    let importer_root = game.instance_path.clone();
    let configured_mods_path = game.mod_path.clone();

    let preflight_importer = importer_root.clone();
    let preflight_mods = configured_mods_path.clone();
    let runtime_preflight = tokio::task::spawn_blocking(move || {
        read_runtime_preflight(&preflight_importer, &preflight_mods, game_type)
    })
    .await??;

    let mut callback_slots: Vec<String> =
        runtime_preflight.callback_slots.iter().cloned().collect();
    callback_slots.sort();
    let reload_binding = generator::discover_reload_key(&importer_root.join("d3dx.ini"))
        .ok()
        .map(|config| config.reload_config_key);

    if !runtime_preflight.runtime_mods_root.is_dir() {
        return Ok(KeyViewerPreviewDto {
            text_namespace: runtime_preflight.text_namespace,
            renderer_available: runtime_preflight.renderer_available,
            callback_slots,
            reload_binding,
            diagnostics: runtime_preflight.diagnostics,
            panels: Vec::new(),
            unmatched_enabled_mods: Vec::new(),
        });
    }

    let harvest_capabilities = harvester::HarvestCapabilities::from_callback_slots(
        runtime_preflight.callback_slots.iter(),
    );
    let is_current = || Ok(true);
    let cached_prepared = peek_cached_mod_composition(
        game_id,
        &runtime_preflight.runtime_mods_root,
        &harvest_capabilities,
    )?;
    let prepared = match cached_prepared {
        Some(cached) => Some(cached),
        None => {
            prepare_full_mod_composition(
                pool,
                game_id,
                &runtime_preflight.runtime_mods_root,
                &harvest_capabilities,
                CompositionMode::Full,
                &is_current,
            )
            .await?
        }
    };
    let Some(prepared) = prepared else {
        return Ok(KeyViewerPreviewDto {
            text_namespace: runtime_preflight.text_namespace,
            renderer_available: runtime_preflight.renderer_available,
            callback_slots,
            reload_binding,
            diagnostics: runtime_preflight.diagnostics,
            panels: Vec::new(),
            unmatched_enabled_mods: Vec::new(),
        });
    };

    let assembled = assemble_keyviewer_panels(
        pool,
        game_id,
        game_type,
        &runtime_preflight,
        &prepared,
        &is_current,
    )
    .await?
    .ok_or_else(|| AppError::Internal("KeyViewer preview was unexpectedly skipped".to_string()))?;

    let mut diagnostics = runtime_preflight.diagnostics;
    if let Some(catalog_diagnostic) = assembled.catalog_diagnostic {
        diagnostics.push(catalog_diagnostic);
    }
    let mut card_fallback_reason: Option<String> = None;
    let is_card_mode = settings.keyviewer.render_mode
        == crate::modules::automation::api::hotkeys::KeyViewerRenderMode::CardImage;
    let panels: Vec<KeyViewerPreviewPanelDto> = assembled
        .panels
        .iter()
        .map(|panel| {
            let source_mods: Vec<String> = panel
                .sources
                .iter()
                .map(|source| source.mod_name.clone())
                .collect();
            let sentinel_tier = panel
                .match_result
                .sentinels
                .first()
                .map(|sentinel| format!("{:?}", sentinel.resource_kind))
                .unwrap_or_else(|| "None".to_string());
            let text_options = generator::KeybindTextOptions {
                compact: settings.keyviewer.compact_text,
                skip_keyless: true,
                show_cycle_summary: settings.keyviewer.show_cycle_summary,
            };
            let pages = generator::generate_keybind_pages_with_config(
                &panel.match_result.object_name,
                &panel.sources,
                &settings.hotkeys.toggle_overlay,
                &settings.keyviewer.page_prev_key,
                &settings.keyviewer.page_next_key,
                text_options,
            );
            let card_pages = if is_card_mode {
                use rayon::prelude::*;
                let built = generator::build_keyviewer_card_pages(
                    &panel.match_result.object_name,
                    &panel.sources,
                    &settings.hotkeys.toggle_overlay,
                    &settings.keyviewer.page_prev_key,
                    &settings.keyviewer.page_next_key,
                    text_options,
                );
                let theme = settings.keyviewer.overlay_theme;
                let opacity = settings.keyviewer.overlay_bg_opacity_pct;
                let scale = settings.keyviewer.overlay_scale_pct;
                let rendered: Vec<Result<String, String>> = built
                    .par_iter()
                    .map(|page| {
                        let rgba = generator::render_card_to_rgba(page, theme, opacity, scale)
                            .map_err(|error| error.to_string())?;
                        generator::encode_card_png_data_url(&rgba)
                            .map_err(|error| error.to_string())
                    })
                    .collect();
                let mut urls = Vec::with_capacity(rendered.len());
                for item in rendered {
                    match item {
                        Ok(url) => urls.push(url),
                        Err(err) => {
                            log::warn!(
                                "[keyviewer_preview] Card image preview failed for {}: {err}",
                                panel.match_result.object_name
                            );
                            if card_fallback_reason.is_none() {
                                card_fallback_reason = Some(err);
                            }
                        }
                    }
                }
                urls
            } else {
                Vec::new()
            };
            let conflicts = generator::detect_source_binding_conflicts(&panel.sources)
                .into_iter()
                .map(|c| KeyViewerBindingConflictDto {
                    canonical_key: c.canonical_key,
                    display_binding: c.display_binding,
                    entries: c.entries,
                })
                .collect();
            let rendered_text = pages.first().cloned().unwrap_or_default();
            let page_count = if !card_pages.is_empty() {
                card_pages.len() as u32
            } else {
                pages.len() as u32
            };
            KeyViewerPreviewPanelDto {
                object_name: panel.match_result.object_name.clone(),
                object_type: panel.match_result.object_type.clone(),
                confidence: format!("{:?}", panel.match_result.confidence),
                sentinel_tier,
                sentinel_count: panel.match_result.sentinels.len() as u32,
                source_mods,
                rendered_text,
                pages,
                card_pages,
                page_count,
                conflicts,
            }
        })
        .collect();
    if let Some(reason) = card_fallback_reason {
        diagnostics.push(format!(
            "CardImageFallback: preview fell back to text mode ({reason})"
        ));
    }

    let mut unmatched_seen: HashSet<ModFolderPath> = HashSet::new();
    let mut unmatched_enabled_mods: Vec<String> = prepared
        .cache
        .mods
        .values()
        .filter(|contribution| {
            !assembled
                .matched_mod_paths
                .contains(&contribution.folder_path)
        })
        .filter(|contribution| unmatched_seen.insert(contribution.folder_path.clone()))
        .map(|contribution| contribution.folder_path.as_stored().to_string())
        .collect();
    unmatched_enabled_mods.sort();

    Ok(KeyViewerPreviewDto {
        text_namespace: runtime_preflight.text_namespace,
        renderer_available: runtime_preflight.renderer_available,
        callback_slots,
        reload_binding,
        diagnostics,
        panels,
        unmatched_enabled_mods,
    })
}

pub(super) struct AssembledKeyViewerPanels {
    pub(super) panels: Vec<KeyViewerPanel>,
    pub(super) matched_mod_paths: HashSet<ModFolderPath>,
    pub(super) effective_ini_fingerprints: Vec<String>,
    pub(super) catalog_checksum: String,
    pub(super) catalog_diagnostic: Option<String>,
    pub(super) harvest_ms: u128,
    pub(super) catalog_load_ms: u128,
    pub(super) matching_ms: u128,
}

pub(super) async fn assemble_keyviewer_panels(
    pool: &SqlitePool,
    game_id: &str,
    game_type: crate::modules::games::api::domain::models::GameType,
    runtime_preflight: &RuntimePreflight,
    prepared: &PreparedModComposition,
    is_current: CurrentGenerationCheck<'_>,
) -> Result<Option<AssembledKeyViewerPanels>, AppError> {
    let harvest_started = std::time::Instant::now();
    let mut target_to_mod_path = HashMap::new();
    let mut mod_harvests = HashMap::new();
    let mut effective_ini_fingerprints = Vec::new();

    for (index, contribution) in prepared.cache.mods.values().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "composition_aggregate", index)?
        {
            return Ok(None);
        }
        let stored_path = &contribution.folder_path;
        let harvest = contribution.harvest.as_ref();

        effective_ini_fingerprints.extend(
            harvest
                .ini_fingerprints
                .iter()
                .map(|fingerprint| format!("{}:{fingerprint}", stored_path.as_stored())),
        );

        for target in &harvest.targets {
            target_to_mod_path
                .entry(matcher::SentinelIdentity::from(target))
                .or_insert_with(Vec::new)
                .push(stored_path.clone());
        }
        mod_harvests.insert(stored_path.clone(), Arc::clone(&contribution.harvest));
    }
    let harvest_ms = harvest_started.elapsed().as_millis();

    let catalog_started = std::time::Instant::now();
    let (entries, catalog_diagnostic, catalog_checksum) = match catalog_app_data_dir(pool).await {
        Ok(catalog_dir) => {
            let (catalog_entries, checksum) = tokio::task::spawn_blocking(move || {
                use crate::modules::workspace::api::scanner::master_db::asset_pack::CatalogPack;
                use std::sync::{Mutex, OnceLock};
                type CatalogCacheKey = (PathBuf, i32, Option<u128>, u64);
                type CatalogCacheValue = (
                    Vec<crate::modules::workspace::api::scanner::master_db::CatalogKeyviewerEntry>,
                    String,
                );
                static CATALOG_CACHE: OnceLock<Mutex<HashMap<CatalogCacheKey, CatalogCacheValue>>> =
                    OnceLock::new();
                let manifest_path = CatalogPack::root(&catalog_dir).join("manifest.json");
                let stamp = std::fs::metadata(&manifest_path).ok().map(|meta| {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos());
                    (mtime, meta.len())
                });
                let cache_key =
                    stamp.map(|(mtime, len)| (catalog_dir.clone(), game_type as i32, mtime, len));
                if let Some(ref key) = cache_key {
                    if let Ok(guard) = CATALOG_CACHE
                        .get_or_init(|| Mutex::new(HashMap::new()))
                        .lock()
                    {
                        if let Some((cached_entries, cached_checksum)) = guard.get(key) {
                            return (Ok(cached_entries.clone()), cached_checksum.clone());
                        }
                    }
                }
                match CatalogPack::load(&catalog_dir) {
                    Ok(pack) => {
                        let checksum = pack.manifest_checksum().to_string();
                        let loaded = pack.keyviewer_entries_for(game_type as i32);
                        if let (Some(key), Ok(ref ok_entries)) = (cache_key, &loaded) {
                            if let Ok(mut guard) = CATALOG_CACHE
                                .get_or_init(|| Mutex::new(HashMap::new()))
                                .lock()
                            {
                                if guard.len() > 8 {
                                    guard.clear();
                                }
                                guard.insert(key, (ok_entries.clone(), checksum.clone()));
                            }
                        }
                        (loaded, checksum)
                    }
                    Err(error) => (Err(error), "unavailable".to_string()),
                }
            })
            .await
            .map_err(|error| {
                AppError::Internal(format!("Runtime catalog worker failed: {error}"))
            })?;
            match catalog_entries {
                Ok(catalog_entries) => {
                    let has_runtime_targets = !catalog_entries.is_empty();
                    let entries = kv_entries_from_catalog(catalog_entries, runtime_preflight);
                    let diagnostic = entries.is_empty().then_some(if has_runtime_targets {
                        "CallbackUnsupported: catalog targets do not match active checktextureoverride slots"
                            .to_string()
                    } else {
                        "CatalogUpgradeRequired: no validated runtime targets are installed for this game"
                            .to_string()
                    });
                    (entries, diagnostic, checksum)
                }
                Err(error) => {
                    let kind = if error.to_string().contains("not installed") {
                        "CatalogMissing"
                    } else {
                        "CatalogInvalid"
                    };
                    (Vec::new(), Some(format!("{kind}: {error}")), checksum)
                }
            }
        }
        Err(error) => (
            Vec::new(),
            Some(format!("CatalogMissing: {error}")),
            "unavailable".to_string(),
        ),
    };
    let catalog_load_ms = catalog_started.elapsed().as_millis();
    if let Some(diagnostic) = catalog_diagnostic.as_deref() {
        log::warn!(
            "[post_apply] {diagnostic}; catalog character labels are unavailable, but eligible mods can use the hash-based fallback"
        );
    }

    let matching_started = std::time::Instant::now();
    let active_targets = target_to_mod_path.keys().cloned().collect();
    let matches = matcher::match_objects(&entries, &active_targets);

    let mut catalog_matched_mods = HashSet::new();
    for matched in &matches {
        for target in &matched.matched_targets {
            if let Some(mod_paths) = target_to_mod_path.get(target) {
                catalog_matched_mods.extend(mod_paths.iter().cloned());
            }
        }
    }

    let mut matched_objects_per_mod = HashMap::new();
    for matched in &matches {
        for target in &matched.matched_targets {
            if let Some(mod_paths) = target_to_mod_path.get(target) {
                for mod_path in mod_paths {
                    matched_objects_per_mod
                        .entry(mod_path.clone())
                        .or_insert_with(HashSet::new)
                        .insert(matched.object_name.clone());
                }
            }
        }
    }
    let mut panels = Vec::with_capacity(matches.len());
    let mut contributed_mod_paths: HashSet<ModFolderPath> = HashSet::new();
    for m in matches {
        let mut object_sources = Vec::new();
        let mut seen_mod_paths = HashSet::new();

        for matched_target in &m.matched_targets {
            if let Some(mod_paths) = target_to_mod_path.get(matched_target) {
                for mp in mod_paths {
                    if seen_mod_paths.insert(mp) {
                        if let Some(harvest) = mod_harvests.get(mp) {
                            let kbs = &harvest.keybinds;
                            let matched_objects = matched_objects_per_mod
                                .get(mp)
                                .expect("mod path came from the matching ownership index");
                            let keybinds = if matched_objects.len() == 1 {
                                kbs.clone()
                            } else {
                                kbs.iter()
                                    .filter(|binding| {
                                        section_mentions_object(
                                            &binding.section_name,
                                            &m.object_name,
                                        )
                                    })
                                    .cloned()
                                    .collect()
                            };
                            if keybinds.is_empty() {
                                continue;
                            }
                            let mod_name = mp.folder_name().to_string();
                            contributed_mod_paths.insert(mp.clone());
                            let cycle_summaries = keybinds
                                .iter()
                                .filter_map(|binding| {
                                    let section_key =
                                        binding.section_name.trim().to_ascii_lowercase();
                                    harvest
                                        .cycle_summaries
                                        .get(&section_key)
                                        .map(|summary| (section_key, summary.clone()))
                                })
                                .collect();
                            let control_labels = keybinds
                                .iter()
                                .filter_map(|binding| {
                                    let section_key =
                                        binding.section_name.trim().to_ascii_lowercase();
                                    harvest
                                        .control_labels
                                        .get(&section_key)
                                        .map(|label| (section_key, label.clone()))
                                })
                                .collect();
                            object_sources.push(generator::SourceKeyBinding {
                                mod_name,
                                keybinds,
                                cycle_summaries,
                                control_labels,
                                has_lock_guard: harvest.has_lock_guard,
                                has_builtin_hud: harvest.has_builtin_hud,
                                help_key: harvest.help_key.clone(),
                            });
                        }
                    }
                }
            }
        }
        if !object_sources.is_empty() {
            panels.push(KeyViewerPanel {
                match_result: m,
                sources: object_sources,
            });
        }
    }

    let fallback_candidates = mod_harvests
        .iter()
        .filter(|(mod_path, _)| !catalog_matched_mods.contains(*mod_path))
        .map(|(mod_path, harvest)| FallbackCandidate {
            mod_path: mod_path.clone(),
            sentinels: fallback_sentinels(&harvest.targets),
            keybinds: harvest.keybinds.clone(),
            cycle_summaries: harvest.cycle_summaries.clone(),
            control_labels: harvest.control_labels.clone(),
            has_lock_guard: harvest.has_lock_guard,
            has_builtin_hud: harvest.has_builtin_hud,
            help_key: harvest.help_key.clone(),
        })
        .collect();
    let Some((fallback_panels, fallback_diagnostics)) =
        group_fallback_panels(fallback_candidates, is_current, game_id)?
    else {
        return Ok(None);
    };
    if fallback_diagnostics.missing_sentinels > 0 || fallback_diagnostics.missing_keybinds > 0 {
        log::info!(
            "[post_apply] KeyViewer fallback candidates game={game_id} excluded_missing_sentinels={} empty_keybinds={}",
            fallback_diagnostics.missing_sentinels,
            fallback_diagnostics.missing_keybinds,
        );
    }
    if fallback_diagnostics.ambiguous_hashes {
        log::warn!("[post_apply] AmbiguousFallbackHash");
    }
    for panel in fallback_panels {
        contributed_mod_paths.extend(panel.matched_mod_paths);
        let matched_hashes = panel
            .sentinels
            .iter()
            .map(|sentinel| sentinel.hash.clone())
            .collect();
        let matched_targets = panel
            .sentinels
            .iter()
            .map(matcher::SentinelIdentity::from)
            .collect();
        panels.push(KeyViewerPanel {
            sources: panel.sources,
            match_result: matcher::MatchResult {
                object_name: panel.name,
                object_type: "Mod".to_string(),
                score: 0.0,
                matched_hashes,
                matched_targets,
                sentinels: panel.sentinels,
                confidence: matcher::MatchConfidence::Low,
            },
        });
    }

    Ok(Some(AssembledKeyViewerPanels {
        panels,
        matched_mod_paths: contributed_mod_paths,
        effective_ini_fingerprints,
        catalog_checksum,
        catalog_diagnostic,
        harvest_ms,
        catalog_load_ms,
        matching_ms: matching_started.elapsed().as_millis(),
    }))
}
