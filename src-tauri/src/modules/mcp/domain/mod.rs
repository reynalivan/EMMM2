use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const MCP_PROTOCOL_VERSION_LEGACY: &str = "2024-11-05";
pub const MAX_INI_READ_BYTES: usize = 256 * 1024;
pub const MAX_MOD_LIST_LIMIT: usize = 100;
const MAX_AUDIT_ENTRIES: usize = 100;
const AUDIT_COMPACT_MIN_BYTES: u64 = 128 * 1024;
const AUDIT_LOG_FILENAME: &str = "mcp-audit.jsonl";

pub fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    match requested {
        Some(v) if v == MCP_PROTOCOL_VERSION_LEGACY => MCP_PROTOCOL_VERSION_LEGACY,
        _ => MCP_PROTOCOL_VERSION,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ToolSafety {
    ReadOnly,
    Mutating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MutationScope {
    None,
    Workspace,
    IniCleanup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum McpAuditStatus {
    Ok,
    Error,
    Denied,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpToolSummaryDto {
    pub name: String,
    pub description: String,
    pub safety: ToolSafety,
    pub scope: MutationScope,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpAuditEntry {
    pub id: String,
    pub timestamp_utc: String,
    pub tool_name: String,
    pub safety: ToolSafety,
    pub target: Option<String>,
    pub status: McpAuditStatus,
    pub message: String,
    #[specta(type = f64)]
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpStatusDto {
    pub enabled: bool,
    pub allow_mutations: bool,
    pub allow_ini_mutations: bool,
    pub startup_timeout_sec: u32,
    pub tool_timeout_sec: u32,
    pub custom_executable_path: Option<String>,
    pub custom_workspace_path: Option<String>,
    pub detected_executable_path: String,
    pub executable_exists: bool,
    pub detected_app_data_dir: String,
    pub bridge_running: bool,
    pub bridge_endpoint: Option<String>,
    pub exposed_tools: Vec<McpToolSummaryDto>,
    pub recent_activity: Vec<McpAuditEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpSelfCheckResult {
    pub ok: bool,
    pub protocol_version: String,
    pub tool_count: u32,
    pub mutation_tools_enabled: bool,
    pub games_detected: u32,
    pub bridge_connected: bool,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct McpAuditLog {
    entries: Mutex<VecDeque<McpAuditEntry>>,
    persist_dir: Mutex<Option<PathBuf>>,
}

impl McpAuditLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_persist_dir(app_data_dir: PathBuf) -> Self {
        let log = Self::default();
        log.set_persist_dir(app_data_dir);
        log
    }

    pub fn set_persist_dir(&self, app_data_dir: PathBuf) {
        let mut dir_guard = self
            .persist_dir
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *dir_guard = Some(app_data_dir);
    }

    fn audit_file_path(&self) -> Option<PathBuf> {
        self.persist_dir
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
            .map(|dir| dir.join(AUDIT_LOG_FILENAME))
    }

    pub fn record(
        &self,
        tool_name: impl Into<String>,
        safety: ToolSafety,
        target: Option<String>,
        status: McpAuditStatus,
        message: impl Into<String>,
        duration_ms: u64,
    ) {
        let entry = McpAuditEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp_utc: chrono::Utc::now().to_rfc3339(),
            tool_name: tool_name.into(),
            safety,
            target,
            status,
            message: message.into(),
            duration_ms,
        };
        {
            let mut guard = self
                .entries
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if guard.len() >= MAX_AUDIT_ENTRIES {
                guard.pop_back();
            }
            guard.push_front(entry.clone());
        }
        if let Some(path) = self.audit_file_path() {
            append_audit_entry_jsonl(&path, &entry);
        }
    }

    /// Reads the unified audit log from the shared `mcp-audit.jsonl` file when
    /// available (merging both `emmm-mcp.exe` read-only calls and `emmm.exe`
    /// bridge mutations), plus any in-memory entries whose append did not reach disk.
    pub fn snapshot(&self) -> Vec<McpAuditEntry> {
        let mem_entries: Vec<McpAuditEntry> = self
            .entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .iter()
            .cloned()
            .collect();

        if let Some(path) = self.audit_file_path() {
            if let Some(mut file_entries) = read_audit_entries_jsonl(&path) {
                if !mem_entries.is_empty() {
                    let seen: std::collections::HashSet<String> =
                        file_entries.iter().map(|e| e.id.clone()).collect();
                    let mut missing: Vec<McpAuditEntry> = mem_entries
                        .into_iter()
                        .filter(|e| !seen.contains(&e.id))
                        .collect();
                    if !missing.is_empty() {
                        file_entries.append(&mut missing);
                        file_entries.sort_by(|a, b| b.timestamp_utc.cmp(&a.timestamp_utc));
                        file_entries.truncate(MAX_AUDIT_ENTRIES);
                    }
                }
                return file_entries;
            }
        }
        mem_entries
    }

    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clear();
        if let Some(path) = self.audit_file_path() {
            let _ = fs::remove_file(path);
        }
    }
}

struct AuditFileLockGuard {
    _file: fs::File,
}

impl AuditFileLockGuard {
    fn acquire(lock_path: &Path) -> Option<Self> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .ok()?;
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::LockFile;
            let mut locked = false;
            for _ in 0..100 {
                // SAFETY: file handle is valid for the duration of this call.
                let ok = unsafe { LockFile(file.as_raw_handle() as _, 0, 0, 1, 0) };
                if ok != 0 {
                    locked = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if !locked {
                return None;
            }
        }
        Some(Self { _file: file })
    }
}

impl Drop for AuditFileLockGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::UnlockFile;
            // SAFETY: file handle is still valid before `_file` drops.
            unsafe {
                let _ = UnlockFile(self._file.as_raw_handle() as _, 0, 0, 1, 0);
            }
        }
    }
}

fn append_audit_entry_jsonl(path: &Path, entry: &McpAuditEntry) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(line) = serde_json::to_string(entry) else {
        return;
    };
    let lock_path = path.with_file_name(format!("{AUDIT_LOG_FILENAME}.lock"));
    let _lock = AuditFileLockGuard::acquire(&lock_path);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
    // Only read/compact when file size exceeds threshold so normal calls stay O(1).
    let file_len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if file_len < AUDIT_COMPACT_MIN_BYTES {
        return;
    }
    if let Ok(content) = fs::read_to_string(path) {
        let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() > MAX_AUDIT_ENTRIES * 2 {
            let kept = &lines[lines.len().saturating_sub(MAX_AUDIT_ENTRIES)..];
            let tmp_name = format!(
                "{}.{}.{}.tmp",
                AUDIT_LOG_FILENAME,
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            );
            let tmp_path = path.with_file_name(tmp_name);
            let payload = format!("{}\n", kept.join("\n"));
            if fs::write(&tmp_path, payload).is_ok() && fs::rename(&tmp_path, path).is_err() {
                let _ = fs::remove_file(&tmp_path);
            }
        }
    }
}

/// Checks whether a mod folder path carries EMMM's canonical `DISABLED ` prefix
/// (case-insensitive to match Windows NTFS semantics).
pub fn is_disabled_folder_path(path: &Path) -> bool {
    let prefix_len = crate::DISABLED_PREFIX.len();
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.get(..prefix_len))
        .is_some_and(|head| head.eq_ignore_ascii_case(crate::DISABLED_PREFIX))
}

