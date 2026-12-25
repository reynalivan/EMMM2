use crate::modules::automation::application::hotkeys::{
    KeyViewerAspectRatio, KeyViewerConfig, KeyViewerOverlayPosition, KeyViewerOverlayTheme,
    KeyViewerRenderMode,
};
use crate::modules::automation::application::keyviewer::models::KeyViewerPanel;
use crate::modules::games::api::domain::models::GameType;
use crate::shared::errors::AppError;

use super::card_shader::{keybind_card_file_name, KEYVIEWER_CARD_SHADER_REL_PATH};
use super::keybind_text::{keybind_page_file_name, MAX_KEYVIEWER_PAGES};

pub fn default_text_api_namespace(game_type: GameType) -> Option<&'static str> {
    match game_type {
        GameType::Gimi => Some("GIMIv8"),
        GameType::Srmi => Some("SRMIv1"),
        GameType::Wwmi => Some("WWMIv1"),
        GameType::Zzmi => Some("ZZMIv1"),
        GameType::Efmi | GameType::Himi => None,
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
        || !trimmed.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
        })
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

fn page_variable(index: usize) -> String {
    format!("$emmm_kv_page_{index:03}")
}

fn keyviewer_resource(index: usize) -> String {
    format!("ResourceEMMM_KeyViewer_{index:03}")
}

fn keyviewer_resource_page(index: usize, page: usize) -> String {
    if page == 0 {
        keyviewer_resource(index)
    } else {
        format!("ResourceEMMM_KeyViewer_{index:03}_P{page}")
    }
}

fn keyviewer_card_resource_page(index: usize, page: usize) -> String {
    if page == 0 {
        format!("ResourceEMMM_KeyViewerCard_{index:03}")
    } else {
        format!("ResourceEMMM_KeyViewerCard_{index:03}_P{page}")
    }
}

fn keyviewer_box_resource(index: usize) -> String {
    format!("ResourceEMMM_KeyViewerBox_{index}")
}

const OVERLAY_STATUS_LEFT: f32 = -0.96;
const OVERLAY_STATUS_RIGHT: f32 = -0.30;
const OVERLAY_STATUS_TOP: f32 = 0.92;
const OVERLAY_STATUS_BOTTOM: f32 = 0.46;
const OVERLAY_PANEL_TOP: f32 = -0.24;
const OVERLAY_PANEL_BOTTOM: f32 = -0.92;
const OVERLAY_H_ANCHOR_LEFT: u8 = 1;
const OVERLAY_H_ANCHOR_RIGHT: u8 = 3;
const OVERLAY_V_ANCHOR_TOP: u8 = 1;
const OVERLAY_V_ANCHOR_BOTTOM: u8 = 3;
const OVERLAY_TEXT_ALIGNMENT_LEFT: u8 = 0;
const OVERLAY_TEXT_ALIGNMENT_RIGHT: u8 = 2;
const OVERLAY_STATUS_SCALE: f32 = 1.00;
const OVERLAY_CHARACTER_SCALE: f32 = 0.92;
/// Bumped when generated overlay output changes so existing overlays are republished.
pub const KEYVIEWER_LAYOUT_REVISION: u8 = 22;
const MAX_SENTINELS_PER_PANEL: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyViewerLayoutOptions {
    pub overlay_position: KeyViewerOverlayPosition,
    pub overlay_scale_pct: u8,
    pub overlay_aspect_ratio: KeyViewerAspectRatio,
    pub overlay_width_pct: u8,
    pub overlay_offset_x_pct: i8,
    pub overlay_offset_y_pct: i8,
    pub overlay_bg_opacity_pct: u8,
    pub overlay_theme: KeyViewerOverlayTheme,
    pub render_mode: KeyViewerRenderMode,
    pub active_guard_enabled: bool,
    pub reset_active_on_present: bool,
    pub ingame_drag_enabled: bool,
}

