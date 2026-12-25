use super::snapshot::{list_daily_snapshots, DailySnapshotSummaryDto};
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;
use chrono::Utc;
use regex::Regex;
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

const MAX_LOG_TAIL_LINES: usize = 500;

#[derive(Debug, Serialize)]
struct RedactedGameDiagnostic {
    id: String,
    game_type: String,
    launch_mode: String,
    has_instance_path: bool,
    instance_path_exists: bool,
    has_mod_path: bool,
    mod_path_exists: bool,
    has_pre_launch_hook: bool,
}

#[derive(Debug, Serialize)]
struct DiagnosticLogManifest {
    source_file: String,
    size_bytes: u64,
    omitted_bytes: u64,
    included_lines: usize,
    modified_utc: Option<String>,
}

#[derive(Debug, Serialize)]
struct DiagnosticSupportBundle {
    generated_at_utc: String,
    app_version: String,
    os: String,
    arch: String,
    active_game_id: Option<String>,
    theme: String,
    language: String,
    hotkeys_enabled: bool,
    auto_reload_on_game_focus: bool,
    auto_focus_on_manual_reload: bool,
    restore_focus_after_reload: bool,
    ui_scale: f32,
    glass_blur_intensity: f32,
    reduce_motion_override: bool,
    games: Vec<RedactedGameDiagnostic>,
    daily_snapshots: Vec<DailySnapshotSummaryDto>,
    log_manifest: Vec<DiagnosticLogManifest>,
    log_tail: Vec<String>,
}

/// Export a secret-free diagnostic support JSON report containing app state, snapshot index, and recent log lines.
pub fn export_diagnostic_bundle(
    app_data_dir: &Path,
    log_dir: Option<&Path>,
    config: &ConfigService,
    dest_path: &Path,
) -> Result<String, AppError> {
    let settings = config.get_settings();
    let games = settings
        .games
        .iter()
        .map(|g| RedactedGameDiagnostic {
            id: g.id.clone(),
            game_type: g.game_type.to_string(),
            launch_mode: g.launch_mode.as_persisted().to_string(),
            has_instance_path: !g.instance_path.as_os_str().is_empty(),
            instance_path_exists: g.instance_path.exists(),
            has_mod_path: !g.mod_path.as_os_str().is_empty(),
            mod_path_exists: g.mod_path.exists(),
            has_pre_launch_hook: g.pre_launch.as_ref().is_some_and(|p| p.enabled),
        })
        .collect();

    let daily_snapshots = list_daily_snapshots(app_data_dir).unwrap_or_default();
    let (log_tail, log_manifest) = read_recent_log_tail_with_manifest(log_dir, MAX_LOG_TAIL_LINES);

    let bundle = DiagnosticSupportBundle {
        generated_at_utc: Utc::now().to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        active_game_id: settings.active_game_id,
        theme: settings.theme,
        language: settings.language,
        hotkeys_enabled: settings.hotkeys.enabled,
        auto_reload_on_game_focus: settings.hotkeys.auto_reload_on_game_focus,
        auto_focus_on_manual_reload: settings.hotkeys.auto_focus_on_manual_reload,
        restore_focus_after_reload: settings.hotkeys.restore_focus_after_reload,
        ui_scale: settings.display_comfort.ui_scale,
        glass_blur_intensity: settings.display_comfort.glass_blur_intensity,
        reduce_motion_override: settings.display_comfort.reduce_motion_override,
        games,
        daily_snapshots,
        log_manifest,
        log_tail,
    };

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(&bundle)?;
    atomic_write(dest_path, &json)?;
    Ok(dest_path.to_string_lossy().to_string())
}

fn read_recent_log_tail_with_manifest(
    log_dir: Option<&Path>,
    max_lines: usize,
) -> (Vec<String>, Vec<DiagnosticLogManifest>) {
    let lines = read_recent_log_tail(log_dir, max_lines);
    let mut manifest = Vec::new();
    if let Some(dir) = log_dir {
        let primary = dir.join("emmm.log");
        if let Ok(meta) = fs::metadata(&primary) {
            if meta.is_file() {
                let included_bytes: u64 = lines.iter().map(|l| (l.len() + 1) as u64).sum();
                let omitted_bytes = meta.len().saturating_sub(included_bytes);
                let modified_utc = meta
                    .modified()
                    .ok()
                    .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339());
                manifest.push(DiagnosticLogManifest {
                    source_file: "emmm.log".to_string(),
                    size_bytes: meta.len(),
                    omitted_bytes,
                    included_lines: lines.len(),
                    modified_utc,
                });
            }
        }
    }
    (lines, manifest)
}

