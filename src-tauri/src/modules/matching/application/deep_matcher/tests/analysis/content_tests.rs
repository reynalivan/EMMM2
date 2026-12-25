use super::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[test]
fn even_length_non_utf8_ini_falls_back_to_lossy_utf8_instead_of_utf16_mojibake() {
    let mut bytes = b"; comment ".to_vec();
    bytes.push(0xE9); // single Latin-1 byte; total length is even
    bytes.extend_from_slice(b"\n[TextureOverrideTest]\nhash = d94c8962\n");
    if !bytes.len().is_multiple_of(2) {
        bytes.push(b' ');
    }
    let decoded = decode_ini_bytes(&bytes);
    assert!(decoded.contains("hash = d94c8962"));
}

#[test]
fn utf16_le_with_bom_decodes_cleanly() {
    let mut bytes = vec![0xFF, 0xFE];
    for ch in "[TextureOverrideTest]\nhash = d94c8962\n".encode_utf16() {
        bytes.extend_from_slice(&ch.to_le_bytes());
    }
    let decoded = decode_ini_bytes(&bytes);
    assert!(decoded.contains("hash = d94c8962"));
}

#[test]
fn test_extract_plain_hash() {
    let text = "hash = d94c8962";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["d94c8962"]);
}

#[test]
fn test_extract_hash_with_0x_prefix() {
    let text = "hash = 0xd94c8962";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["d94c8962"]);
}

#[test]
fn test_extract_hash_16hex_tail() {
    let text = "hash = 00000000d94c8962";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["d94c8962"]);
}

#[test]
fn test_extract_hash_no_space() {
    let text = "hash=abcd1234";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["abcd1234"]);
}

#[test]
fn test_extract_hash_uppercase() {
    let text = "HASH = ABC123DE";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["abc123de"]);
}

#[test]
fn test_extract_multiple_hashes() {
    let text = "hash = 12345678\nhash = abcdef00";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes.len(), 2);
    assert!(hashes.contains(&"12345678".to_string()));
    assert!(hashes.contains(&"abcdef00".to_string()));
}

#[test]
fn test_extract_ignores_invalid_hash() {
    let text = "hash = invalid\nhash = 12345678";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["12345678"]);
}

#[test]
fn test_extract_ignores_16byte_non_ascii_hash_without_panicking() {
    let text = "hash = éééééééé\nhash = 12345678";
    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["12345678"]);
}

#[test]
fn test_extract_ignores_non_hash_keys() {
    let text = "[TextureOverride]\nhashing = 12345678\nvalue = abc";
    let hashes = extract_hashes_from_ini_text(text);
    assert!(hashes.is_empty());
}

#[test]
fn test_extract_empty_text() {
    let hashes = extract_hashes_from_ini_text("");
    assert!(hashes.is_empty());
}

#[test]
fn test_normalize_hash_strips_0x() {
    assert_eq!(normalize_hash("0xd94c8962"), Some("d94c8962".to_string()));
    assert_eq!(normalize_hash("0Xabcd1234"), Some("abcd1234".to_string()));
}

#[test]
fn test_normalize_hash_takes_last_8_of_16() {
    assert_eq!(
        normalize_hash("00000000d94c8962"),
        Some("d94c8962".to_string())
    );
}

#[test]
fn test_normalize_hash_rejects_invalid_length() {
    assert_eq!(normalize_hash("abc"), None);
    assert_eq!(normalize_hash("abcdefghijklmnop123"), None);
}

#[test]
fn test_normalize_hash_rejects_non_hex() {
    assert_eq!(normalize_hash("gggggggg"), None);
    assert_eq!(normalize_hash("12345XYZ"), None);
}

#[test]
fn test_normalize_hash_lowercase() {
    assert_eq!(normalize_hash("ABCD1234"), Some("abcd1234".to_string()));
}

#[test]
fn test_decode_utf8_ini() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("test.ini");
    fs::write(&path, "hash = d94c8962\n").expect("write utf8");

    let content = decode_ini_content(&path).expect("decode utf8");
    assert!(content.contains("hash = d94c8962"));
}

#[test]
fn test_decode_empty_ini() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("empty.ini");
    fs::write(&path, "").expect("write empty");

    let content = decode_ini_content(&path).expect("decode empty");
    assert_eq!(content, "");
}