impl Default for KeyViewerLayoutOptions {
    fn default() -> Self {
        let cfg = KeyViewerConfig::default();
        Self {
            overlay_position: cfg.overlay_position,
            overlay_scale_pct: cfg.overlay_scale_pct,
            overlay_aspect_ratio: cfg.overlay_aspect_ratio,
            overlay_width_pct: cfg.overlay_width_pct,
            overlay_offset_x_pct: cfg.overlay_offset_x_pct,
            overlay_offset_y_pct: cfg.overlay_offset_y_pct,
            overlay_bg_opacity_pct: cfg.overlay_bg_opacity_pct,
            overlay_theme: cfg.overlay_theme,
            render_mode: cfg.render_mode,
            active_guard_enabled: cfg.active_guard_enabled,
            reset_active_on_present: cfg.reset_active_on_present,
            ingame_drag_enabled: cfg.ingame_drag_enabled,
        }
    }
}

fn aspect_ratio_value(aspect_ratio: KeyViewerAspectRatio) -> f32 {
    match aspect_ratio {
        KeyViewerAspectRatio::Standard16x9 => 16.0 / 9.0,
        KeyViewerAspectRatio::Ultrawide21x9 => 21.0 / 9.0,
        KeyViewerAspectRatio::Compact16x10 => 16.0 / 10.0,
    }
}

fn card_anchor_code(position: KeyViewerOverlayPosition) -> u8 {
    match position {
        KeyViewerOverlayPosition::BottomLeft => 0,
        KeyViewerOverlayPosition::TopLeft => 1,
        KeyViewerOverlayPosition::TopRight => 2,
        KeyViewerOverlayPosition::BottomRight => 3,
    }
}

fn push_card_shader_params_lines(
    lines: &mut Vec<String>,
    indent: &str,
    layout: KeyViewerLayoutOptions,
    card_size_px: (u32, u32),
) {
    let (cw, ch) = (card_size_px.0.max(1) as f32, card_size_px.1.max(1) as f32);
    let card_ratio = ch / cw;
    let raw_ndc_w = ((layout.overlay_width_pct.clamp(15, 40) as f32) * 0.02).clamp(0.18, 1.20);
    let offset_x = (layout.overlay_offset_x_pct.clamp(-40, 40) as f32) * 0.01;
    let offset_y = (layout.overlay_offset_y_pct.clamp(-40, 40) as f32) * 0.01;

    lines.extend([
        format!("{indent}x94 = {raw_ndc_w:.4}"),
        format!("{indent}y94 = {card_ratio:.4}"),
        format!("{indent}z94 = {offset_x:.4}"),
        format!("{indent}w94 = {offset_y:.4}"),
        format!("{indent}z95 = {}", card_size_px.0.max(1)),
        format!("{indent}w95 = {}", card_size_px.1.max(1)),
    ]);
}

fn aspect_compensation_factor(aspect_ratio: KeyViewerAspectRatio) -> f32 {
    match aspect_ratio {
        KeyViewerAspectRatio::Standard16x9 => 1.0,
        KeyViewerAspectRatio::Ultrawide21x9 => (16.0 / 9.0) / (21.0 / 9.0),
        KeyViewerAspectRatio::Compact16x10 => (16.0 / 9.0) / (16.0 / 10.0),
    }
}

