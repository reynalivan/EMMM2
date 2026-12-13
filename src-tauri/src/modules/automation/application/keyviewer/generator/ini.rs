use crate::modules::automation::application::keyviewer::models::KeyViewerPanel;
use crate::modules::games::domain::models::GameType;
use crate::shared::errors::AppError;

use super::keybind_text::keybind_file_name;

pub fn default_text_api_namespace(game_type: GameType) -> Option<&'static str> {
    match game_type {
        GameType::Gimi => Some("GIMIv8"),
        GameType::Srmi => Some("SRMIv1"),
        GameType::Wwmi => Some("WWMIv1"),
        GameType::Zzmi => Some("ZZMIv1"),
        GameType::Efmi => None,
    }
}

fn text_api_namespace(game_type: GameType) -> Result<&'static str, AppError> {
    default_text_api_namespace(game_type).ok_or_else(|| {
        AppError::Validation(
            "KeyViewer text overlay is not supported by the installed EFMI profile".to_string(),
        )
    })
}

fn validate_text_namespace(namespace: &str) -> Result<&str, AppError> {
    let trimmed = namespace.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.'))
    {
        return Err(AppError::Validation(format!(
            "KeyViewer text renderer namespace is invalid: {namespace}"
        )));
    }
    Ok(trimmed)
}

fn section_component(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn validate_sentinel(hash: &str) -> Result<(), AppError> {
    if hash.len() == 8 && hash.chars().all(|character| character.is_ascii_hexdigit()) {
        return Ok(());
    }
    Err(AppError::Validation(format!(
        "KeyViewer sentinel must be an 8-digit resource hash: {hash}"
    )))
}

fn detection_variable(index: usize) -> String {
    format!("$emmm_kv_detect_{index:03}")
}

fn keyviewer_resource(index: usize) -> String {
    format!("ResourceEMMM_KeyViewer_{index:03}")
}

fn keyviewer_box_resource(index: usize) -> String {
    format!("ResourceEMMM_KeyViewerBox_{index}")
}

const OVERLAY_STATUS_LEFT: f32 = -0.96;
const OVERLAY_STATUS_RIGHT: f32 = -0.30;
const OVERLAY_PANEL_LEFT: f32 = -0.96;
const OVERLAY_PANEL_RIGHT: f32 = -0.56;
const OVERLAY_STATUS_TOP: f32 = 0.92;
const OVERLAY_STATUS_BOTTOM: f32 = 0.46;
const OVERLAY_PANEL_TOP: f32 = -0.24;
const OVERLAY_PANEL_BOTTOM: f32 = -0.92;
const OVERLAY_TEXT_ALIGNMENT_LEFT: u8 = 0;
const OVERLAY_VERTICAL_ANCHOR_BOTTOM: u8 = 3;
const OVERLAY_STATUS_SCALE: f32 = 1.00;
const OVERLAY_CHARACTER_SCALE: f32 = 0.92;
/// Bumped when generated overlay output changes so existing overlays are republished.
pub const KEYVIEWER_LAYOUT_REVISION: u8 = 8;

fn text_box_data(left: f32, top: f32, right: f32, bottom: f32, scale: f32) -> String {
    format!(
        "{left:.2} {top:.2} {right:.2} {bottom:.2}  1 1 1 1  0 0 0 0.92  0.02 0.02  {OVERLAY_TEXT_ALIGNMENT_LEFT} {OVERLAY_VERTICAL_ANCHOR_BOTTOM}  0  {scale:.2}"
    )
}

fn status_box_data() -> String {
    text_box_data(
        OVERLAY_STATUS_LEFT,
        OVERLAY_STATUS_TOP,
        OVERLAY_STATUS_RIGHT,
        OVERLAY_STATUS_BOTTOM,
        OVERLAY_STATUS_SCALE,
    )
}

/// Keep every character panel anchored to the same normalized viewport box.
/// Character match order must not affect where the active panel is rendered.
fn character_box_data() -> String {
    text_box_data(
        OVERLAY_PANEL_LEFT,
        OVERLAY_PANEL_TOP,
        OVERLAY_PANEL_RIGHT,
        OVERLAY_PANEL_BOTTOM,
        OVERLAY_CHARACTER_SCALE,
    )
}

fn resource_path(resource_root: &str, relative: &str) -> Result<String, AppError> {
    let resource_root = resource_root.trim_matches(['/', '\\']);
    if resource_root.is_empty() {
        return Ok(relative.to_string());
    }
    if resource_root
        .split(['/', '\\'])
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(AppError::Validation(
            "KeyViewer resource root is not a safe relative path".to_string(),
        ));
    }
    Ok(format!("{resource_root}/{relative}"))
}

