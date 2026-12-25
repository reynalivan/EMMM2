use super::*;
use std::fs;
use tempfile::TempDir;

// Covers: NC-6.3-02 (Missing INI File)
#[test]
fn test_list_ini_files_filters_non_ini_noise() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("ModA");
    fs::create_dir(&mod_dir).unwrap();

    fs::write(mod_dir.join("desktop.ini"), "[.ShellClassInfo]").unwrap();
    fs::write(mod_dir.join("d3dx.ini"), "[Constants]\n$swapvar = 1").unwrap();
    fs::write(mod_dir.join("config.INI"), "[KeySwap]\nkey = v").unwrap();
    fs::write(mod_dir.join("readme.txt"), "notes").unwrap();

    let files = list_ini_files(&mod_dir).unwrap();
    let names: Vec<String> = files
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .collect();

    assert_eq!(names, vec!["config.INI", "d3dx.ini"]);
}

#[test]
fn test_list_ini_files_recurses_deterministically_and_skips_disabled_subtrees() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("ModA");
    fs::create_dir_all(mod_dir.join("Nested/Deep")).unwrap();
    fs::create_dir_all(mod_dir.join("DISABLEDHidden")).unwrap();
    fs::write(mod_dir.join("z.ini"), "[Constants]").unwrap();
    fs::write(mod_dir.join("Nested/a.INI"), "[Constants]").unwrap();
    fs::write(mod_dir.join("Nested/Deep/b.ini"), "[Constants]").unwrap();
    fs::write(mod_dir.join("DISABLEDHidden/ignored.ini"), "[Constants]").unwrap();

    let files = list_ini_files(&mod_dir).unwrap();
    let relative: Vec<String> = files
        .iter()
        .map(|path| {
            path.strip_prefix(&mod_dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();

    assert_eq!(relative, vec!["Nested/a.INI", "Nested/Deep/b.ini", "z.ini"]);
}

// Covers: TC-6.3-01 (Parse Variables)
#[test]
fn test_read_ini_document_parses_variable_lines() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("config.ini");
    fs::write(&ini_path, "[Constants]\n$swapvar = 1\n").unwrap();

    let doc = read_ini_document(&ini_path).unwrap();

    assert_eq!(doc.mode, IniReadMode::Structured);
    assert_eq!(doc.variables.len(), 1);
    assert_eq!(doc.variables[0].name, "$swapvar");
    assert_eq!(doc.variables[0].value, "1");
    assert_eq!(doc.variables[0].qualifier, None);
}

#[test]
fn test_read_ini_document_parses_qualified_variables() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("qualified.ini");
    fs::write(
        &ini_path,
        "[Constants]\nglobal $active = 1\npersist $mode = 2\nlocal $temp = 3\n",
    )
    .unwrap();

    let doc = read_ini_document(&ini_path).unwrap();
    assert_eq!(doc.variables.len(), 3);
    assert_eq!(doc.variables[0].qualifier.as_deref(), Some("global"));
    assert_eq!(doc.variables[1].qualifier.as_deref(), Some("persist"));
    assert_eq!(doc.variables[2].qualifier.as_deref(), Some("local"));
}

// Covers: TC-6.3-01 (Keybindings)
#[test]
fn test_read_ini_document_parses_keybinding_section() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("config.ini");
    fs::write(&ini_path, "[KeyChangeDress]\nkey = v\nback = b\n").unwrap();

    let doc = read_ini_document(&ini_path).unwrap();

    assert_eq!(doc.key_bindings.len(), 1);
    assert_eq!(doc.key_bindings[0].section_name, "KeyChangeDress");
    assert_eq!(doc.key_bindings[0].key.as_deref(), Some("v"));
    assert_eq!(doc.key_bindings[0].back.as_deref(), Some("b"));
}