fn resolve_panel_bounds(layout: KeyViewerLayoutOptions) -> (f32, f32, f32, f32, u8, u8, u8) {
    const PANEL_HEIGHT: f32 = OVERLAY_PANEL_TOP - OVERLAY_PANEL_BOTTOM; // 0.68
    const SAFE_BOUND: f32 = 0.98;
    const BASE_MARGIN_X: f32 = 0.96;
    const BASE_MARGIN_Y: f32 = 0.92;

    let raw_width = (layout.overlay_width_pct.clamp(15, 40) as f32) * 0.02;
    let panel_width =
        (raw_width * aspect_compensation_factor(layout.overlay_aspect_ratio)).clamp(0.18, 1.20);

    let (base_left, base_top, h_anchor, v_anchor, h_align) = match layout.overlay_position {
        KeyViewerOverlayPosition::BottomLeft => (
            -BASE_MARGIN_X,
            -BASE_MARGIN_Y + PANEL_HEIGHT,
            OVERLAY_H_ANCHOR_LEFT,
            OVERLAY_V_ANCHOR_BOTTOM,
            OVERLAY_TEXT_ALIGNMENT_LEFT,
        ),
        KeyViewerOverlayPosition::TopLeft => (
            -BASE_MARGIN_X,
            BASE_MARGIN_Y,
            OVERLAY_H_ANCHOR_LEFT,
            OVERLAY_V_ANCHOR_TOP,
            OVERLAY_TEXT_ALIGNMENT_LEFT,
        ),
        KeyViewerOverlayPosition::TopRight => (
            BASE_MARGIN_X - panel_width,
            BASE_MARGIN_Y,
            OVERLAY_H_ANCHOR_RIGHT,
            OVERLAY_V_ANCHOR_TOP,
            OVERLAY_TEXT_ALIGNMENT_RIGHT,
        ),
        KeyViewerOverlayPosition::BottomRight => (
            BASE_MARGIN_X - panel_width,
            -BASE_MARGIN_Y + PANEL_HEIGHT,
            OVERLAY_H_ANCHOR_RIGHT,
            OVERLAY_V_ANCHOR_BOTTOM,
            OVERLAY_TEXT_ALIGNMENT_RIGHT,
        ),
    };

    let offset_x = (layout.overlay_offset_x_pct.clamp(-40, 40) as f32) * 0.01;
    let offset_y = (layout.overlay_offset_y_pct.clamp(-40, 40) as f32) * 0.01;

    let left = (base_left + offset_x).clamp(-SAFE_BOUND, SAFE_BOUND - panel_width);
    let right = (left + panel_width).clamp(left + 0.01, SAFE_BOUND);
    let bottom = (base_top - PANEL_HEIGHT + offset_y).clamp(-SAFE_BOUND, SAFE_BOUND - PANEL_HEIGHT);
    let top = (bottom + PANEL_HEIGHT).clamp(bottom + 0.01, SAFE_BOUND);

    (left, top, right, bottom, h_anchor, v_anchor, h_align)
}

struct TextBoxGeometry {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    h_anchor: u8,
    v_anchor: u8,
    h_align: u8,
    scale: f32,
    bg_opacity_pct: u8,
    theme: KeyViewerOverlayTheme,
}

fn format_theme_rgba(theme: KeyViewerOverlayTheme, bg_opacity_pct: u8) -> (String, String) {
    let alpha = (bg_opacity_pct.clamp(35, 98) as f32) / 100.0;
    match theme {
        KeyViewerOverlayTheme::DarkGlass => ("1 1 1 1".to_string(), format!("0 0 0 {alpha:.2}")),
        KeyViewerOverlayTheme::LightGlass => (
            "0.08 0.09 0.12 1.00".to_string(),
            format!("0.95 0.96 0.98 {alpha:.2}"),
        ),
        KeyViewerOverlayTheme::AmberContrast => (
            "1.00 0.85 0.46 1.00".to_string(),
            format!("0.07 0.07 0.09 {alpha:.2}"),
        ),
    }
}

fn text_box_data_aligned(geom: TextBoxGeometry) -> String {
    let TextBoxGeometry {
        left,
        top,
        right,
        bottom,
        h_anchor,
        v_anchor,
        h_align,
        scale,
        bg_opacity_pct,
        theme,
    } = geom;
    let (fg_rgba, bg_rgba) = format_theme_rgba(theme, bg_opacity_pct);
    // Matches GIMI-Package TextParameters: rect(4), colour(4), bg(4), border(2), h_anchor, v_anchor, h_align, font_scale.
    format!(
        "{left:.2} {top:.2} {right:.2} {bottom:.2}  {fg_rgba}  {bg_rgba}  0.02 0.02  {h_anchor} {v_anchor}  {h_align}  {scale:.2}"
    )
}

