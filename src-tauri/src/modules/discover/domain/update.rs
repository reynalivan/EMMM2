use serde::{Deserialize, Serialize};

use super::{DiscoverFileEntryDto, DiscoverModDetailDto};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModUpdateStatus {
    Available,
    Dismissed,
    UpToDate,
    Error,
}

impl ModUpdateStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Dismissed => "dismissed",
            Self::UpToDate => "up_to_date",
            Self::Error => "error",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "available" => Self::Available,
            "dismissed" => Self::Dismissed,
            "error" => Self::Error,
            _ => Self::UpToDate,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModUpdateConfidence {
    FileHash,
    FileTimestamp,
    TimestampOnly,
}

impl ModUpdateConfidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FileHash => "file_hash",
            Self::FileTimestamp => "file_timestamp",
            Self::TimestampOnly => "timestamp_only",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "file_hash" => Self::FileHash,
            "file_timestamp" => Self::FileTimestamp,
            _ => Self::TimestampOnly,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModUpdateFileChangeKind {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModUpdateFileEntryDto {
    #[specta(type = f64)]
    pub file_id: u64,
    pub file_name: String,
    #[specta(type = f64)]
    pub filesize: u64,
    pub download_url: String,
    pub md5: Option<String>,
    #[specta(type = f64)]
    pub date_added: u64,
    pub change_kind: ModUpdateFileChangeKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModUpdateDiffDto {
    pub added: Vec<ModUpdateFileEntryDto>,
    pub changed: Vec<ModUpdateFileEntryDto>,
    pub removed: Vec<ModUpdateFileEntryDto>,
}

impl ModUpdateDiffDto {
    pub fn has_updates(&self) -> bool {
        !self.added.is_empty() || !self.changed.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModUpdateCheckDto {
    pub mod_id: String,
    pub mod_name: String,
    pub folder_path: String,
    pub is_safe: bool,
    #[specta(type = f64)]
    pub gb_item_id: u64,
    pub local_version: Option<String>,
    pub remote_version: Option<String>,
    #[specta(type = Option<f64>)]
    pub remote_date_modified: Option<u64>,
    pub status: ModUpdateStatus,
    pub confidence: ModUpdateConfidence,
    pub diff: ModUpdateDiffDto,
    pub last_checked_at: String,
    pub last_error: Option<String>,
    #[serde(default)]
    pub modified_locally: bool,
    #[serde(default)]
    pub prearmed_next_update: bool,
    #[serde(default)]
    pub available_newer_files: Vec<ModUpdateFileEntryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ModUpdateCheckSummaryDto {
    pub checked: u32,
    pub updates_found: u32,
    pub errors: u32,
    pub skipped_recent: u32,
    pub items: Vec<ModUpdateCheckDto>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModProvenance {
    pub mod_id: String,
    pub game_id: String,
    pub gb_item_id: u64,
    pub local_file_id: Option<u64>,
    pub local_file_md5: Option<String>,
    pub local_date_added: Option<u64>,
    pub local_date_modified: Option<u64>,
    pub local_version: Option<String>,
}

fn to_entry(
    file: &DiscoverFileEntryDto,
    change_kind: ModUpdateFileChangeKind,
) -> ModUpdateFileEntryDto {
    ModUpdateFileEntryDto {
        file_id: file.id,
        file_name: file.file_name.clone(),
        filesize: file.filesize,
        download_url: file.download_url.clone(),
        md5: file
            .md5
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase()),
        date_added: file.date_added,
        change_kind,
    }
}

/// Computes a non-destructive file-level update diff between locally tracked
/// GameBanana provenance and the latest remote mod profile.
pub fn diff_mod_files(
    local: &LocalModProvenance,
    remote: &DiscoverModDetailDto,
) -> (ModUpdateDiffDto, ModUpdateConfidence) {
    let mut diff = ModUpdateDiffDto::default();

    if let Some(local_file_id) = local.local_file_id.filter(|&id| id > 0) {
        let local_md5 = local
            .local_file_md5
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());

        if let Some(matched) = remote.files.iter().find(|file| file.id == local_file_id) {
            let remote_md5 = matched
                .md5
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase());

            let (changed, confidence) = match (local_md5.as_deref(), remote_md5.as_deref()) {
                (Some(l_md5), Some(r_md5)) => (l_md5 != r_md5, ModUpdateConfidence::FileHash),
                _ => (
                    local
                        .local_date_added
                        .is_some_and(|local_ts| matched.date_added > local_ts),
                    ModUpdateConfidence::FileTimestamp,
                ),
            };

            if changed {
                diff.changed
                    .push(to_entry(matched, ModUpdateFileChangeKind::Changed));
            }
            // Any newly added file uploaded after our tracked file is surfaced as added.
            let baseline_ts = local.local_date_added.unwrap_or(matched.date_added);
            for file in &remote.files {
                if file.id != local_file_id && file.date_added > baseline_ts {
                    diff.added
                        .push(to_entry(file, ModUpdateFileChangeKind::Added));
                }
            }
            return (diff, confidence);
        }

        // The file we originally installed is no longer listed remotely.
        diff.removed.push(ModUpdateFileEntryDto {
            file_id: local_file_id,
            file_name: format!("File #{local_file_id}"),
            filesize: 0,
            download_url: String::new(),
            md5: local_md5,
            date_added: local.local_date_added.unwrap_or(0),
            change_kind: ModUpdateFileChangeKind::Removed,
        });
        for file in &remote.files {
            if local
                .local_date_added
                .is_none_or(|local_ts| file.date_added > local_ts)
            {
                diff.added
                    .push(to_entry(file, ModUpdateFileChangeKind::Added));
            }
        }
        return (diff, ModUpdateConfidence::FileTimestamp);
    }

    // Legacy fallback: imported before file-level provenance existed.
    let baseline = local
        .local_date_modified
        .or(local.local_date_added)
        .unwrap_or(0);
    if remote.date_modified > baseline && baseline > 0 {
        for file in &remote.files {
            if file.date_added > baseline {
                diff.added
                    .push(to_entry(file, ModUpdateFileChangeKind::Added));
            }
        }
        if diff.added.is_empty() && !remote.files.is_empty() {
            // Surface latest file when submission date bumped without newer file timestamp.
            if let Some(latest) = remote.files.iter().max_by_key(|f| f.date_added) {
                diff.changed
                    .push(to_entry(latest, ModUpdateFileChangeKind::Changed));
            }
        }
    }
    (diff, ModUpdateConfidence::TimestampOnly)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_detail(files: Vec<DiscoverFileEntryDto>, date_modified: u64) -> DiscoverModDetailDto {
        DiscoverModDetailDto {
            id: 500,
            name: "Sample".to_string(),
            profile_url: "https://gamebanana.com/mods/500".to_string(),
            thumbnail_url: None,
            images: Vec::new(),
            author_name: "Author".to_string(),
            author_avatar: None,
            author_id: None,
            author_url: None,
            category_name: "Skins".to_string(),
            subcategory_name: None,
            mapped_category: "Character".to_string(),
            like_count: 0,
            view_count: 0,
            post_count: 0,
            download_count: None,
            date_added: 100,
            date_modified,
            date_updated: date_modified,
            is_nsfw: false,
            is_obsolete: false,
            was_featured: false,
            has_files: !files.is_empty(),
            version: Some("1.1".to_string()),
            description_lines: Vec::new(),
            description_html: None,
            tags: Vec::new(),
            alternate_sources: Vec::new(),
            requirements: Vec::new(),
            license_checklist: None,
            embed_urls: Vec::new(),
            subscriber_count: None,
            thanks_count: None,
            is_withheld: false,
            is_trashed: false,
            credits: Vec::new(),
            updates: Vec::new(),
            comments: Vec::new(),
            files,
        }
    }

    fn sample_file(
        id: u64,
        name: &str,
        md5: Option<&str>,
        date_added: u64,
    ) -> DiscoverFileEntryDto {
        DiscoverFileEntryDto {
            id,
            file_name: name.to_string(),
            filesize: 1024,
            download_url: format!("https://gamebanana.com/dl/{id}"),
            download_count: 0,
            md5: md5.map(str::to_string),
            av_result: None,
            date_added,
            description: None,
            version: None,
            is_archived: false,
            has_contents: false,
            analysis_result: None,
            analysis_verbose: None,
            contains_exe: false,
            analysis_warnings: Vec::new(),
        }
    }

    #[test]
    fn detects_changed_file_by_md5_and_new_uploads() {
        let local = LocalModProvenance {
            mod_id: "m1".to_string(),
            game_id: "g1".to_string(),
            gb_item_id: 500,
            local_file_id: Some(10),
            local_file_md5: Some("aaa".to_string()),
            local_date_added: Some(1000),
            local_date_modified: Some(1000),
            local_version: Some("1.0".to_string()),
        };
        let remote = sample_detail(
            vec![
                sample_file(10, "main.zip", Some("BBB"), 1000),
                sample_file(11, "hotfix.zip", Some("ccc"), 2000),
            ],
            2000,
        );

        let (diff, confidence) = diff_mod_files(&local, &remote);
        assert_eq!(confidence, ModUpdateConfidence::FileHash);
        assert_eq!(diff.changed.len(), 1);
        assert_eq!(diff.changed[0].file_id, 10);
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.added[0].file_id, 11);
        assert!(diff.removed.is_empty());
    }

    #[test]
    fn reports_up_to_date_when_md5_matches_and_no_newer_files() {
        let local = LocalModProvenance {
            mod_id: "m1".to_string(),
            game_id: "g1".to_string(),
            gb_item_id: 500,
            local_file_id: Some(10),
            local_file_md5: Some("aaa".to_string()),
            local_date_added: Some(1000),
            local_date_modified: Some(1000),
            local_version: Some("1.0".to_string()),
        };
        let remote = sample_detail(vec![sample_file(10, "main.zip", Some("AAA"), 1000)], 1000);

        let (diff, confidence) = diff_mod_files(&local, &remote);
        assert_eq!(confidence, ModUpdateConfidence::FileHash);
        assert!(!diff.has_updates());
        assert!(diff.removed.is_empty());
    }

    #[test]
    fn tracks_removed_file_and_replacement_as_added() {
        let local = LocalModProvenance {
            mod_id: "m1".to_string(),
            game_id: "g1".to_string(),
            gb_item_id: 500,
            local_file_id: Some(10),
            local_file_md5: Some("aaa".to_string()),
            local_date_added: Some(1000),
            local_date_modified: Some(1000),
            local_version: None,
        };
        let remote = sample_detail(vec![sample_file(12, "v2.zip", Some("ddd"), 3000)], 3000);

        let (diff, confidence) = diff_mod_files(&local, &remote);
        assert_eq!(confidence, ModUpdateConfidence::FileTimestamp);
        assert_eq!(diff.removed.len(), 1);
        assert_eq!(diff.removed[0].file_id, 10);
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.added[0].file_id, 12);
    }

    #[test]
    fn falls_back_to_timestamp_only_for_legacy_imports() {
        let local = LocalModProvenance {
            mod_id: "m1".to_string(),
            game_id: "g1".to_string(),
            gb_item_id: 500,
            local_file_id: None,
            local_file_md5: None,
            local_date_added: None,
            local_date_modified: Some(1000),
            local_version: None,
        };
        let remote = sample_detail(vec![sample_file(20, "new.zip", None, 2500)], 2500);

        let (diff, confidence) = diff_mod_files(&local, &remote);
        assert_eq!(confidence, ModUpdateConfidence::TimestampOnly);
        assert_eq!(diff.added.len(), 1);
    }
}