#[test]
fn test_read_ini_document_parses_uppercase_key_and_back_directives() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("config.ini");
    fs::write(
        &ini_path,
        "[KeyChangeDress]\nKEY = CTRL+[\nBACK = NO_CTRL+ALT+]\n",
    )
    .unwrap();

    let doc = read_ini_document(&ini_path).unwrap();

    assert_eq!(doc.key_bindings.len(), 1);
    assert_eq!(doc.key_bindings[0].key.as_deref(), Some("CTRL+["));
    assert_eq!(doc.key_bindings[0].back.as_deref(), Some("NO_CTRL+ALT+]"));
}

#[test]
fn test_read_ini_document_retains_key_type_and_condition() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("config.ini");
    fs::write(
        &ini_path,
        "[KeyChangeDress]\nkey = n\nTYPE = toggle\ncondition = $active == 1\n",
    )
    .unwrap();

    let doc = read_ini_document(&ini_path).unwrap();

    assert_eq!(doc.key_bindings[0].binding_type.as_deref(), Some("toggle"));
    assert_eq!(
        doc.key_bindings[0].condition.as_deref(),
        Some("$active == 1")
    );
}

#[test]
fn test_read_ini_document_keeps_repeated_bindings_and_section_identity() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("keys.ini");
    fs::write(
        &ini_path,
        "[KeySwap]\nkey = v\nback = b\nkey = x\n[KEYSWAP]\nkey = y\nback = z\n",
    )
    .unwrap();

    let doc = read_ini_document(&ini_path).unwrap();
    assert_eq!(doc.key_bindings.len(), 3);
    assert_eq!(doc.key_bindings[0].key.as_deref(), Some("v"));
    assert_eq!(doc.key_bindings[0].back.as_deref(), Some("b"));
    assert_eq!(doc.key_bindings[1].key.as_deref(), Some("x"));
    assert_eq!(doc.key_bindings[2].key.as_deref(), Some("y"));
    assert_eq!(doc.key_bindings[2].back.as_deref(), Some("z"));
    assert!(doc
        .key_bindings
        .iter()
        .all(|binding| binding.section_name == "KeySwap"));
}

// Covers: TC-6.3-03 (BOM Handling)
#[test]
fn test_read_ini_document_detects_and_strips_bom_in_memory() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("bom.ini");

    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(b"[Constants]\n$var = 1\n");
    fs::write(&ini_path, bytes).unwrap();

    let doc = read_ini_document(&ini_path).unwrap();

    assert!(doc.had_bom);
    assert!(!doc.raw_lines[0].starts_with('\u{FEFF}'));
    assert_eq!(doc.mode, IniReadMode::Structured);
}

// Covers: NC-6.3-01 (Malformed Syntax)
#[test]
fn test_read_ini_document_malformed_section_falls_back_to_raw_mode() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("broken.ini");
    fs::write(&ini_path, "[Section\n$var = 1\n").unwrap();

    let doc = read_ini_document(&ini_path).unwrap();
    assert_eq!(doc.mode, IniReadMode::RawFallback);
}

// Covers: EC-6.01 (Shift-JIS / GBK INI)
#[test]
fn test_read_ini_decodes_shift_jis_gracefully() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("encoded.ini");

    // Encode "[Section]\nKey=Value" in Shift-JIS
    let (cow, _, _) = encoding_rs::SHIFT_JIS.encode("[Section]\nKey=Value");
    fs::write(&ini_path, cow).unwrap();

    // The implementation should use encoding_rs to detect invalid UTF-8 and try Shift-JIS
    let doc = read_ini_document(&ini_path).unwrap();
    // If it properly decodes, it will parse as Structured
    assert_eq!(doc.mode, IniReadMode::Structured);
    assert_eq!(doc.raw_lines[0], "[Section]");
}

#[test]
fn test_read_ini_decodes_windows_1252_smart_quotes_cleanly() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("citlali.ini");
    let mut raw = b"[Constants]\n; Use same ".to_vec();
    raw.extend_from_slice(&[0x93]);
    raw.extend_from_slice(b"barefoot toggle");
    raw.extend_from_slice(&[0x94, b'\n']);
    raw.extend_from_slice(b"$var = 1\n");
    fs::write(&ini_path, raw).unwrap();

    let doc = read_ini_document(&ini_path).unwrap();
    assert_eq!(doc.mode, IniReadMode::Structured);
    assert_eq!(doc.encoding, IniEncoding::Windows1252);
    assert_eq!(doc.raw_lines[1], "; Use same “barefoot toggle”");
}