const OVERLAY_STATUS_TOP_LEFT_BOX: (f32, f32, f32, f32, u8, u8, u8) = (
    OVERLAY_STATUS_LEFT,
    OVERLAY_STATUS_TOP,
    OVERLAY_STATUS_RIGHT,
    OVERLAY_STATUS_BOTTOM,
    OVERLAY_H_ANCHOR_LEFT,
    OVERLAY_V_ANCHOR_TOP,
    OVERLAY_TEXT_ALIGNMENT_LEFT,
);
const OVERLAY_STATUS_TOP_RIGHT_BOX: (f32, f32, f32, f32, u8, u8, u8) = (
    0.30,
    OVERLAY_STATUS_TOP,
    0.96,
    OVERLAY_STATUS_BOTTOM,
    OVERLAY_H_ANCHOR_RIGHT,
    OVERLAY_V_ANCHOR_TOP,
    OVERLAY_TEXT_ALIGNMENT_RIGHT,
);
const OVERLAY_STATUS_BOTTOM_LEFT_BOX: (f32, f32, f32, f32, u8, u8, u8) = (
    OVERLAY_STATUS_LEFT,
    -0.24,
    OVERLAY_STATUS_RIGHT,
    -0.70,
    OVERLAY_H_ANCHOR_LEFT,
    OVERLAY_V_ANCHOR_BOTTOM,
    OVERLAY_TEXT_ALIGNMENT_LEFT,
);
const OVERLAY_STATUS_BOTTOM_RIGHT_BOX: (f32, f32, f32, f32, u8, u8, u8) = (
    0.30,
    -0.24,
    0.96,
    -0.70,
    OVERLAY_H_ANCHOR_RIGHT,
    OVERLAY_V_ANCHOR_BOTTOM,
    OVERLAY_TEXT_ALIGNMENT_RIGHT,
);

fn rects_overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    let (a_left, a_top, a_right, a_bottom) = a;
    let (b_left, b_top, b_right, b_bottom) = b;
    a_left < b_right && a_right > b_left && a_bottom < b_top && a_top > b_bottom
}

fn status_box_data_for(layout: KeyViewerLayoutOptions) -> String {
    let (panel_left, panel_top, panel_right, panel_bottom, _, _, _) = resolve_panel_bounds(layout);
    let panel_rect = (panel_left, panel_top, panel_right, panel_bottom);
    let candidates = [
        OVERLAY_STATUS_TOP_LEFT_BOX,
        OVERLAY_STATUS_TOP_RIGHT_BOX,
        OVERLAY_STATUS_BOTTOM_LEFT_BOX,
        OVERLAY_STATUS_BOTTOM_RIGHT_BOX,
    ];
    let (left, top, right, bottom, h_anchor, v_anchor, h_align) = candidates
        .into_iter()
        .find(|&(c_left, c_top, c_right, c_bottom, _, _, _)| {
            !rects_overlap((c_left, c_top, c_right, c_bottom), panel_rect)
        })
        .unwrap_or(OVERLAY_STATUS_TOP_RIGHT_BOX);
    text_box_data_aligned(TextBoxGeometry {
        left,
        top,
        right,
        bottom,
        h_anchor,
        v_anchor,
        h_align,
        scale: OVERLAY_STATUS_SCALE,
        bg_opacity_pct: layout.overlay_bg_opacity_pct,
        theme: layout.overlay_theme,
    })
}

/// Keep every character panel anchored to the configured normalized viewport box.
/// Character match order must not affect where the active panel is rendered.
fn character_box_data_for(layout: KeyViewerLayoutOptions) -> String {
    let (left, top, right, bottom, h_anchor, v_anchor, h_align) = resolve_panel_bounds(layout);
    let clamped_pct = layout.overlay_scale_pct.clamp(75, 140);
    let scale = if clamped_pct == 92 {
        OVERLAY_CHARACTER_SCALE
    } else {
        (clamped_pct as f32) / 100.0
    };
    text_box_data_aligned(TextBoxGeometry {
        left,
        top,
        right,
        bottom,
        h_anchor,
        v_anchor,
        h_align,
        scale,
        bg_opacity_pct: layout.overlay_bg_opacity_pct,
        theme: layout.overlay_theme,
    })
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
    generate_keyviewer_ini_for_namespace_with_layout(
        panels,
        toggle_key,
        game_type,
        text_namespace_override,
        resource_root,
        keyviewer_enabled,
        preset_status_overlay_enabled,
        KeyViewerLayoutOptions::default(),
    )
}