/// Generate one additive, package-portable KeyViewer entrypoint.
///
/// The observer uses resource-hash TextureOverrides only to set its own
/// per-frame flags. Rendering happens before the `post` resets, so a detected
/// character disappears on the next frame it is no longer rendered.
#[cfg(test)]
pub fn generate_keyviewer_ini(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    game_type: GameType,
) -> Result<String, AppError> {
    generate_keyviewer_ini_for_resources(panels, toggle_key, game_type, "")
}

/// Generate an entrypoint with independently configurable KeyViewer panels and
/// preset status banner.
#[cfg(test)]
pub fn generate_keyviewer_ini_with_options(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    game_type: GameType,
    keyviewer_enabled: bool,
    preset_status_overlay_enabled: bool,
) -> Result<String, AppError> {
    generate_keyviewer_ini_for_resources_with_options(
        panels,
        toggle_key,
        game_type,
        "",
        keyviewer_enabled,
        preset_status_overlay_enabled,
    )
}

/// Generate an entrypoint that reads text resources from the single stable
/// `generations/` directory. The caller publishes that directory from a
/// complete staging tree before refreshing the entrypoint.
#[cfg(test)]
pub fn generate_keyviewer_ini_for_resources(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    game_type: GameType,
    resource_root: &str,
) -> Result<String, AppError> {
    generate_keyviewer_ini_for_resources_with_options(
        panels,
        toggle_key,
        game_type,
        resource_root,
        true,
        false,
    )
}

/// Generate an entrypoint that reads resources from a stable directory while
/// independently controlling the KeyViewer and preset status panels.
pub fn generate_keyviewer_ini_for_resources_with_options(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    game_type: GameType,
    resource_root: &str,
    keyviewer_enabled: bool,
    preset_status_overlay_enabled: bool,
) -> Result<String, AppError> {
    generate_keyviewer_ini_for_namespace_with_options(
        panels,
        toggle_key,
        game_type,
        None,
        resource_root,
        keyviewer_enabled,
        preset_status_overlay_enabled,
    )
}

