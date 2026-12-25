//! GameBanana `RawFileList` archive path matching and deterministic update safety vetoes.
//!
//! Pure local heuristics — requires no external matching backend.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use super::DiscoverFileEntryDto;

const SKIP_BASENAMES: [&str; 3] = ["desktop.ini", "thumbs.db", ".ds_store"];
const NESTED_ARCHIVE_EXTS: [&str; 3] = [".zip", ".rar", ".7z"];
const UNPROVEN_GROWTH_FLOOR_BYTES: u64 = 20 * 1024 * 1024;
const UNPROVEN_GROWTH_FACTOR: u64 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedArchiveListing {
    pub has_nested_archive: bool,
    pub has_models: bool,
    pub has_textures: bool,
    pub paths: BTreeSet<String>,
    pub names: BTreeSet<String>,
    pub inis: BTreeSet<String>,
    pub folder_tokens: BTreeSet<String>,
}

impl NormalizedArchiveListing {
    pub fn from_raw_lines(lines: &[String]) -> Option<Self> {
        let mut parts: Vec<Vec<String>> = Vec::new();
        for raw in lines {
            let normalized = raw.trim().replace('\\', "/").to_ascii_lowercase();
            let segments: Vec<String> = normalized
                .trim_matches('/')
                .split('/')
                .filter(|seg| !seg.is_empty())
                .map(str::to_owned)
                .collect();
            let Some(last) = segments.last() else {
                continue;
            };
            if segments.iter().any(|s| s == "__macosx") || SKIP_BASENAMES.contains(&last.as_str()) {
                continue;
            }
            parts.push(segments);
        }
        if parts.is_empty() {
            return None;
        }

        let has_nested_archive = parts.iter().any(|segs| {
            let last = &segs[segs.len() - 1];
            NESTED_ARCHIVE_EXTS.iter().any(|ext| last.ends_with(ext))
        });

        // Strip common single wrapper folders the same way installers flatten archives.
        let mut wrapper_folders = Vec::new();
        while parts.iter().all(|segs| segs.len() > 1)
            && parts.iter().all(|segs| segs[0] == parts[0][0])
        {
            wrapper_folders.push(parts[0][0].clone());
            for segs in &mut parts {
                segs.remove(0);
            }
        }

        let mut paths = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut inis = BTreeSet::new();
        let mut folder_tokens = BTreeSet::new();
        let mut has_models = false;
        let mut has_textures = false;

        for segs in &parts {
            let (last, folders) = segs.split_last()?;
            let clean_name = strip_disabled_prefix(last);
            let mut rel = folders.join("/");
            if !folders.is_empty() {
                rel.push('/');
            }
            rel.push_str(clean_name);

            let ext = clean_name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            if is_model_ext(ext) {
                has_models = true;
            } else if ext == "dds" {
                has_textures = true;
            } else if ext == "ini" {
                inis.insert(clean_name.to_owned());
            }

            paths.insert(rel);
            names.insert(clean_name.to_owned());
            for folder in folders {
                collect_ascii_tokens(folder, &mut folder_tokens);
            }
        }
        for folder in &wrapper_folders {
            collect_ascii_tokens(folder, &mut folder_tokens);
        }

        (!paths.is_empty()).then_some(Self {
            has_nested_archive,
            has_models,
            has_textures,
            paths,
            names,
            inis,
            folder_tokens,
        })
    }

    pub fn is_settings_only(&self) -> bool {
        !self.has_models && !self.has_textures && !self.has_nested_archive && !self.inis.is_empty()
    }
}

fn strip_disabled_prefix(name: &str) -> &str {
    name.strip_prefix("disabled ")
        .or_else(|| name.strip_prefix("disabled"))
        .unwrap_or(name)
}

fn is_model_ext(ext: &str) -> bool {
    matches!(ext, "buf" | "ib" | "vb")
        || ext
            .strip_prefix("vb")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn collect_ascii_tokens(text: &str, out: &mut BTreeSet<String>) {
    for token in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if token.len() >= 2 {
            out.insert(token.to_ascii_lowercase());
        }
    }
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let shared = a.intersection(b).count();
    let union = a.len() + b.len() - shared;
    if union == 0 {
        0.0
    } else {
        shared as f64 / union as f64
    }
}