/// Generate an entrypoint with explicit viewport position and text scale.
#[allow(clippy::too_many_arguments)]
pub fn generate_keyviewer_ini_for_namespace_with_layout(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    game_type: GameType,
    text_namespace_override: Option<&str>,
    resource_root: &str,
    keyviewer_enabled: bool,
    preset_status_overlay_enabled: bool,
    layout: KeyViewerLayoutOptions,
) -> Result<String, AppError> {
    let single_pages = vec![1usize; panels.len()];
    generate_keyviewer_ini_for_namespace_with_layout_and_pages(
        panels,
        toggle_key,
        game_type,
        text_namespace_override,
        resource_root,
        keyviewer_enabled,
        preset_status_overlay_enabled,
        layout,
        &single_pages,
    )
}

/// Generate an entrypoint with explicit viewport layout and per-panel page counts (`1..=8`).
#[allow(clippy::too_many_arguments)]
pub fn generate_keyviewer_ini_for_namespace_with_layout_and_pages(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    game_type: GameType,
    text_namespace_override: Option<&str>,
    resource_root: &str,
    keyviewer_enabled: bool,
    preset_status_overlay_enabled: bool,
    layout: KeyViewerLayoutOptions,
    page_counts: &[usize],
) -> Result<String, AppError> {
    generate_keyviewer_ini_for_namespace_with_layout_pages_and_keys(
        panels,
        toggle_key,
        "VK_PRIOR",
        "VK_NEXT",
        game_type,
        text_namespace_override,
        resource_root,
        keyviewer_enabled,
        preset_status_overlay_enabled,
        layout,
        page_counts,
    )
}

/// Generate an entrypoint with explicit viewport layout, page counts (`1..=8`), and page-flip keys.
#[allow(clippy::too_many_arguments)]
pub fn generate_keyviewer_ini_for_namespace_with_layout_pages_and_keys(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    page_prev_key: &str,
    page_next_key: &str,
    game_type: GameType,
    text_namespace_override: Option<&str>,
    resource_root: &str,
    keyviewer_enabled: bool,
    preset_status_overlay_enabled: bool,
    layout: KeyViewerLayoutOptions,
    page_counts: &[usize],
) -> Result<String, AppError> {
    generate_keyviewer_ini_for_namespace_with_layout_pages_keys_and_cards(
        panels,
        toggle_key,
        page_prev_key,
        page_next_key,
        game_type,
        text_namespace_override,
        resource_root,
        keyviewer_enabled,
        preset_status_overlay_enabled,
        layout,
        page_counts,
        &[],
    )
}