/// Generate an entrypoint using an optionally discovered `TextPrinter` namespace
/// (falling back to the game profile's default when `None`).
pub fn generate_keyviewer_ini_for_namespace_with_options(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    game_type: GameType,
    text_namespace_override: Option<&str>,
    resource_root: &str,
    keyviewer_enabled: bool,
    preset_status_overlay_enabled: bool,
) -> Result<String, AppError> {
    let text_namespace = match text_namespace_override {
        Some(namespace) => validate_text_namespace(namespace)?,
        None => text_api_namespace(game_type)?,
    };
    let toggle_key = if keyviewer_enabled {
        Some(
            crate::modules::automation::application::hotkeys::validate_3dmigoto_binding(
                toggle_key,
            )?,
        )
    } else {
        None
    };
    if keyviewer_enabled {
        for sentinel in panels
            .iter()
            .flat_map(|panel| panel.match_result.sentinels.iter())
        {
            validate_sentinel(&sentinel.hash)?;
        }
    }

    let mut lines = vec![
        "; =================================================================".to_string(),
        "; KeyViewer.ini — generated by EMMM. Do not edit manually.".to_string(),
        "; Requires the installed package text renderer and active".to_string(),
        "; checktextureoverride callbacks for the selected targets.".to_string(),
        "; =================================================================".to_string(),
        "; EMMM-Artifact: KeyViewer v1".to_string(),
        "namespace = EMMMv1".to_string(),
        String::new(),
        "[Constants]".to_string(),
    ];

    if keyviewer_enabled {
        lines.push("global persist $emmm_kv_active = 0".to_string());
    }

    if keyviewer_enabled {
        for index in 0..panels.len() {
            lines.push(format!("global {} = 0", detection_variable(index)));
        }
    }

    if keyviewer_enabled {
        lines.extend([
            String::new(),
            "[KeyEMMMv1_ToggleOverlay]".to_string(),
            format!(
                "key = {}",
                toggle_key
                    .as_deref()
                    .expect("KeyViewer requires a validated toggle binding")
                    .to_ascii_uppercase()
                    .replace('+', " ")
            ),
            "type = cycle".to_string(),
            "$emmm_kv_active = 0, 1".to_string(),
            String::new(),
        ]);
    }

    if keyviewer_enabled {
        for (match_index, panel) in panels.iter().enumerate() {
            let result = &panel.match_result;
            for (sentinel_index, sentinel) in result.sentinels.iter().enumerate() {
                lines.push(format!(
                    "[TextureOverride_EMMMv1_{}_{}_S{sentinel_index}]",
                    section_component(&result.object_name),
                    match_index
                ));
                lines.push(format!("hash = {}", sentinel.hash));
                if let Some(match_first_index) = sentinel.match_first_index {
                    lines.push(format!("match_first_index = {match_first_index}"));
                }
                lines.push("match_priority = -100".to_string());
                lines.push(format!("{} = 1", detection_variable(match_index)));
                lines.push(String::new());
            }
        }
    }

    lines.extend([
        "[Present]".to_string(),
        "run = CommandList_EMMMv1_Render".to_string(),
    ]);
    if keyviewer_enabled {
        for index in 0..panels.len() {
            lines.push(format!("post {} = 0", detection_variable(index)));
        }
    }
    lines.push(String::new());

    lines.extend(["[CommandList_EMMMv1_Render]".to_string()]);

    if preset_status_overlay_enabled {
        lines.extend([
            format!("    Resource\\{text_namespace}\\Text = ref ResourceEMMM_Status"),
            format!("    Resource\\{text_namespace}\\TextParams = ref ResourceEMMM_StatusBox"),
            format!("    run = CommandList\\{text_namespace}\\PrintText"),
        ]);
    }

    if keyviewer_enabled && !panels.is_empty() {
        lines.push("if $emmm_kv_active == 1".to_string());
        for (match_index, _) in panels.iter().enumerate() {
            let keyword = if match_index == 0 { "if" } else { "elif" };
            lines.push(format!("    {keyword} {} == 1", detection_variable(match_index)));
            lines.push(format!(
                "        Resource\\{text_namespace}\\Text = ref {}",
                keyviewer_resource(match_index)
            ));
            lines.push(format!(
                "        Resource\\{text_namespace}\\TextParams = ref {}",
                keyviewer_box_resource(match_index)
            ));
            lines.push(format!(
                "        run = CommandList\\{text_namespace}\\PrintText"
            ));
        }
        lines.push("    endif".to_string());
        lines.push("endif".to_string());
    }
    lines.push(String::new());

    if preset_status_overlay_enabled {
        lines.extend([
            "[ResourceEMMM_StatusBox]".to_string(),
            "type = StructuredBuffer".to_string(),
            "array = 1".to_string(),
            format!("data = R32_FLOAT  {}", status_box_data()),
            String::new(),
        ]);
    }

    if keyviewer_enabled {
        for box_index in 0..panels.len() {
            lines.push(format!("[{}]", keyviewer_box_resource(box_index)));
            lines.push("type = StructuredBuffer".to_string());
            lines.push("array = 1".to_string());
            lines.push(format!("data = R32_FLOAT  {}", character_box_data()));
            lines.push(String::new());
        }
    }

    if preset_status_overlay_enabled {
        lines.extend([
            "[ResourceEMMM_Status]".to_string(),
            "type = buffer".to_string(),
            "format = R8_UINT".to_string(),
            format!(
                "filename = {}",
                resource_path(resource_root, "status/runtime_status.txt")?
            ),
            String::new(),
        ]);
    }

    if keyviewer_enabled {
        for (index, _) in panels.iter().enumerate() {
            lines.push(format!("[{}]", keyviewer_resource(index)));
            lines.push("type = buffer".to_string());
            lines.push("format = R8_UINT".to_string());
            lines.push(format!(
                "filename = {}",
                resource_path(
                    resource_root,
                    &format!("keybinds/active/{}", keybind_file_name(index))
                )?
            ));
            lines.push(String::new());
        }
    }

    Ok(lines.join("\n"))
}