fn read_audit_entries_jsonl(path: &Path) -> Option<Vec<McpAuditEntry>> {
    let raw = fs::read_to_string(path).ok()?;
    let mut parsed: Vec<McpAuditEntry> = raw
        .lines()
        .filter_map(|line| serde_json::from_str::<McpAuditEntry>(line.trim()).ok())
        .collect();
    parsed.reverse(); // Newest first
    parsed.truncate(MAX_AUDIT_ENTRIES);
    Some(parsed)
}

/// Validates that a relative path has no parent traversal, root prefix, or NUL bytes.
pub fn validate_safe_relative_path(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Path cannot be empty".to_string()));
    }
    if trimmed.contains('\0') {
        return Err(AppError::Validation(
            "Path contains an invalid NUL byte".to_string(),
        ));
    }
    let normalized = trimmed.replace('\\', "/");
    let rel = PathBuf::from(&normalized);
    for component in rel.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(AppError::Validation(format!(
                    "Path escapes root boundary: {raw}"
                )));
            }
        }
    }
    Ok(rel)
}

/// Resolves `folder_path` inside `mods_root`, enforcing canonical containment
/// so symlinks, junctions, or traversal segments cannot escape `mods_root`.
pub fn resolve_contained_mod_path(
    mods_root: &Path,
    folder_path: &str,
) -> Result<PathBuf, AppError> {
    let canonical_root = mods_root.canonicalize().map_err(|error| {
        AppError::NotFound(format!(
            "Mods root is inaccessible ({}): {error}",
            mods_root.display()
        ))
    })?;

    let candidate = if Path::new(folder_path).is_absolute() {
        PathBuf::from(folder_path)
    } else {
        let rel = validate_safe_relative_path(folder_path)?;
        mods_root.join(rel)
    };

    let canonical_target = candidate.canonicalize().map_err(|_| {
        AppError::NotFound(format!(
            "Mod folder not found: '{folder_path}'. Call list_mods first to see valid folder_path values."
        ))
    })?;

    if !canonical_target.starts_with(&canonical_root) {
        return Err(AppError::Validation(format!(
            "Target path escapes configured Mods root: {folder_path}"
        )));
    }
    if !canonical_target.is_dir() {
        return Err(AppError::Validation(format!(
            "Target path is not a directory: {folder_path}"
        )));
    }
    Ok(canonical_target)
}