/// Generate an entrypoint supporting both `TextOnly` and `CardImage` render modes.
#[allow(clippy::too_many_arguments)]
pub fn generate_keyviewer_ini_for_namespace_with_layout_pages_keys_and_cards(
    panels: &[KeyViewerPanel],
    toggle_key: &str,
    page_prev_key: &str,
    page_next_key: &str,
    game_type: GameType,
    text_namespace_override: Option<&str>,
    resource_root: &str,
    keyviewer_enabled: bool,
    preset_status_overlay_enabled: bool,
    layout: KeyViewerLayoutOptions,
    page_counts: &[usize],
    card_sizes: &[Vec<(u32, u32)>],
) -> Result<String, AppError> {
    let is_card_mode = keyviewer_enabled && layout.render_mode == KeyViewerRenderMode::CardImage;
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
    let (validated_prev_key, validated_next_key) = if keyviewer_enabled {
        (
            Some(
                crate::modules::automation::application::hotkeys::validate_3dmigoto_binding(
                    page_prev_key,
                )?,
            ),
            Some(
                crate::modules::automation::application::hotkeys::validate_3dmigoto_binding(
                    page_next_key,
                )?,
            ),
        )
    } else {
        (None, None)
    };
    if keyviewer_enabled {
        for sentinel in panels
            .iter()
            .flat_map(|panel| panel.match_result.sentinels.iter())
        {
            validate_sentinel(&sentinel.hash)?;
        }
    }

    let normalized_pages: Vec<usize> = (0..panels.len())
        .map(|index| {
            page_counts
                .get(index)
                .copied()
                .unwrap_or(1)
                .clamp(1, MAX_KEYVIEWER_PAGES)
        })
        .collect();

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
        lines.push("global $emmm_kv_frame_panel = -1".to_string());
        lines.push("global $emmm_kv_grace = 0".to_string());
        lines.push("global $emmm_kv_last = -1".to_string());
        if layout.ingame_drag_enabled {
            lines.push("global persist $emmm_gui_mx = 0.0".to_string());
            lines.push("global persist $emmm_gui_my = 0.0".to_string());
            lines.push("global $emmm_gui_ww = 1".to_string());
            lines.push("global $emmm_gui_wh = 1".to_string());
            lines.push("global $emmm_gui_cpx = 0.0".to_string());
            lines.push("global $emmm_gui_cpy = 0.0".to_string());
        }
        for (index, &panel_pages) in normalized_pages.iter().enumerate() {
            if panel_pages > 1 {
                lines.push(format!("global {} = 0", page_variable(index)));
            }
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
                    .ok_or_else(|| AppError::Validation(
                        "KeyViewer requires a validated toggle binding".to_string()
                    ))?
                    .to_ascii_uppercase()
                    .replace('+', " ")
            ),
            "type = cycle".to_string(),
            "$emmm_kv_active = 0, 1".to_string(),
            String::new(),
        ]);
        for (index, &panel_pages) in normalized_pages.iter().enumerate() {
            if panel_pages <= 1 {
                continue;
            }
            let page_values = (0..panel_pages)
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let next_binding = validated_next_key
                .as_deref()
                .unwrap_or("VK_NEXT")
                .to_ascii_uppercase()
                .replace('+', " ");
            let prev_binding = validated_prev_key
                .as_deref()
                .unwrap_or("VK_PRIOR")
                .to_ascii_uppercase()
                .replace('+', " ");
            lines.extend([
                format!("[KeyEMMMv1_Page_{index:03}]"),
                format!("key = {next_binding}"),
                format!("back = {prev_binding}"),
                format!("condition = $emmm_kv_active == 1 && $emmm_kv_last == {index}"),
                "type = cycle".to_string(),
                format!("{} = {page_values}", page_variable(index)),
                String::new(),
            ]);
        }
    }

    if keyviewer_enabled {
        for (match_index, panel) in panels.iter().enumerate() {
            let result = &panel.match_result;
            for (sentinel_index, sentinel) in result
                .sentinels
                .iter()
                .take(MAX_SENTINELS_PER_PANEL)
                .enumerate()
            {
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
                lines.push(format!("$emmm_kv_frame_panel = {match_index}"));
                lines.push(String::new());
            }
        }
    }

    lines.push("[Present]".to_string());
    if keyviewer_enabled && layout.active_guard_enabled && !preset_status_overlay_enabled {
        lines.push(
            "if $emmm_kv_active == 1 && ($emmm_kv_frame_panel >= 0 || $emmm_kv_grace > 0)"
                .to_string(),
        );
        if layout.ingame_drag_enabled {
            lines.push("  run = CommandList_EMMMv1_CursorDims".to_string());
        }
        lines.push("  run = CommandList_EMMMv1_Render".to_string());
        lines.push("endif".to_string());
    } else {
        if keyviewer_enabled && layout.ingame_drag_enabled {
            lines.push("run = CommandList_EMMMv1_CursorDims".to_string());
        }
        lines.push("run = CommandList_EMMMv1_Render".to_string());
    }
    if keyviewer_enabled {
        lines.push("post $emmm_kv_frame_panel = -1".to_string());
        if layout.reset_active_on_present {
            lines.push("post $emmm_kv_active = 0".to_string());
        }
    }
    lines.push(String::new());

    if keyviewer_enabled && layout.ingame_drag_enabled {
        lines.extend([
            "[CommandList_EMMMv1_CursorDims]".to_string(),
            "if window_width != 0".to_string(),
            "  $emmm_gui_ww = window_width".to_string(),
            "  $emmm_gui_wh = window_height".to_string(),
            "elif rt_width != 0".to_string(),
            "  $emmm_gui_ww = rt_width".to_string(),
            "  $emmm_gui_wh = rt_height".to_string(),
            "else".to_string(),
            "  $emmm_gui_ww = res_width".to_string(),
            "  $emmm_gui_wh = res_height".to_string(),
            "endif".to_string(),
            "if cursor_x != 0 && cursor_y != 0".to_string(),
            "  $emmm_gui_cpx = cursor_x".to_string(),
            "  $emmm_gui_cpy = cursor_y".to_string(),
            "elif $emmm_gui_ww > 0 && $emmm_gui_wh > 0".to_string(),
            "  $emmm_gui_cpx = cursor_screen_x / $emmm_gui_ww".to_string(),
            "  $emmm_gui_cpy = cursor_screen_y / $emmm_gui_wh".to_string(),
            "endif".to_string(),
            String::new(),
        ]);
    }

    lines.extend(["[CommandList_EMMMv1_Render]".to_string()]);

    if preset_status_overlay_enabled {
        lines.extend([
            format!("    Resource\\{text_namespace}\\Text = ref ResourceEMMM_Status"),
            format!("    Resource\\{text_namespace}\\TextParams = ref ResourceEMMM_StatusBox"),
            format!("    run = CommandList\\{text_namespace}\\PrintText"),
        ]);
    }

    if keyviewer_enabled && !panels.is_empty() {
        lines.extend([
            "if $emmm_kv_active == 1".to_string(),
            "    local $emmm_kv_show = $emmm_kv_frame_panel".to_string(),
            "    if $emmm_kv_show >= 0".to_string(),
            "        $emmm_kv_last = $emmm_kv_show".to_string(),
            "        $emmm_kv_grace = 8".to_string(),
            "    elif $emmm_kv_grace > 0".to_string(),
            "        $emmm_kv_grace = $emmm_kv_grace - 1".to_string(),
            "        $emmm_kv_show = $emmm_kv_last".to_string(),
            "    endif".to_string(),
            "    if $emmm_kv_show >= 0".to_string(),
        ]);
        if is_card_mode {
            let static_aspect = aspect_ratio_value(layout.overlay_aspect_ratio);
            let anchor_code = card_anchor_code(layout.overlay_position);
            lines.extend([
                "        local $emmm_bak_x94 = x94".to_string(),
                "        local $emmm_bak_y94 = y94".to_string(),
                "        local $emmm_bak_z94 = z94".to_string(),
                "        local $emmm_bak_w94 = w94".to_string(),
                "        local $emmm_bak_x95 = x95".to_string(),
                "        local $emmm_bak_y95 = y95".to_string(),
                "        local $emmm_bak_z95 = z95".to_string(),
                "        local $emmm_bak_w95 = w95".to_string(),
                format!("        x95 = {anchor_code}"),
                "        if res_height > 0 && res_width > 0".to_string(),
                "            y95 = res_width / res_height".to_string(),
                "        else".to_string(),
                format!("            y95 = {static_aspect:.4}"),
                "        endif".to_string(),
            ]);
        }
        for (match_index, _) in panels.iter().enumerate() {
            let keyword = if match_index == 0 { "if" } else { "elif" };
            lines.push(format!("        {keyword} $emmm_kv_show == {match_index}"));
            let panel_pages = normalized_pages[match_index];
            if is_card_mode {
                let default_size = (692u32, 420u32);
                if panel_pages <= 1 {
                    let size = card_sizes
                        .get(match_index)
                        .and_then(|p| p.first())
                        .copied()
                        .unwrap_or(default_size);
                    push_card_shader_params_lines(&mut lines, "            ", layout, size);
                    lines.push(format!(
                        "            ps-t100 = ref {}",
                        keyviewer_card_resource_page(match_index, 0)
                    ));
                } else {
                    for page_index in 0..panel_pages {
                        let page_kw = if page_index == 0 { "if" } else { "elif" };
                        let size = card_sizes
                            .get(match_index)
                            .and_then(|p| p.get(page_index))
                            .copied()
                            .unwrap_or(default_size);
                        lines.push(format!(
                            "            {page_kw} {} == {page_index}",
                            page_variable(match_index)
                        ));
                        push_card_shader_params_lines(&mut lines, "                ", layout, size);
                        lines.push(format!(
                            "                ps-t100 = ref {}",
                            keyviewer_card_resource_page(match_index, page_index)
                        ));
                    }
                    lines.push("            endif".to_string());
                }
                lines.push("            run = CustomShaderEMMM_Card".to_string());
            } else {
                if panel_pages <= 1 {
                    lines.push(format!(
                        "            Resource\\{text_namespace}\\Text = ref {}",
                        keyviewer_resource(match_index)
                    ));
                } else {
                    for page_index in 0..panel_pages {
                        let page_kw = if page_index == 0 { "if" } else { "elif" };
                        lines.push(format!(
                            "            {page_kw} {} == {page_index}",
                            page_variable(match_index)
                        ));
                        lines.push(format!(
                            "                Resource\\{text_namespace}\\Text = ref {}",
                            keyviewer_resource_page(match_index, page_index)
                        ));
                    }
                    lines.push("            endif".to_string());
                }
                lines.push(format!(
                    "            Resource\\{text_namespace}\\TextParams = ref {}",
                    keyviewer_box_resource(match_index)
                ));
                lines.push(format!(
                    "            run = CommandList\\{text_namespace}\\PrintText"
                ));
            }
        }
        lines.push("        endif".to_string());
        if is_card_mode {
            lines.extend([
                "        x94 = $emmm_bak_x94".to_string(),
                "        y94 = $emmm_bak_y94".to_string(),
                "        z94 = $emmm_bak_z94".to_string(),
                "        w94 = $emmm_bak_w94".to_string(),
                "        x95 = $emmm_bak_x95".to_string(),
                "        y95 = $emmm_bak_y95".to_string(),
                "        z95 = $emmm_bak_z95".to_string(),
                "        w95 = $emmm_bak_w95".to_string(),
            ]);
        }
        lines.push("    endif".to_string());
        lines.push("endif".to_string());
    }
    lines.push(String::new());

    if is_card_mode {
        let shader_path = resource_path(resource_root, KEYVIEWER_CARD_SHADER_REL_PATH)?;
        lines.extend([
            "[CustomShaderEMMM_Card]".to_string(),
            format!("vs = {shader_path}"),
            format!("ps = {shader_path}"),
            "depth_enable = false".to_string(),
            "depth_clip_enable = false".to_string(),
            "cull = none".to_string(),
            "blend = add src_alpha inv_src_alpha".to_string(),
            "topology = triangle_strip".to_string(),
            "o0 = set_viewport no_view_cache bb".to_string(),
            "draw = 4, 0".to_string(),
            "post ps-t100 = null".to_string(),
            String::new(),
        ]);
    }

    if preset_status_overlay_enabled {
        lines.extend([
            "[ResourceEMMM_StatusBox]".to_string(),
            "type = StructuredBuffer".to_string(),
            "array = 1".to_string(),
            format!("data = R32_FLOAT  {}", status_box_data_for(layout)),
            String::new(),
        ]);
    }

    if keyviewer_enabled && !is_card_mode {
        for box_index in 0..panels.len() {
            lines.push(format!("[{}]", keyviewer_box_resource(box_index)));
            lines.push("type = StructuredBuffer".to_string());
            lines.push("array = 1".to_string());
            lines.push(format!(
                "data = R32_FLOAT  {}",
                character_box_data_for(layout)
            ));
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
        for (index, &panel_pages) in normalized_pages.iter().enumerate() {
            for page_index in 0..panel_pages {
                if is_card_mode {
                    lines.push(format!(
                        "[{}]",
                        keyviewer_card_resource_page(index, page_index)
                    ));
                    lines.push(format!(
                        "filename = {}",
                        resource_path(
                            resource_root,
                            &format!(
                                "keybinds/active/{}",
                                keybind_card_file_name(index, page_index)
                            )
                        )?
                    ));
                } else {
                    lines.push(format!("[{}]", keyviewer_resource_page(index, page_index)));
                    lines.push("type = buffer".to_string());
                    lines.push("format = R8_UINT".to_string());
                    lines.push(format!(
                        "filename = {}",
                        resource_path(
                            resource_root,
                            &format!(
                                "keybinds/active/{}",
                                keybind_page_file_name(index, page_index)
                            )
                        )?
                    ));
                }
                lines.push(String::new());
            }
        }
    }

    Ok(lines.join("\n"))
}
