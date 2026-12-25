use super::*;

/// Runtime facts read from the installed 3DMigoto configuration once per
/// artifact generation. None of this is consulted by the Present loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RuntimePreflight {
    pub(super) runtime_mods_root: PathBuf,
    pub(super) runtime_include_roots: Vec<PathBuf>,
    pub(super) text_namespace: String,
    pub(super) renderer_available: bool,
    pub(super) callback_slots: HashSet<String>,
    pub(super) diagnostics: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RuntimePreflightFileSnapshot {
    pub(super) path: String,
    pub(super) identity: Option<String>,
    pub(super) len: u64,
    pub(super) modified: Option<std::time::SystemTime>,
    pub(super) content_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RuntimePreflightSnapshot {
    pub(super) importer_identity: Option<String>,
    pub(super) mods_identity: Option<String>,
    pub(super) files: Vec<RuntimePreflightFileSnapshot>,
}

#[derive(Debug, Clone)]
pub(super) struct CachedRuntimePreflight {
    pub(super) snapshot: RuntimePreflightSnapshot,
    pub(super) preflight: RuntimePreflight,
    pub(super) last_used: u64,
}

pub(super) fn strip_ini_comment(line: &str) -> &str {
    line.split([';', '#']).next().unwrap_or_default().trim()
}

fn iter_include_section_entries(config: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut in_include = false;
    config.lines().filter_map(move |raw_line| {
        let line = strip_ini_comment(raw_line);
        if line.is_empty() {
            return None;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_include = line[1..line.len() - 1]
                .trim()
                .eq_ignore_ascii_case("include");
            return None;
        }
        if !in_include {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        Some((key.trim(), value.trim().trim_matches(['\"', '\''])))
    })
}

pub(super) fn parse_include_recursive_roots(config: &str) -> Vec<String> {
    iter_include_section_entries(config)
        .filter(|(key, _)| key.eq_ignore_ascii_case("include_recursive"))
        .map(|(_, value)| value.to_string())
        .collect()
}

pub(crate) fn has_active_debugger_include(config: &str) -> bool {
    iter_include_section_entries(config).any(|(key, value)| {
        if !key.eq_ignore_ascii_case("include") {
            return false;
        }
        let normalized = value.replace('/', "\\").to_ascii_lowercase();
        normalized == "debugger.ini" || normalized.ends_with("\\debugger.ini")
    })
}

/// Detects whether ReShade config/DLL artifacts coexist inside the importer root.
/// When present, XXMI Hook mode cannot guarantee ReShade loads ahead of 3DMigoto;
/// users should switch to Inject mode or remove the conflicting proxy DLL.
pub(super) fn has_reshade_alongside_importer(importer_root: &Path) -> bool {
    let has_ini = importer_root.join("ReShade.ini").is_file();
    let has_dll = importer_root.join("ReShade64.dll").is_file()
        || importer_root.join("dxgi.dll").is_file()
        || importer_root.join("d3d11_reshade.dll").is_file();
    has_ini && has_dll
}

/// Returns true when `[Logging] calls/input/debug/unbuffered = 1` is active in `d3dx.ini`.
pub(crate) fn has_active_d3dx_logging(config: &str) -> bool {
    let mut in_logging = false;
    for raw in config.lines() {
        let line = strip_ini_comment(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_logging = line[1..line.len() - 1]
                .trim()
                .eq_ignore_ascii_case("logging");
            continue;
        }
        if !in_logging {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let k = key.trim().to_ascii_lowercase();
        let v = value.trim();
        if matches!(k.as_str(), "calls" | "input" | "debug" | "unbuffered") && v == "1" {
            return true;
        }
    }
    false
}

/// Returns true when `[Rendering] cache_shaders = 0` explicitly disables shader caching.
pub(crate) fn has_disabled_shader_cache(config: &str) -> bool {
    let mut in_rendering = false;
    for raw in config.lines() {
        let line = strip_ini_comment(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_rendering = line[1..line.len() - 1]
                .trim()
                .eq_ignore_ascii_case("rendering");
            continue;
        }
        if !in_rendering {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("cache_shaders") && value.trim() == "0" {
            return true;
        }
    }
    false
}

pub(super) fn ascii_ini_assignments(content: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    content.split(|byte| *byte == b'\n').filter_map(|raw_line| {
        let line = raw_line
            .split(|byte| *byte == b';' || *byte == b'#')
            .next()?
            .trim_ascii();
        let separator = line.iter().position(|byte| *byte == b'=')?;
        Some((
            line[..separator].trim_ascii(),
            line[separator + 1..].trim_ascii(),
        ))
    })
}

#[cfg(test)]
pub(super) fn has_ini_assignment(
    content: &[u8],
    expected_key: &[u8],
    expected_value: &[u8],
) -> bool {
    ascii_ini_assignments(content).any(|(key, value)| {
        key.eq_ignore_ascii_case(expected_key) && value.eq_ignore_ascii_case(expected_value)
    })
}

pub(super) fn extract_ini_assignment(content: &[u8], expected_key: &[u8]) -> Option<String> {
    ascii_ini_assignments(content)
        .find(|(key, _)| key.eq_ignore_ascii_case(expected_key))
        .and_then(|(_, value)| std::str::from_utf8(value).ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(super) fn contains_ascii_case_insensitive(content: &[u8], expected: &[u8]) -> bool {
    content
        .windows(expected.len())
        .any(|window| window.eq_ignore_ascii_case(expected))
}

pub(super) fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub(super) fn path_is_within(path: &Path, root: &Path) -> bool {
    canonical_or_original(path).starts_with(canonical_or_original(root))
}

pub(super) fn importer_configuration_entries(
    importer_root: &Path,
    configured_mods_root: &Path,
) -> impl Iterator<Item = walkdir::Result<walkdir::DirEntry>> {
    let mods_root = canonical_or_original(configured_mods_root);
    WalkDir::new(importer_root)
        .follow_links(false)
        .max_depth(5)
        .into_iter()
        .filter_entry(move |entry| {
            let requires_containment_check = entry.file_type().is_dir()
                || entry.file_type().is_symlink()
                || entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"));
            !requires_containment_check
                || !canonical_or_original(entry.path()).starts_with(&mods_root)
        })
}

pub(super) fn runtime_preflight_snapshot(
    importer_root: &Path,
    configured_mods_root: &Path,
) -> Option<RuntimePreflightSnapshot> {
    let mut files = Vec::new();
    for entry in importer_configuration_entries(importer_root, configured_mods_root) {
        let entry = entry.ok()?;
        if !entry.file_type().is_file()
            || !entry
                .path()
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        if files.len() >= 1_000 {
            return None;
        }
        let metadata = entry.metadata().ok()?;
        let content = std::fs::read(entry.path()).ok()?;
        files.push(RuntimePreflightFileSnapshot {
            path: crate::shared::path_key::canonical_path_key_for_path(entry.path()),
            identity: crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(entry.path()),
            len: metadata.len(),
            modified: metadata.modified().ok(),
            content_digest: format!("{:x}", Sha256::digest(content)),
        });
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Some(RuntimePreflightSnapshot {
        importer_identity:
            crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                importer_root,
            ),
        mods_identity:
            crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                configured_mods_root,
            ),
        files,
    })
}

pub(super) fn runtime_preflight_cache_key(
    importer_root: &Path,
    configured_mods_root: &Path,
    game_type: crate::modules::games::api::domain::models::GameType,
) -> String {
    format!(
        "{}|{}|{game_type}",
        crate::shared::path_key::canonical_path_key_for_path(importer_root),
        crate::shared::path_key::canonical_path_key_for_path(configured_mods_root),
    )
}

pub(super) fn cached_preflight_diagnostics(
    importer_root: &Path,
    configured_mods_root: &Path,
    game_type: crate::modules::games::api::domain::models::GameType,
) -> Vec<String> {
    if importer_root.as_os_str().is_empty() || configured_mods_root.as_os_str().is_empty() {
        return Vec::new();
    }
    let cache_key = runtime_preflight_cache_key(importer_root, configured_mods_root, game_type);
    RUNTIME_PREFLIGHT_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|cache| {
            cache
                .get(&cache_key)
                .map(|cached| cached.preflight.diagnostics.clone())
        })
        .unwrap_or_default()
}

pub(crate) fn invalidate_runtime_preflight_cache() {
    if let Ok(mut cache) = RUNTIME_PREFLIGHT_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        cache.clear();
    }
}

fn runtime_preflight_snapshot_matches_metadata(
    importer_root: &Path,
    configured_mods_root: &Path,
    cached: &RuntimePreflightSnapshot,
) -> bool {
    let importer_identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            importer_root,
        );
    let mods_identity =
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            configured_mods_root,
        );
    if importer_identity != cached.importer_identity || mods_identity != cached.mods_identity {
        return false;
    }
    let mut files = Vec::new();
    for entry in importer_configuration_entries(importer_root, configured_mods_root) {
        let Ok(entry) = entry else {
            return false;
        };
        if !entry.file_type().is_file()
            || !entry
                .path()
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        if files.len() >= 1_000 {
            return false;
        }
        let Ok(metadata) = entry.metadata() else {
            return false;
        };
        let Ok(modified) = metadata.modified() else {
            return false;
        };
        files.push((
            crate::shared::path_key::canonical_path_key_for_path(entry.path()),
            crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                entry.path(),
            ),
            metadata.len(),
            modified,
        ));
    }
    if files.len() != cached.files.len() {
        return false;
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
        .iter()
        .zip(cached.files.iter())
        .all(|((path, identity, len, modified), prev)| {
            path == &prev.path
                && identity == &prev.identity
                && *len == prev.len
                && prev.modified == Some(*modified)
        })
}

pub(super) fn read_runtime_preflight(
    importer_root: &Path,
    configured_mods_root: &Path,
    game_type: crate::modules::games::api::domain::models::GameType,
) -> Result<RuntimePreflight, AppError> {
    let cache_key = runtime_preflight_cache_key(importer_root, configured_mods_root, game_type);
    if let Some(cached_preflight) = {
        let mut cache = RUNTIME_PREFLIGHT_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("runtime preflight cache lock poisoned");
        cache.get_mut(&cache_key).and_then(|cached| {
            runtime_preflight_snapshot_matches_metadata(
                importer_root,
                configured_mods_root,
                &cached.snapshot,
            )
            .then(|| {
                cached.last_used = RUNTIME_PREFLIGHT_CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
                cached.preflight.clone()
            })
        })
    } {
        return Ok(cached_preflight);
    }
    let snapshot = runtime_preflight_snapshot(importer_root, configured_mods_root);
    if let Some(snapshot) = snapshot.as_ref() {
        let mut cache = RUNTIME_PREFLIGHT_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("runtime preflight cache lock poisoned");
        if let Some(cached) = cache.get_mut(&cache_key) {
            if &cached.snapshot == snapshot {
                cached.last_used = RUNTIME_PREFLIGHT_CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
                return Ok(cached.preflight.clone());
            }
        }
    }

    let preflight =
        read_runtime_preflight_uncached(importer_root, configured_mods_root, game_type)?;
    if let Some(snapshot) = snapshot {
        let verified_snapshot = runtime_preflight_snapshot(importer_root, configured_mods_root);
        if verified_snapshot.as_ref() == Some(&snapshot) {
            let mut cache = RUNTIME_PREFLIGHT_CACHE
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .expect("runtime preflight cache lock poisoned");
            if !cache.contains_key(&cache_key) && cache.len() >= MAX_CACHED_RUNTIME_PREFLIGHTS {
                if let Some(oldest_key) = cache
                    .iter()
                    .min_by_key(|(_, cached)| cached.last_used)
                    .map(|(key, _)| key.clone())
                {
                    cache.remove(&oldest_key);
                }
            }
            cache.insert(
                cache_key,
                CachedRuntimePreflight {
                    snapshot,
                    preflight: preflight.clone(),
                    last_used: RUNTIME_PREFLIGHT_CACHE_CLOCK.fetch_add(1, Ordering::Relaxed),
                },
            );
        }
    }
    Ok(preflight)
}

pub(super) fn read_runtime_preflight_uncached(
    importer_root: &Path,
    configured_mods_root: &Path,
    game_type: crate::modules::games::api::domain::models::GameType,
) -> Result<RuntimePreflight, AppError> {
    let default_namespace =
        crate::modules::automation::api::keyviewer::generator::default_text_api_namespace(
            game_type,
        );

    let importer_root = canonical_or_original(importer_root);
    let configured_mods_root = canonical_or_original(configured_mods_root);
    if !path_is_within(&configured_mods_root, &importer_root) {
        return Err(AppError::Validation(format!(
            "RuntimeModsRootOutsideImporter: {} is not inside {}",
            configured_mods_root.display(),
            importer_root.display()
        )));
    }

    let config_path = importer_root.join("d3dx.ini");
    if !config_path.is_file() {
        return Ok(RuntimePreflight {
            runtime_mods_root: configured_mods_root.clone(),
            runtime_include_roots: vec![configured_mods_root],
            text_namespace: default_namespace.unwrap_or_default().to_string(),
            renderer_available: false,
            callback_slots: HashSet::new(),
            diagnostics: vec![format!(
                "RuntimeCapabilitiesUnverified: {} was not found",
                config_path.display()
            )],
        });
    }

    let config = std::fs::read_to_string(&config_path)?;
    let roots = parse_include_recursive_roots(&config);
    if roots.is_empty() {
        return Err(AppError::Validation(format!(
            "RuntimeModsRootMissing: {} has no [Include] include_recursive entry",
            config_path.display()
        )));
    }

    let mut resolved_roots = Vec::new();
    for root in roots {
        let relative = Path::new(&root);
        if relative.is_absolute()
            || relative
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return Err(AppError::Validation(format!(
                "RuntimeModsRootInvalid: include_recursive={root} is not a safe importer-relative path"
            )));
        }
        let resolved = importer_root.join(relative);
        if !resolved.is_dir() || !path_is_within(&resolved, &importer_root) {
            return Err(AppError::Validation(format!(
                "RuntimeModsRootInvalid: include_recursive={root} does not resolve inside {}",
                importer_root.display()
            )));
        }
        resolved_roots.push(canonical_or_original(&resolved));
    }
    resolved_roots.sort();
    resolved_roots.dedup();
    let configured_mods_key =
        crate::shared::path_key::canonical_path_key_for_path(&configured_mods_root);
    if !resolved_roots.iter().any(|root| {
        crate::shared::path_key::canonical_path_key_for_path(root) == configured_mods_key
    }) {
        return Err(AppError::Validation(format!(
            "RuntimeModsRootMismatch: configured {} is not an effective include_recursive root in {}",
            configured_mods_root.display(),
            config_path.display()
        )));
    }

    let mut renderer_available = false;
    let mut discovered_namespace: Option<String> = None;
    let mut callback_slots = HashSet::new();
    let mut debugger_active = has_active_debugger_include(&config);
    let mut inspected_files = 0usize;
    for entry in importer_configuration_entries(&importer_root, &configured_mods_root) {
        let entry = entry.map_err(|error| {
            AppError::Io(format!(
                "Could not inspect importer configuration under {}: {error}",
                importer_root.display()
            ))
        })?;
        if !entry.file_type().is_file()
            || !entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        inspected_files += 1;
        if inspected_files > 1_000 {
            return Err(AppError::Validation(
                "RuntimeCapabilitiesInvalid: importer configuration exceeds the INI scan limit"
                    .to_string(),
            ));
        }
        let content = std::fs::read(entry.path()).map_err(|error| {
            AppError::Io(format!(
                "Could not read importer configuration {}: {error}",
                entry.path().display()
            ))
        })?;
        if !debugger_active {
            if let Ok(text) = std::str::from_utf8(&content) {
                debugger_active = has_active_debugger_include(text);
            }
        }
        if contains_ascii_case_insensitive(&content, b"resourcetext")
            && contains_ascii_case_insensitive(&content, b"resourcetextparams")
            && contains_ascii_case_insensitive(&content, b"commandlistprinttext")
        {
            if let Some(namespace) = extract_ini_assignment(&content, b"namespace") {
                let is_default = default_namespace
                    .is_some_and(|expected| namespace.eq_ignore_ascii_case(expected));
                if is_default || discovered_namespace.is_none() {
                    discovered_namespace = Some(namespace);
                }
                renderer_available = true;
            }
        }
        for (key, value) in ascii_ini_assignments(&content) {
            if key.eq_ignore_ascii_case(b"checktextureoverride") {
                if let Ok(slot) = std::str::from_utf8(value) {
                    if !slot.is_empty() {
                        callback_slots.insert(slot.to_ascii_lowercase());
                    }
                }
            }
        }
    }

    let text_namespace = discovered_namespace
        .or_else(|| default_namespace.map(str::to_string))
        .unwrap_or_default();

    let mut diagnostics = Vec::new();
    if !renderer_available {
        diagnostics.push(if text_namespace.is_empty() {
            "RendererUnsupported: no TextPrinter ResourceText/ResourceTextParams/CommandListPrintText namespace was found".to_string()
        } else {
            format!(
                "RendererUnsupported: {text_namespace} ResourceText/ResourceTextParams/CommandListPrintText were not found"
            )
        });
    }
    if callback_slots.is_empty() {
        diagnostics.push("CallbackUnsupported: no checktextureoverride slot is active".to_string());
    }
    if debugger_active {
        diagnostics.push(
            "DebuggerActive: Debugger.ini is enabled in importer configuration and adds per-frame debug shader overhead".to_string(),
        );
    }
    if has_reshade_alongside_importer(&importer_root) {
        diagnostics.push(
            "ReShadeLoadOrderRisk: ReShade.ini and proxy DLL detected in importer root; prefer XXMI Inject mode over Hook mode so ReShade loads before 3DMigoto".to_string(),
        );
    }
    if has_active_d3dx_logging(&config) {
        diagnostics.push(
            "LoggingActive: 3DMigoto [Logging] is enabled in d3dx.ini and can reduce FPS and generate large log files".to_string(),
        );
    }
    if has_disabled_shader_cache(&config) {
        diagnostics.push(
            "ShaderCacheDisabled: [Rendering] cache_shaders=0 in d3dx.ini slows reloads and shader compilation".to_string(),
        );
    }
    Ok(RuntimePreflight {
        runtime_mods_root: configured_mods_root,
        runtime_include_roots: resolved_roots,
        text_namespace,
        renderer_available,
        callback_slots,
        diagnostics,
    })
}