// Covers: DI-6.02 (BOM Preservation metadata), EC-6.05
#[test]
fn test_read_ini_document_detects_crlf_newline_style() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("newline.ini");
    fs::write(&ini_path, "[Constants]\r\n$var = 1\r\n").unwrap();

    let doc = read_ini_document(&ini_path).unwrap();
    assert_eq!(doc.newline_style, NewlineStyle::CrLf);
}

#[test]
fn test_read_ini_document_tracks_mixed_and_final_terminators() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("mixed.ini");
    fs::write(&ini_path, b"one\r\ntwo\nthree\rfour").unwrap();

    let doc = read_ini_document(&ini_path).unwrap();
    assert_eq!(doc.raw_lines, vec!["one", "two", "three", "four"]);
    assert_eq!(
        doc.line_terminators,
        vec![
            LineTerminator::CrLf,
            LineTerminator::Lf,
            LineTerminator::Cr,
            LineTerminator::None,
        ]
    );
    assert_eq!(
        doc.source_hash,
        blake3::hash(b"one\r\ntwo\nthree\rfour")
            .to_hex()
            .to_string()
    );
}

// Covers: TC-18 (Over 2MB INI aborts)
#[test]
fn test_read_ini_aborts_over_2mb() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("huge.ini");

    // Create a file slightly larger than 2MB
    let huge_data = vec![b'A'; 2 * 1024 * 1024 + 1024];
    fs::write(&ini_path, huge_data).unwrap();

    let result = read_ini_document(&ini_path);
    assert!(result.is_err(), "Reading INI files > 2MB should be aborted");
    if let Err(e) = result {
        assert!(e.to_string().contains("too large"));
    }
}

#[test]
fn parse_structured_accepts_section_headers_with_inline_comments() {
    let tmp = TempDir::new().unwrap();
    let ini_path = tmp.path().join("commented.ini");
    fs::write(
        &ini_path,
        "[KeyToggle] ; swap outfit\nkey = CTRL+[\nback = NO_CTRL+ALT+]\n",
    )
    .unwrap();

    let doc = read_ini_document(&ini_path).unwrap();
    assert_eq!(doc.mode, IniReadMode::Structured);
    assert_eq!(doc.key_bindings.len(), 1);
    assert_eq!(doc.key_bindings[0].section_name, "KeyToggle");
    assert_eq!(doc.key_bindings[0].key.as_deref(), Some("CTRL+["));
    assert_eq!(doc.key_bindings[0].back.as_deref(), Some("NO_CTRL+ALT+]"));
}

#[test]
fn decode_ini_source_decodes_utf16be_cleanly_and_rejects_binary_or_broken_surrogates() {
    // Non-UTF8 / non-Shift-JIS / non-GBK even-length binary payload must not
    // masquerade as valid BOM-less UTF-16LE.
    let binary = [0x80_u8, 0xFE, 0x81, 0xFF, 0x90, 0xFD];
    let decoded_bin = super::parse_ini_document(Path::new("bin.ini"), &binary);
    assert_eq!(decoded_bin.mode, IniReadMode::RawFallback);

    // Valid UTF-16BE with BOM decodes cleanly as Structured.
    let mut utf16_be = vec![0xFE_u8, 0xFF];
    for ch in "[KeyTest]\nkey = v\n".encode_utf16() {
        utf16_be.extend_from_slice(&ch.to_be_bytes());
    }
    let decoded_be = super::parse_ini_document(Path::new("be.ini"), &utf16_be);
    assert_eq!(decoded_be.mode, IniReadMode::Structured);
    assert_eq!(decoded_be.encoding, IniEncoding::Utf16Be);
    assert!(decoded_be.had_bom);
    assert_eq!(decoded_be.key_bindings.len(), 1);

    // Broken UTF-16BE lone surrogate must still degrade safely to RawFallback.
    let broken_be = [0xFE_u8, 0xFF, 0xD8, 0x00];
    let decoded_broken_be = super::parse_ini_document(Path::new("broken_be.ini"), &broken_be);
    assert_eq!(decoded_broken_be.mode, IniReadMode::RawFallback);

    // UTF-16LE with BOM still decodes cleanly.
    let mut utf16_le = vec![0xFF_u8, 0xFE];
    for ch in "[KeyTest]\nkey = v\n".encode_utf16() {
        utf16_le.extend_from_slice(&ch.to_le_bytes());
    }
    let decoded_le = super::parse_ini_document(Path::new("le.ini"), &utf16_le);
    assert_eq!(decoded_le.mode, IniReadMode::Structured);
    assert_eq!(decoded_le.encoding, IniEncoding::Utf16Le);
    assert!(decoded_le.had_bom);
}