/// Resolves a regular file `file_path` inside `mods_root`, rejecting symlinks,
/// junctions, traversal segments, and directories.
pub fn resolve_contained_file_path(mods_root: &Path, file_path: &str) -> Result<PathBuf, AppError> {
    let canonical_root = mods_root.canonicalize().map_err(|error| {
        AppError::NotFound(format!(
            "Mods root is inaccessible ({}): {error}",
            mods_root.display()
        ))
    })?;

    let candidate = if Path::new(file_path).is_absolute() {
        PathBuf::from(file_path)
    } else {
        let rel = validate_safe_relative_path(file_path)?;
        mods_root.join(rel)
    };

    if fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(AppError::Validation(format!(
            "Symlinks are not allowed for file operations: {file_path}"
        )));
    }

    let canonical_file = candidate.canonicalize().map_err(|_| {
        AppError::NotFound(format!("File not found inside Mods root: '{file_path}'"))
    })?;

    if !canonical_file.starts_with(&canonical_root) {
        return Err(AppError::Validation(format!(
            "Target file escapes configured Mods root: {file_path}"
        )));
    }
    if !canonical_file.is_file() {
        return Err(AppError::Validation(format!(
            "Target path is not a regular file: {file_path}"
        )));
    }
    Ok(canonical_file)
}

/// Resolves an `.ini` file inside an already-validated `mod_root`.
pub fn resolve_contained_ini_path(
    mod_root: &Path,
    ini_relative_path: &str,
) -> Result<PathBuf, AppError> {
    let rel = validate_safe_relative_path(ini_relative_path)?;
    let canonical_mod = mod_root.canonicalize().map_err(|error| {
        AppError::NotFound(format!(
            "Mod folder is inaccessible ({}): {error}",
            mod_root.display()
        ))
    })?;
    let canonical_file = canonical_mod.join(rel).canonicalize().map_err(|_| {
        AppError::NotFound(format!(
            "INI file not found: '{ini_relative_path}'. Call get_mod_detail first to list available ini_files."
        ))
    })?;
    if !canonical_file.starts_with(&canonical_mod) {
        return Err(AppError::Validation(format!(
            "INI path escapes mod folder: {ini_relative_path}"
        )));
    }
    if !canonical_file.is_file() {
        return Err(AppError::Validation(format!(
            "Target is not a regular file: {ini_relative_path}"
        )));
    }
    let is_ini = canonical_file
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"));
    if !is_ini {
        return Err(AppError::Validation(
            "Only .ini files may be read via read_mod_ini".to_string(),
        ));
    }
    Ok(canonical_file)
}

/// Default EMMM2 app data directory for standalone `emmm-mcp` invocation.
pub fn default_app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("com.reynalivan.emmm");
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("com.reynalivan.emmm");
        }
    }
    PathBuf::from(".").join("com.reynalivan.emmm")
}

/// Detects the preferred MCP executable path: uses a sibling `emmm-mcp` binary
/// if present, otherwise falls back to the current `emmm` executable (Opsi A:
/// `emmm.exe --mcp-stdio`, no `externalBin` sidecar required).
pub fn detect_mcp_executable() -> (String, bool) {
    let bin_name = if cfg!(target_os = "windows") {
        "emmm-mcp.exe"
    } else {
        "emmm-mcp"
    };
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(dir) = current_exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.is_file() {
                return (sibling.to_string_lossy().to_string(), true);
            }
        }
        let exists = current_exe.is_file();
        return (current_exe.to_string_lossy().to_string(), exists);
    }
    (bin_name.to_string(), false)
}