fn read_recent_log_tail(log_dir: Option<&Path>, max_lines: usize) -> Vec<String> {
    let Some(dir) = log_dir else {
        return Vec::new();
    };
    let primary = dir.join("emmm.log");
    let mut lines: Vec<String> = fs::read(&primary)
        .ok()
        .map(|bytes| {
            String::from_utf8_lossy(&bytes)
                .lines()
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();

    // If the active log is shorter than max_lines after rotation, prepend tail of newest sibling emmm*.log.
    if lines.len() < max_lines {
        if let Ok(entries) = fs::read_dir(dir) {
            let mut rotated: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
                .flatten()
                .filter_map(|e| {
                    let path = e.path();
                    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
                    if name == "emmm.log" || !name.starts_with("emmm") || !name.ends_with(".log") {
                        return None;
                    }
                    let meta = fs::metadata(&path).ok()?;
                    if !meta.is_file() {
                        return None;
                    }
                    Some((meta.modified().ok()?, path))
                })
                .collect();
            rotated.sort_by_key(|item| std::cmp::Reverse(item.0));
            if let Some((_, newest_rotated)) = rotated.first() {
                if let Ok(bytes) = fs::read(newest_rotated) {
                    let need = max_lines - lines.len();
                    let prev_lines: Vec<String> = String::from_utf8_lossy(&bytes)
                        .lines()
                        .map(ToOwned::to_owned)
                        .collect();
                    let start = prev_lines.len().saturating_sub(need);
                    let mut combined = prev_lines[start..].to_vec();
                    combined.append(&mut lines);
                    lines = combined;
                }
            }
        }
    }

    let start = lines.len().saturating_sub(max_lines);
    let ctx = RedactionContext::from_env();
    lines[start..]
        .iter()
        .map(|line| ctx.anonymize(line))
        .collect()
}

struct RedactionContext {
    user_profile: Option<String>,
    user_name: Option<String>,
    machine_name: Option<String>,
}

impl RedactionContext {
    fn from_env() -> Self {
        let user_profile = std::env::var("USERPROFILE")
            .ok()
            .or_else(|| std::env::var("HOME").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let user_name = std::env::var("USERNAME")
            .ok()
            .or_else(|| std::env::var("USER").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let machine_name = std::env::var("COMPUTERNAME")
            .ok()
            .or_else(|| std::env::var("HOSTNAME").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self::new(user_profile, user_name, machine_name)
    }

    fn new(
        user_profile: Option<String>,
        user_name: Option<String>,
        machine_name: Option<String>,
    ) -> Self {
        Self {
            user_profile,
            user_name,
            machine_name,
        }
    }

    fn anonymize(&self, input: &str) -> String {
        if input.is_empty() {
            return String::new();
        }
        static USER_PATH_RE: OnceLock<Regex> = OnceLock::new();
        static COMMON_DIR_RE: OnceLock<Regex> = OnceLock::new();
        static BEARER_RE: OnceLock<Regex> = OnceLock::new();
        static KV_SECRET_RE: OnceLock<Regex> = OnceLock::new();
        static EMAIL_RE: OnceLock<Regex> = OnceLock::new();

        let user_path_re = USER_PATH_RE.get_or_init(|| {
            Regex::new(r#"(?i)([A-Za-z]:)?([\\/])Users[\\/][^\\/:*?"<>|\r\n]+"#)
                .expect("valid user path regex")
        });
        let common_dir_re = COMMON_DIR_RE.get_or_init(|| {
            Regex::new(
                r#"(?i)([\\/])(AppData|Documents|Desktop|Downloads|Pictures|Videos|Music|OneDrive)([\\/])"#,
            )
            .expect("valid common user dir regex")
        });
        let bearer_re = BEARER_RE.get_or_init(|| {
            Regex::new(r#"(?i)\bBearer\s+[A-Za-z0-9\-._~+/]+=*"#).expect("valid bearer regex")
        });
        let kv_secret_re = KV_SECRET_RE.get_or_init(|| {
            Regex::new(
                r#"(?i)(api[_-]?key|access[_-]?token|refresh[_-]?token|secret|password)(\s*[=:]\s*["']?)([^\s&,"']+)"#,
            )
            .expect("valid kv secret regex")
        });
        let email_re = EMAIL_RE.get_or_init(|| {
            Regex::new(r#"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}"#)
                .expect("valid email regex")
        });

        let mut out = input.to_string();

        // 0. Redact common secrets & emails before token boundary passes.
        out = bearer_re
            .replace_all(&out, "Bearer <REDACTED>")
            .into_owned();
        out = kv_secret_re
            .replace_all(&out, |caps: &regex::Captures<'_>| {
                let val = caps.get(3).map_or("", |m| m.as_str());
                if matches!(
                    val.to_ascii_lowercase().as_str(),
                    "true" | "false" | "null" | "none"
                ) {
                    return caps.get(0).map_or("", |m| m.as_str()).to_string();
                }
                format!("{}{}<REDACTED>", &caps[1], &caps[2])
            })
            .into_owned();
        out = email_re.replace_all(&out, "<EMAIL>").into_owned();

        // 1. Exact user profile directory (case-insensitive)
        if let Some(profile) = self.user_profile.as_deref() {
            out = replace_ascii_case_insensitive(&out, profile, "<USER_PROFILE>");
            let forward = profile.replace('\\', "/");
            if forward != profile {
                out = replace_ascii_case_insensitive(&out, &forward, "<USER_PROFILE>");
            }
        }

        // 2. Any remaining \Users\<name> or /Users/<name> path segment
        let lower_out = out.to_ascii_lowercase();
        if lower_out.contains("users\\") || lower_out.contains("users/") {
            out = user_path_re
                .replace_all(&out, |caps: &regex::Captures<'_>| {
                    let drive = caps.get(1).map_or("", |m| m.as_str());
                    let sep = caps.get(2).map_or("\\", |m| m.as_str());
                    format!("{drive}{sep}Users{sep}<USER>")
                })
                .into_owned();
        }

        // 3. Common per-user subdirectories
        out = common_dir_re
            .replace_all(&out, |caps: &regex::Captures<'_>| {
                let left = caps.get(1).map_or("\\", |m| m.as_str());
                let dir = caps.get(2).map_or("", |m| m.as_str()).to_ascii_uppercase();
                let right = caps.get(3).map_or("\\", |m| m.as_str());
                format!("{left}<{dir}>{right}")
            })
            .into_owned();

        // 4. Standalone account/machine tokens (safe even for 1-char names)
        if let Some(name) = self.user_name.as_deref() {
            out = replace_token_boundary_ci(&out, name, "<USER>");
        }
        if let Some(name) = self.machine_name.as_deref() {
            out = replace_token_boundary_ci(&out, name, "<MACHINE>");
        }

        out
    }
}

fn replace_token_boundary_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    let trimmed = needle.trim();
    if trimmed.is_empty() {
        return haystack.to_string();
    }
    let needle_lower = trimmed.to_lowercase();
    let needle_char_count = trimmed.chars().count();
    let hay_chars: Vec<(usize, char)> = haystack.char_indices().collect();
    let hay_lower_chars: Vec<char> = haystack.chars().flat_map(char::to_lowercase).collect();
    // Safe fallback for exotic Unicode expansions where lowercased length differs from source.
    if hay_lower_chars.len() != hay_chars.len() {
        return replace_ascii_case_insensitive(haystack, trimmed, replacement);
    }
    let needle_chars: Vec<char> = needle_lower.chars().collect();
    if needle_chars.is_empty() || needle_chars.len() > hay_lower_chars.len() {
        return haystack.to_string();
    }

    let mut result = String::with_capacity(haystack.len());
    let mut last_byte = 0;
    let mut i = 0;
    while i + needle_chars.len() <= hay_lower_chars.len() {
        if hay_lower_chars[i..i + needle_chars.len()] == needle_chars[..] {
            let prev_is_alnum = i > 0 && hay_chars[i - 1].1.is_alphanumeric();
            let next_char = hay_chars.get(i + needle_chars.len()).map(|(_, c)| *c);
            let next_is_alnum = next_char.is_some_and(char::is_alphanumeric);
            let is_drive_letter =
                needle_char_count == 1 && next_char == Some(':') && !prev_is_alnum;
            if !prev_is_alnum && !next_is_alnum && !is_drive_letter {
                let start_byte = hay_chars[i].0;
                let end_byte = hay_chars
                    .get(i + needle_chars.len())
                    .map_or(haystack.len(), |(b, _)| *b);
                result.push_str(&haystack[last_byte..start_byte]);
                result.push_str(replacement);
                last_byte = end_byte;
                i += needle_chars.len();
                continue;
            }
        }
        i += 1;
    }
    if last_byte == 0 {
        return haystack.to_string();
    }
    result.push_str(&haystack[last_byte..]);
    result
}

fn replace_ascii_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let needle_lower = needle.to_ascii_lowercase();
    let hay_lower = haystack.to_ascii_lowercase();
    let mut result = String::with_capacity(haystack.len());
    let mut last = 0;
    for (idx, _) in hay_lower.match_indices(&needle_lower) {
        if idx < last
            || !haystack.is_char_boundary(idx)
            || !haystack.is_char_boundary(idx + needle.len())
        {
            continue;
        }
        result.push_str(&haystack[last..idx]);
        result.push_str(replacement);
        last = idx + needle.len();
    }
    result.push_str(&haystack[last..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymizes_paths_without_corrupting_words_for_short_usernames() {
        let ctx = RedactionContext::new(
            Some(r"C:\Users\g".to_string()),
            Some("g".to_string()),
            Some("DESKTOP-AB12".to_string()),
        );
        let input = r"Loading mod from C:\Users\g\AppData\Roaming\EMMM on DESKTOP-AB12 as user g";
        let redacted = ctx.anonymize(input);
        assert!(redacted.contains("Loading"));
        assert!(!redacted.contains("Loadin<USER>"));
        assert!(redacted.contains(r"<USER_PROFILE>\<APPDATA>\Roaming\EMMM"));
        assert!(redacted.contains("<MACHINE>"));
        assert!(redacted.ends_with("as user <USER>"));
    }

    #[test]
    fn anonymizes_other_user_paths_and_forward_slashes() {
        let ctx = RedactionContext::new(None, None, None);
        assert_eq!(
            ctx.anonymize(r"Failed opening D:\Users\Alice\Downloads\mod.zip"),
            r"Failed opening D:\Users\<USER>\<DOWNLOADS>\mod.zip"
        );
        assert_eq!(
            ctx.anonymize("Failed opening C:/Users/Bob/Documents/a.ini"),
            "Failed opening C:/Users/<USER>/<DOCUMENTS>/a.ini"
        );
    }

    #[test]
    fn read_recent_log_tail_redacts_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("emmm.log");
        fs::write(&log_path, r"ERR C:\Users\Someone\Desktop\secret.ini").unwrap();
        let tail = read_recent_log_tail(Some(dir.path()), 10);
        assert_eq!(tail.len(), 1);
        assert!(!tail[0].contains("Someone"));
        assert!(tail[0].contains(r"\Users\<USER>\<DESKTOP>\secret.ini"));
    }

    #[test]
    fn redacts_secrets_emails_colon_users_and_preserves_drive_letters() {
        let ctx = RedactionContext::new(None, Some("c".to_string()), None);
        let input = "Authorization: Bearer abc.def-123 api_key=sk_test_99 password_required=false user alice@example.com on C:\\mods";
        let out = ctx.anonymize(input);
        assert!(out.contains("Bearer <REDACTED>"));
        assert!(out.contains("api_key=<REDACTED>"));
        assert!(out.contains("password_required=false"));
        assert!(out.contains("<EMAIL>"));
        assert!(out.contains("C:\\mods"));

        let ctx_user = RedactionContext::new(None, Some("Alice".to_string()), None);
        assert_eq!(ctx_user.anonymize("owner=alice:42"), "owner=<USER>:42");
    }

    #[test]
    fn read_recent_log_tail_combines_rotated_log_when_primary_is_short() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("emmm.1.log"), "line1\nline2\n").unwrap();
        fs::write(dir.path().join("emmm.log"), "line3\n").unwrap();
        let tail = read_recent_log_tail(Some(dir.path()), 3);
        assert_eq!(tail, vec!["line1", "line2", "line3"]);
    }
}