#[test]
fn test_decode_with_cap_exposes_only_the_requested_prefix() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("capped.ini");
    let prefix = "hash = d94c8962\n";
    let payload = format!("{prefix}{}", "x".repeat(32 * 1024));
    fs::write(&path, payload).expect("write capped source");

    let content = decode_ini_content_with_cap(&path, Some(prefix.len())).expect("decode prefix");

    assert_eq!(content, prefix);
}

#[test]
fn test_decode_utf16le_with_bom() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("utf16.ini");

    let text = "hash=test";
    let mut utf16_bytes = vec![0xFF, 0xFE];
    for c in text.chars() {
        let word = c as u16;
        utf16_bytes.extend_from_slice(&word.to_le_bytes());
    }

    fs::write(&path, utf16_bytes).expect("write utf16");

    let content = decode_ini_content(&path).expect("decode utf16");
    assert!(content.contains("hash=test"));
}

#[test]
fn test_decode_fallback_lossy() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("invalid.ini");

    fs::write(&path, vec![0xFF, 0xFE, 0xFD, 0x80]).expect("write invalid utf8");

    let content = decode_ini_content(&path).expect("decode fallback");
    assert!(!content.is_empty());
}

#[test]
fn test_decode_nonexistent_file() {
    let result = decode_ini_content(Path::new("/nonexistent/path/file.ini"));
    assert!(result.is_err());
}

#[test]
fn test_extract_from_decoded_utf8() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("config.ini");
    fs::write(
        &path,
        "[TextureOverride]\nhash = 12345678\nhash = abcdef00\n",
    )
    .expect("write config");

    let content = decode_ini_content(&path).expect("decode config");
    let hashes = extract_hashes_from_ini_text(&content);

    assert_eq!(hashes.len(), 2);
    assert!(hashes.contains(&"12345678".to_string()));
    assert!(hashes.contains(&"abcdef00".to_string()));
}

#[test]
fn test_structural_tokenization_extracts_section_key_and_path_buckets() {
    // Covers: TC-2.2-INI-Task7-01
    let text = r#"
        [TextureOverrideDilucVB]
        filename = Characters/Diluc/body_diffuse.dds
        run = 1
        key = 1234
    "#;

    let config = IniTokenizationConfig {
        short_token_whitelist: vec!["vb".to_string()],
        ..Default::default()
    };
    let buckets = extract_structural_ini_tokens(text, &config.prepare());

    assert_eq!(
        buckets.section_tokens,
        vec!["diluc".to_string(), "vb".to_string()]
    );
    assert_eq!(buckets.key_tokens, vec!["filename".to_string()]);
    assert!(buckets.path_tokens.contains(&"characters".to_string()));
    assert!(buckets.path_tokens.contains(&"diluc".to_string()));
    assert!(buckets.path_tokens.contains(&"body".to_string()));
    assert!(buckets.path_tokens.contains(&"diffuse".to_string()));
    assert!(!buckets.path_tokens.contains(&"dds".to_string()));
    assert!(!buckets.key_tokens.contains(&"run".to_string()));
}

#[test]
fn test_structural_tokenization_merges_schema_rules_with_safe_defaults() {
    // Covers: TC-2.2-INI-Task7-02
    let text = r#"
        [ShaderOverrideAether]
        character = Aether/avatar.buf
        texture = Travelers/Lumine/tex_diffuse.dds
        run = 1
        metadata = 1234
    "#;

    let config = IniTokenizationConfig {
        ini_key_blacklist: vec!["character".to_string()],
        ini_key_whitelist: vec!["metadata".to_string()],
        short_token_whitelist: vec!["buf".to_string()],
        ..Default::default()
    };
    let buckets = extract_structural_ini_tokens(text, &config.prepare());

    assert_eq!(buckets.section_tokens, vec!["aether".to_string()]);
    assert_eq!(buckets.key_tokens, vec!["metadata".to_string()]);
    assert!(buckets.path_tokens.contains(&"lumine".to_string()));
    assert!(!buckets.key_tokens.contains(&"character".to_string()));
}

#[test]
fn test_path_detection_ignores_extension_case() {
    // 3DMigoto INIs are hand-written, so ".DDS" and ".dds" both turn up. The
    // RHS is matched case-insensitively without lowercasing it first, and that
    // is only visible on an uppercase extension.
    let text = "filename = Characters/Diluc/Body_Diffuse.DDS\n";

    let buckets = extract_structural_ini_tokens(text, &IniTokenizationConfig::default().prepare());

    assert!(buckets.path_tokens.contains(&"diffuse".to_string()));
    assert!(buckets.path_tokens.contains(&"characters".to_string()));
    assert_eq!(buckets.path_strings, vec!["Body_Diffuse".to_string()]);
}