fn kept_ratio(source: &BTreeSet<String>, candidate: &BTreeSet<String>) -> f64 {
    if source.is_empty() {
        0.0
    } else {
        source.intersection(candidate).count() as f64 / source.len() as f64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateSafetyVetoReason {
    UnprovenSizeGrowth,
    SettingsOnlyForAssetMod,
    AmbiguousDuplicateFileId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct ArchiveCandidateMatchDto {
    #[specta(type = f64)]
    pub file_id: u64,
    pub file_name: String,
    pub path_jaccard: f64,
    pub name_source_kept: f64,
    pub ini_jaccard: f64,
    pub folder_token_jaccard: f64,
    pub composite_score: f64,
    pub candidate_nested_archive: bool,
    pub veto_reason: Option<UpdateSafetyVetoReason>,
}

#[derive(Debug, Clone)]
pub struct CanonicalFileSet {
    pub files: Vec<DiscoverFileEntryDto>,
    pub ambiguous_ids: BTreeSet<u64>,
}

/// Deduplicates identical duplicate file IDs and isolates conflicting IDs as ambiguous.
pub fn canonicalize_remote_files(files: &[DiscoverFileEntryDto]) -> CanonicalFileSet {
    let mut by_id: HashMap<u64, Vec<&DiscoverFileEntryDto>> = HashMap::new();
    let mut out = Vec::with_capacity(files.len());
    let mut ambiguous_ids = BTreeSet::new();

    for file in files {
        if file.id == 0 {
            out.push(file.clone());
        } else {
            by_id.entry(file.id).or_default().push(file);
        }
    }

    let mut ids: Vec<u64> = by_id.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let group = &by_id[&id];
        let first = group[0];
        let all_same = group.iter().all(|other| {
            other.file_name == first.file_name
                && other.filesize == first.filesize
                && other.date_added == first.date_added
                && other.md5 == first.md5
        });
        if all_same {
            out.push(first.clone());
        } else {
            ambiguous_ids.insert(id);
        }
    }
    CanonicalFileSet {
        files: out,
        ambiguous_ids,
    }
}

pub fn evaluate_safety_veto(
    source_size: Option<u64>,
    source_listing: Option<&NormalizedArchiveListing>,
    candidate: &DiscoverFileEntryDto,
    candidate_listing: Option<&NormalizedArchiveListing>,
    has_release_proof: bool,
    is_ambiguous_id: bool,
) -> Option<UpdateSafetyVetoReason> {
    if is_ambiguous_id {
        return Some(UpdateSafetyVetoReason::AmbiguousDuplicateFileId);
    }
    if !has_release_proof {
        if let Some(src_bytes) = source_size.filter(|&s| s > 0) {
            if candidate.filesize > UNPROVEN_GROWTH_FLOOR_BYTES
                && candidate.filesize > src_bytes.saturating_mul(UNPROVEN_GROWTH_FACTOR)
            {
                return Some(UpdateSafetyVetoReason::UnprovenSizeGrowth);
            }
        }
    }
    if let (Some(src), Some(cand)) = (source_listing, candidate_listing) {
        if (src.has_models || src.has_textures) && cand.is_settings_only() {
            return Some(UpdateSafetyVetoReason::SettingsOnlyForAssetMod);
        }
    }
    None
}

fn extract_variant_tokens(text: &str) -> BTreeSet<String> {
    const STOP: [&str; 9] = [
        "mod", "skin", "ver", "version", "zip", "rar", "7z", "fix", "update",
    ];
    let mut out = BTreeSet::new();
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        let tok = raw.to_ascii_lowercase();
        if tok.len() >= 2 && !STOP.contains(&tok.as_str()) {
            out.insert(tok);
        }
    }
    out
}

fn variant_overlap_score(
    hint_tokens: &BTreeSet<String>,
    file_name: &str,
    description: Option<&str>,
) -> f64 {
    if hint_tokens.is_empty() {
        return 0.0;
    }
    let score_tokens = |tokens: &BTreeSet<String>| {
        0.7 * kept_ratio(hint_tokens, tokens) + 0.3 * jaccard(hint_tokens, tokens)
    };
    let name_tokens = extract_variant_tokens(file_name);
    let name_score = score_tokens(&name_tokens);
    let desc_score = description
        .map(extract_variant_tokens)
        .map(|dt| score_tokens(&dt))
        .unwrap_or(0.0);
    name_score.max(desc_score * 0.85)
}

/// Score and rank remote candidate archives against an installed source listing and size.
pub fn rank_update_candidates(
    source_size: Option<u64>,
    source_lines: &[String],
    candidates: &[DiscoverFileEntryDto],
    candidate_listings: &HashMap<u64, Vec<String>>,
) -> Vec<ArchiveCandidateMatchDto> {
    rank_update_candidates_with_hint(
        source_size,
        source_lines,
        candidates,
        candidate_listings,
        None,
    )
}

/// Like [`rank_update_candidates`], with an optional trailing variant hint used to break ties
/// when multiple multi-file variants share identical archive structure.
pub fn rank_update_candidates_with_hint(
    source_size: Option<u64>,
    source_lines: &[String],
    candidates: &[DiscoverFileEntryDto],
    candidate_listings: &HashMap<u64, Vec<String>>,
    source_variant_hint: Option<&str>,
) -> Vec<ArchiveCandidateMatchDto> {
    let canonical = canonicalize_remote_files(candidates);
    let source_listing = NormalizedArchiveListing::from_raw_lines(source_lines);
    let parsed_hint = source_variant_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(extract_variant_tokens)
        .filter(|tokens| !tokens.is_empty());
    let hint_tokens: BTreeSet<String> = parsed_hint.unwrap_or_else(|| {
        source_listing
            .as_ref()
            .map(|src| src.folder_tokens.clone())
            .unwrap_or_default()
    });

    // Deduplicate identical duplicate file IDs while retaining one flagged entry per ambiguous ID.
    let mut seen_ambiguous: BTreeSet<u64> = BTreeSet::new();
    let mut effective_candidates: Vec<&DiscoverFileEntryDto> =
        Vec::with_capacity(canonical.files.len() + canonical.ambiguous_ids.len());
    for file in &canonical.files {
        effective_candidates.push(file);
    }
    for file in candidates {
        if canonical.ambiguous_ids.contains(&file.id) && seen_ambiguous.insert(file.id) {
            effective_candidates.push(file);
        }
    }

    let mut ranked = Vec::with_capacity(effective_candidates.len());
    let mut variant_scores: HashMap<u64, f64> = HashMap::with_capacity(effective_candidates.len());

    for cand in effective_candidates {
        let is_ambiguous = canonical.ambiguous_ids.contains(&cand.id);
        let cand_listing = candidate_listings
            .get(&cand.id)
            .and_then(|lines| NormalizedArchiveListing::from_raw_lines(lines));
        let veto_reason = evaluate_safety_veto(
            source_size,
            source_listing.as_ref(),
            cand,
            cand_listing.as_ref(),
            false,
            is_ambiguous,
        );
        let (path_jaccard, name_source_kept, ini_jaccard, folder_token_jaccard, nested) =
            match (source_listing.as_ref(), cand_listing.as_ref()) {
                (Some(src), Some(dst)) => (
                    jaccard(&src.paths, &dst.paths),
                    kept_ratio(&src.names, &dst.names),
                    jaccard(&src.inis, &dst.inis),
                    jaccard(&src.folder_tokens, &dst.folder_tokens),
                    dst.has_nested_archive,
                ),
                (_, Some(dst)) => (0.0, 0.0, 0.0, 0.0, dst.has_nested_archive),
                _ => (0.0, 0.0, 0.0, 0.0, false),
            };
        let composite_score = 0.40 * path_jaccard
            + 0.25 * name_source_kept
            + 0.20 * ini_jaccard
            + 0.15 * folder_token_jaccard;

        variant_scores.insert(
            cand.id,
            variant_overlap_score(&hint_tokens, &cand.file_name, cand.description.as_deref()),
        );
        ranked.push(ArchiveCandidateMatchDto {
            file_id: cand.id,
            file_name: cand.file_name.clone(),
            path_jaccard,
            name_source_kept,
            ini_jaccard,
            folder_token_jaccard,
            composite_score,
            candidate_nested_archive: nested,
            veto_reason,
        });
    }

    // Quantize scores to integer buckets so the tie-breaking comparator is strictly transitive.
    let score_bucket = |score: f64| -> i64 { (score * 1_000_000.0).round() as i64 };
    ranked.sort_by(|a, b| {
        a.veto_reason
            .is_some()
            .cmp(&b.veto_reason.is_some())
            .then_with(|| score_bucket(b.composite_score).cmp(&score_bucket(a.composite_score)))
            .then_with(|| {
                let va = variant_scores.get(&a.file_id).copied().unwrap_or(0.0);
                let vb = variant_scores.get(&b.file_id).copied().unwrap_or(0.0);
                score_bucket(vb).cmp(&score_bucket(va))
            })
            .then_with(|| a.file_id.cmp(&b.file_id))
    });
    ranked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: u64, name: &str, size: u64) -> DiscoverFileEntryDto {
        DiscoverFileEntryDto {
            id,
            file_name: name.to_string(),
            filesize: size,
            download_url: format!("https://gamebanana.com/dl/{id}"),
            download_count: 10,
            md5: None,
            av_result: None,
            date_added: 100 + id,
            description: None,
            version: None,
            is_archived: false,
            has_contents: true,
            analysis_result: None,
            analysis_verbose: None,
            contains_exe: false,
            analysis_warnings: Vec::new(),
        }
    }

    #[test]
    fn listing_normalization_strips_wrappers_junk_and_disabled() {
        let src = NormalizedArchiveListing::from_raw_lines(&[
            "Wrap/Mod/a.ini".into(),
            "Wrap/Mod/Tex/body.dds".into(),
            "__MACOSX/Wrap/._a.ini".into(),
            "Wrap/Thumbs.db".into(),
        ])
        .unwrap();
        let cand = NormalizedArchiveListing::from_raw_lines(&[
            "V2/Mod/DISABLEDa.ini".into(),
            "V2/Mod/Tex/body.dds".into(),
        ])
        .unwrap();
        assert_eq!(jaccard(&src.paths, &cand.paths), 1.0);
        assert!(src.has_textures);
    }

    #[test]
    fn vetoes_block_unproven_growth_and_settings_only_candidates() {
        let src_lines = vec![
            "Mod/skin.ini".into(),
            "Mod/body.dds".into(),
            "Mod/mesh.buf".into(),
        ];
        let good = file(1, "skin_v2.zip", 4 * 1024 * 1024);
        let huge = file(2, "mega_pack.zip", 80 * 1024 * 1024);
        let ini_only = file(3, "config_fix.zip", 4096);

        let mut listings = HashMap::new();
        listings.insert(
            1,
            vec![
                "Mod/skin.ini".into(),
                "Mod/body.dds".into(),
                "Mod/mesh.buf".into(),
            ],
        );
        listings.insert(2, vec!["Mod/skin.ini".into(), "Mod/body.dds".into()]);
        listings.insert(3, vec!["Mod/skin.ini".into()]);

        let ranked = rank_update_candidates(
            Some(2 * 1024 * 1024),
            &src_lines,
            &[huge, ini_only, good],
            &listings,
        );
        assert_eq!(ranked[0].file_id, 1);
        assert_eq!(ranked[0].veto_reason, None);
        assert!(ranked
            .iter()
            .any(|r| r.file_id == 2
                && r.veto_reason == Some(UpdateSafetyVetoReason::UnprovenSizeGrowth)));
        assert!(ranked.iter().any(|r| r.file_id == 3
            && r.veto_reason == Some(UpdateSafetyVetoReason::SettingsOnlyForAssetMod)));
    }

    #[test]
    fn breaks_ties_using_trailing_variant_tokens() {
        let src_lines = vec!["Mod/skin.ini".into(), "Mod/body.dds".into()];
        let v_dark = file(1, "ayaka_skin_dark.zip", 1024);
        let v_light = file(2, "ayaka_skin_light.zip", 1024);
        let mut listings = HashMap::new();
        listings.insert(1, src_lines.clone());
        listings.insert(2, src_lines.clone());

        let ranked = rank_update_candidates_with_hint(
            Some(1024),
            &src_lines,
            &[v_dark, v_light],
            &listings,
            Some("Ayaka Skin - Light"),
        );
        assert_eq!(ranked[0].file_id, 2);
        assert_eq!(ranked[1].file_id, 1);

        // Descriptive matching filename must still beat a shorter wrong variant.
        let v_long_light = file(10, "ayaka_light_v2_final_nov2026_hotfix_full.zip", 1024);
        let v_short_dark = file(11, "ayaka_dark.zip", 1024);
        let v_long_light_dup = v_long_light.clone();
        let mut listings2 = HashMap::new();
        listings2.insert(10, src_lines.clone());
        listings2.insert(11, src_lines.clone());
        let ranked2 = rank_update_candidates_with_hint(
            Some(1024),
            &src_lines,
            &[v_short_dark, v_long_light, v_long_light_dup],
            &listings2,
            Some("Ayaka Skin - Light"),
        );
        assert_eq!(ranked2.len(), 2);
        assert_eq!(ranked2[0].file_id, 10);
    }
}
