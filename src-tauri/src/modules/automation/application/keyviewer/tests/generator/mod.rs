//! Unit tests for the file generation pipeline.

use tempfile::TempDir;

use crate::modules::automation::application::keyviewer::generator::{
    atomic_write, create_staging_directory, discover_reload_key, generate_keybind_text,
    generate_keybind_text_with_options, generate_keyviewer_ini as generate_keyviewer_ini_for_game,
    generate_keyviewer_ini_for_namespace_with_layout,
    generate_keyviewer_ini_for_namespace_with_layout_and_pages,
    generate_keyviewer_ini_for_namespace_with_layout_pages_and_keys,
    generate_keyviewer_ini_for_namespace_with_options, generate_status_text, replace_directory,
    resolve_d3dx_ini_path, write_keybind_files, write_status_file, KeyViewerLayoutOptions,
    KeybindTextOptions, SourceKeyBinding, StatusFields,
};
use crate::modules::automation::application::keyviewer::matcher::{
    MatchConfidence, MatchResult, RuntimeSentinel, RuntimeSentinelSource,
};
use crate::modules::automation::application::keyviewer::models::KeyViewerPanel;
use crate::modules::library::api::ini::document::KeyBinding;
use crate::modules::matching::api::deep_matcher::models::types::RuntimeResourceKind;

fn make_keybinding(section: &str, key: Option<&str>, back: Option<&str>) -> KeyBinding {
    KeyBinding {
        section_name: section.to_string(),
        key: key.map(|s| s.to_string()),
        back: back.map(|s| s.to_string()),
        binding_type: None,
        condition: None,
        key_line_idx: None,
        back_line_idx: None,
    }
}

fn make_panel(name: &str, sentinels: &[&str]) -> KeyViewerPanel {
    KeyViewerPanel {
        sources: Vec::new(),
        match_result: MatchResult {
            object_name: name.to_string(),
            object_type: "Character".to_string(),
            score: 50.0,
            matched_hashes: sentinels.iter().map(|s| s.to_string()).collect(),
            matched_targets: Vec::new(),
            sentinels: sentinels
                .iter()
                .map(|hash| RuntimeSentinel {
                    hash: (*hash).to_string(),
                    resource_kind: RuntimeResourceKind::PositionVb,
                    callback_slot: "vb0".to_string(),
                    match_first_index: None,
                    source: RuntimeSentinelSource::Harvest {
                        section_name: "TextureOverrideFixturePosition".to_string(),
                        file_path: std::path::PathBuf::from("fixture.ini"),
                    },
                })
                .collect(),
            confidence: MatchConfidence::High,
        },
    }
}

fn generate_keyviewer_ini(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    _legacy_path: &str,
) -> String {
    generate_keyviewer_ini_for_game(
        panels,
        toggle_key,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap()
}

mod atomic_tests;
mod card_image_tests;
mod ini_tests;
mod keybind_text_tests;
mod reload_key_tests;
mod status_tests;