#[test]
fn test_stacked_section_prefixes_are_all_stripped() {
    // Section names stack their type prefixes, so stripping has to repeat
    // until none match. `section_strings` is what shows it: "resource" is a
    // stopword, so a half-stripped name still yields the right *tokens*.
    let text = "[TextureOverrideResourceKleeBody]\n";

    let buckets = extract_structural_ini_tokens(text, &IniTokenizationConfig::default().prepare());

    assert_eq!(buckets.section_strings, vec!["KleeBody".to_string()]);
    assert_eq!(
        buckets.section_tokens,
        vec!["body".to_string(), "klee".to_string()]
    );
}

use crate::modules::matching::application::deep_matcher::MatchMode;
use crate::modules::workspace::api::scanner::core::walker;

fn write_ini(path: &std::path::Path, hash: &str, section_token: &str, path_token: &str) {
    let text = format!(
        "[TextureOverride{section_token}]\nhash = {hash}\nfilename = Characters/{path_token}/body_diffuse.dds\n"
    );
    std::fs::write(path, text).expect("write ini");
}

#[test]
fn test_collect_deep_signals_quick_budget_enforces_two_root_ini_sorted() {
    // Covers: TC-2.2-Task8-01
    let temp = tempfile::TempDir::new().expect("temp dir");
    let folder = temp.path().join("quick_budget_mod");
    std::fs::create_dir_all(&folder).expect("create folder");
    std::fs::create_dir_all(folder.join("nested")).expect("create nested");

    write_ini(&folder.join("c.ini"), "33333333", "Yoimiya", "yoimiya");
    write_ini(&folder.join("a.ini"), "11111111", "Raiden", "raiden");
    write_ini(&folder.join("b.ini"), "22222222", "Ayaka", "ayaka");
    write_ini(
        &folder.join("nested").join("z.ini"),
        "44444444",
        "Diluc",
        "diluc",
    );

    let content = walker::scan_folder_content(&folder, 3);
    let signals = collect_deep_signals(
        &folder,
        &content,
        MatchMode::Quick,
        &IniTokenizationConfig::default().prepare(),
    );

    assert_eq!(signals.scanned_ini_files, QUICK_MAX_INI_FILES);
    assert_eq!(signals.ini_hashes, vec!["11111111", "22222222"]);
    assert!(signals.ini_section_tokens.contains(&"raiden".to_string()));
    assert!(signals.ini_section_tokens.contains(&"ayaka".to_string()));
    assert!(!signals.ini_hashes.contains(&"33333333".to_string()));
    assert!(!signals.ini_hashes.contains(&"44444444".to_string()));
}

#[test]
fn test_collect_deep_signals_full_budget_caps_total_bytes() {
    // Covers: TC-2.2-Task8-02
    let temp = tempfile::TempDir::new().expect("temp dir");
    let folder = temp.path().join("full_budget_mod");
    std::fs::create_dir_all(&folder).expect("create folder");

    let payload = "a".repeat(220 * 1024);
    for idx in 1..=6 {
        let hash = format!("{idx}{idx}{idx}{idx}{idx}{idx}{idx}{idx}");
        let filename = format!("{idx:02}.ini");
        let ini_text = format!(
            "[TextureOverrideSignal{idx}]\nhash = {hash}\nfilename = Characters/Entry{idx}/body_diffuse.dds\n;{payload}\n"
        );
        std::fs::write(folder.join(filename), ini_text).expect("write ini");
    }

    let content = walker::scan_folder_content(&folder, 3);
    let signals = collect_deep_signals(
        &folder,
        &content,
        MatchMode::FullScoring,
        &IniTokenizationConfig::default().prepare(),
    );

    assert_eq!(signals.scanned_ini_bytes, FULL_MAX_TOTAL_INI_BYTES);
    assert_eq!(signals.scanned_ini_files, 5);
    assert!(!signals.ini_hashes.contains(&"66666666".to_string()));
}