pub(crate) fn detect_text_renderer_namespace(
    importer_root: &Path,
    configured_mods_root: &Path,
    game_type: crate::modules::games::api::domain::models::GameType,
) -> Option<String> {
    let preflight =
        read_runtime_preflight_uncached(importer_root, configured_mods_root, game_type).ok()?;
    (preflight.renderer_available && !preflight.text_namespace.trim().is_empty())
        .then_some(preflight.text_namespace)
}

pub(super) fn target_callback_slot(target: &RuntimeTarget) -> Option<String> {
    match target.resource_kind {
        RuntimeResourceKind::PositionVb => Some("vb0".to_string()),
        RuntimeResourceKind::IndexBuffer => Some("ib".to_string()),
        RuntimeResourceKind::DrawVb
        | RuntimeResourceKind::VertexBuffer
        | RuntimeResourceKind::Texture => {
            target.slot.as_ref().map(|slot| slot.to_ascii_lowercase())
        }
        RuntimeResourceKind::Shader => None,
    }
}

pub(super) fn target_is_supported_by_runtime(
    target: &RuntimeTarget,
    preflight: &RuntimePreflight,
) -> bool {
    target.is_resource_target()
        && target_callback_slot(target).is_some_and(|slot| preflight.callback_slots.contains(&slot))
}