#[test]
fn test_list_ini_files_skips_disabled_ini_filenames_and_recovers_lossy_keybinds() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("ModA");
    fs::create_dir(&mod_dir).unwrap();
    fs::write(mod_dir.join("active.ini"), "[KeyTest]\nkey = V\n").unwrap();
    fs::write(mod_dir.join("DISABLED_variant.ini"), "[KeySkip]\nkey = X\n").unwrap();
    fs::write(mod_dir.join("disabled alt.ini"), "[KeySkip2]\nkey = Y\n").unwrap();

    let files = list_ini_files(&mod_dir).unwrap();
    let names: Vec<String> = files
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["active.ini"]);

    let bindings = parse_key_bindings_from_decoded("[KeyRecovered]\nkey = K\n", false);
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].section_name, "KeyRecovered");
    assert_eq!(bindings[0].key.as_deref(), Some("K"));
}

#[test]
fn test_list_ini_files_skips_dot_dirs_live_helper_and_parses_multi_qualifiers() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("ModB");
    let emmm_dir = mod_dir.join(".emmm");
    fs::create_dir_all(&emmm_dir).unwrap();

    fs::write(
        mod_dir.join("mod.ini"),
        "[Constants]\nglobal persist $a = 1\npersist global $b = 2\n",
    )
    .unwrap();
    fs::write(
        mod_dir.join(".emmm_live_state.ini"),
        "[Constants]\nglobal persist $emmm_m_deadbeef = 0\n",
    )
    .unwrap();
    fs::write(emmm_dir.join("hidden.ini"), "[Constants]\n$skip = 1\n").unwrap();

    let files = list_ini_files(&mod_dir).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file_name().unwrap().to_string_lossy(), "mod.ini");

    let doc = read_ini_document(&files[0]).unwrap();
    assert_eq!(doc.variables.len(), 2);
    assert_eq!(doc.variables[0].name, "$a");
    assert_eq!(
        doc.variables[0].qualifier.as_deref(),
        Some("global persist")
    );
    assert_eq!(doc.variables[1].name, "$b");
    assert_eq!(
        doc.variables[1].qualifier.as_deref(),
        Some("global persist")
    );
}

#[test]
fn test_keybinding_parser_preserves_semicolon_key_tokens() {
    let bindings = parse_key_bindings_from_decoded(
        "[KeySemi]\nkey = ;\nback = CTRL+;\n[KeySpacedSemi]\nkey = CTRL + ; ; toggle visor\n[KeyCommented]\nkey = V ; comment\n",
        false,
    );
    assert_eq!(bindings.len(), 3);
    assert_eq!(bindings[0].key.as_deref(), Some(";"));
    assert_eq!(bindings[0].back.as_deref(), Some("CTRL+;"));
    assert_eq!(bindings[1].key.as_deref(), Some("CTRL + ;"));
    assert_eq!(bindings[2].key.as_deref(), Some("V"));
}