#[test]
fn test_gimi_schema_preserves_default_matching_signals() {
    use crate::modules::matching::application::deep_matcher::analysis::content::{
        extract_structural_ini_tokens, IniTokenizationConfig,
    };

    const INI: &str = r#"
[TextureOverrideAyakaBody]
hash = 8a1b2c3d
ib = ResourceAyakaBodyIB
ps-t0 = ResourceAyakaBodyDiffuse

[ResourceAyakaBodyDiffuse]
filename = Ayaka\AyakaBodyDiffuse.dds

[TextureOverrideAyakaHead]
character = Ayaka
texture = AyakaHead.dds
resource = ResourceAyakaHead
name = Ayaka Kamisato
path = mods\Ayaka\head.dds
"#;

    let defaults = IniTokenizationConfig::default().prepare();
    let schema = crate::modules::games::api::game::schema_loader::load_schema(
        std::path::Path::new("resources"),
        0,
    );
    let gimi = IniTokenizationConfig {
        stopwords: schema.stopwords.clone(),
        short_token_whitelist: schema.short_token_whitelist.clone(),
        ini_key_blacklist: schema.ini_key_blacklist.clone(),
        ini_key_whitelist: schema.ini_key_whitelist.clone(),
    }
    .prepare();

    let default_buckets = extract_structural_ini_tokens(INI, &defaults);
    let gimi_buckets = extract_structural_ini_tokens(INI, &gimi);

    for key in ["character", "filename", "name", "path"] {
        assert!(default_buckets.key_tokens.contains(&key.to_string()));
        assert!(gimi_buckets.key_tokens.contains(&key.to_string()));
    }
    assert!(gimi_buckets.path_tokens.contains(&"ayaka".to_string()));
}

#[test]
fn test_extract_hashes_skips_shader_override_and_strips_inline_comments() {
    let text = r#"
        [ShaderOverrideBody]
        hash = 0123456789abcdef
        hash = 9999aaaa ; shader hash must stay skipped

        [TextureOverrideRaidenBody]
        hash = deadbeef ; Raiden diffuse
        hash = 0xcafe1234 # alternate hash
    "#;

    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["deadbeef".to_string(), "cafe1234".to_string()]);
}

#[test]
fn test_tokenizer_extracts_rhs_paths_on_unlisted_keys_and_transliterates_non_ascii() {
    let text = r#"
        [TextureOverrideSlot]
        ps-t0 = Textures/宵宫_body.webp ; diffuse hint
        vb0 = Meshes/ayaka_main.vb
        ib = Meshes/ayaka_head.ib
    "#;

    let buckets = extract_structural_ini_tokens(text, &IniTokenizationConfig::default().prepare());

    assert!(buckets.path_tokens.contains(&"xiao".to_string()));
    assert!(buckets.path_tokens.contains(&"gong".to_string()));
    assert!(buckets.path_tokens.contains(&"ayaka".to_string()));
    assert!(!buckets.path_tokens.contains(&"diffuse".to_string()));
    assert!(!buckets.path_tokens.contains(&"hint".to_string()));
}

#[test]
fn test_ini_reference_tokens_multi_hash_and_priority_selection() {
    let text = r#"
        [TextureOverrideSlot]
        hash = deadbeef, cafe1234
        run = CommandListAyakaHair
        ps-t0 = ResourceRaidenDiffuse
    "#;

    let hashes = extract_hashes_from_ini_text(text);
    assert_eq!(hashes, vec!["deadbeef".to_string(), "cafe1234".to_string()]);

    let buckets = extract_structural_ini_tokens(text, &IniTokenizationConfig::default().prepare());
    assert!(buckets.section_tokens.contains(&"ayaka".to_string()));
    assert!(buckets.section_tokens.contains(&"raiden".to_string()));
    assert!(buckets.section_strings.contains(&"AyakaHair".to_string()));

    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("backup")).unwrap();
    fs::write(dir.path().join("desktop.ini"), "[.ShellClassInfo]").unwrap();
    fs::write(
        dir.path().join("backup/alt_00.ini"),
        "[TextureOverrideDummy]\nhash = bbbb2222\n",
    )
    .unwrap();
    for idx in 0..9 {
        fs::write(
            dir.path().join(format!("extra_{idx:02}.ini")),
            "[TextureOverrideExtra]\nhash = 11110000\n",
        )
        .unwrap();
    }
    fs::write(
        dir.path().join("mod.ini"),
        "[TextureOverrideAyaka]\nhash = aaaa1111\n",
    )
    .unwrap();

    let content =
        crate::modules::workspace::api::scanner::core::walker::scan_folder_content(dir.path(), 3);
    let signals = collect_deep_signals(
        dir.path(),
        &content,
        crate::modules::matching::application::deep_matcher::MatchMode::FullScoring,
        &IniTokenizationConfig::default().prepare(),
    );
    assert!(signals.ini_hashes.contains(&"aaaa1111".to_string()));
    assert!(!signals.ini_hashes.contains(&"bbbb2222".to_string()));
}
