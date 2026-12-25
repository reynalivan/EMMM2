//! Pure-Rust offscreen card renderer for KeyViewer `card_image` mode.
//!
//! Renders rounded glass cards, raised 3D-style keycaps, role indicators, and full Unicode
//! text (including CJK/Korean) to RGBA8 images encoded as uncompressed `.dds` for 3DMigoto
//! DirectX 11 display and PNG base64 data URLs for Settings preview.

use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use image::{ImageFormat as ImgFormat, RgbaImage};
use image_dds::{ImageFormat, Mipmaps, Quality, SurfaceRgba8};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::modules::automation::application::hotkeys::KeyViewerOverlayTheme;
use crate::modules::library::api::ini::cycles::KeyControlRole;
use crate::shared::errors::AppError;

use super::keybind_text::{KeyViewerCardItem, KeyViewerCardPage};

struct CardPalette {
    bg: Color,
    border: Color,
    divider: Color,
    title: Color,
    text: Color,
    muted: Color,
    key_bg: Color,
    key_border: Color,
    key_shadow: Color,
    key_text: Color,
    mod_bg: Color,
    mod_border: Color,
    mod_text: Color,
    lock_bg: Color,
    lock_text: Color,
    reset_text: Color,
    conflict_text: Color,
    conflict_bg: Color,
}

fn palette_for(theme: KeyViewerOverlayTheme, bg_opacity_pct: u8) -> CardPalette {
    let alpha = ((bg_opacity_pct.clamp(35, 98) as f32) * 2.55).round() as u8;
    let c = Color::from_rgba8;
    match theme {
        KeyViewerOverlayTheme::DarkGlass => CardPalette {
            bg: c(14, 17, 24, alpha),
            border: c(255, 255, 255, 42),
            divider: c(255, 255, 255, 28),
            title: c(248, 250, 252, 255),
            text: c(226, 232, 240, 255),
            muted: c(148, 163, 184, 255),
            key_bg: c(35, 41, 56, 255),
            key_border: c(100, 116, 139, 190),
            key_shadow: c(10, 12, 18, 255),
            key_text: c(248, 250, 252, 255),
            mod_bg: c(30, 58, 110, 235),
            mod_border: c(96, 165, 250, 210),
            mod_text: c(191, 219, 254, 255),
            lock_bg: c(120, 74, 12, 190),
            lock_text: c(253, 224, 71, 255),
            reset_text: c(103, 232, 249, 255),
            conflict_text: c(254, 202, 202, 255),
            conflict_bg: c(153, 27, 27, 215),
        },
        KeyViewerOverlayTheme::LightGlass => CardPalette {
            bg: c(245, 247, 252, alpha),
            border: c(15, 23, 42, 38),
            divider: c(15, 23, 42, 26),
            title: c(15, 23, 42, 255),
            text: c(30, 41, 59, 255),
            muted: c(100, 116, 139, 255),
            key_bg: c(255, 255, 255, 255),
            key_border: c(148, 163, 184, 220),
            key_shadow: c(148, 163, 184, 200),
            key_text: c(15, 23, 42, 255),
            mod_bg: c(219, 234, 254, 255),
            mod_border: c(59, 130, 246, 190),
            mod_text: c(29, 78, 216, 255),
            lock_bg: c(254, 243, 199, 255),
            lock_text: c(146, 64, 14, 255),
            reset_text: c(14, 116, 144, 255),
            conflict_text: c(153, 27, 27, 255),
            conflict_bg: c(254, 226, 226, 255),
        },
        KeyViewerOverlayTheme::AmberContrast => CardPalette {
            bg: c(16, 14, 18, alpha),
            border: c(245, 185, 66, 130),
            divider: c(245, 185, 66, 64),
            title: c(253, 224, 122, 255),
            text: c(254, 240, 199, 255),
            muted: c(217, 179, 98, 215),
            key_bg: c(44, 34, 18, 255),
            key_border: c(245, 185, 66, 215),
            key_shadow: c(10, 8, 6, 255),
            key_text: c(255, 244, 204, 255),
            mod_bg: c(78, 52, 12, 255),
            mod_border: c(251, 191, 36, 240),
            mod_text: c(254, 240, 138, 255),
            lock_bg: c(120, 62, 12, 230),
            lock_text: c(253, 224, 71, 255),
            reset_text: c(125, 211, 252, 255),
            conflict_text: c(254, 202, 202, 255),
            conflict_bg: c(153, 27, 27, 225),
        },
    }
}

struct CardFontStack {
    regular: FontArc,
    bold: FontArc,
    fallbacks: Vec<FontArc>,
}

fn try_load_font(path: &str) -> Option<FontArc> {
    let p = Path::new(path);
    if !p.is_file() {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    FontArc::try_from_vec(bytes).ok()
}

fn load_font_stack() -> Option<&'static CardFontStack> {
    static STACK: OnceLock<Option<CardFontStack>> = OnceLock::new();
    STACK
        .get_or_init(|| {
            let regular = [
                r"C:\Windows\Fonts\segoeui.ttf",
                r"C:\Windows\Fonts\arial.ttf",
                r"C:\Windows\Fonts\consola.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ]
            .into_iter()
            .find_map(try_load_font)?;
            let bold = [
                r"C:\Windows\Fonts\segoeuib.ttf",
                r"C:\Windows\Fonts\arialbd.ttf",
                r"C:\Windows\Fonts\consolab.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            ]
            .into_iter()
            .find_map(try_load_font)
            .unwrap_or_else(|| regular.clone());
            let fallbacks = [
                r"C:\Windows\Fonts\malgun.ttf",
                r"C:\Windows\Fonts\msyh.ttc",
                r"C:\Windows\Fonts\meiryo.ttc",
                r"C:\Windows\Fonts\msgothic.ttc",
                r"C:\Windows\Fonts\seguisym.ttf",
            ]
            .into_iter()
            .filter_map(try_load_font)
            .collect();
            Some(CardFontStack {
                regular,
                bold,
                fallbacks,
            })
        })
        .as_ref()
}

fn resolve_font_for_char<'a>(
    primary: &'a FontArc,
    fallbacks: &'a [FontArc],
    ch: char,
) -> &'a FontArc {
    if primary.glyph_id(ch).0 != 0 {
        return primary;
    }
    fallbacks
        .iter()
        .find(|f| f.glyph_id(ch).0 != 0)
        .unwrap_or(primary)
}

const CARD_RENDER_DPI: f32 = 1.5;
const CARD_CACHE_MAX_BYTES: usize = 24 * 1024 * 1024;

type TextAdvanceCache = HashMap<(usize, u32, char), (usize, f32)>;

fn measure_text_cached(
    cache: &mut TextAdvanceCache,
    primary: &FontArc,
    fallbacks: &[FontArc],
    text: &str,
    px_size: f32,
) -> f32 {
    let scale = PxScale::from(px_size);
    let primary_key = primary as *const FontArc as usize;
    let size_key = px_size.to_bits();
    text.chars()
        .map(|ch| {
            if let Some(&(_, adv)) = cache.get(&(primary_key, size_key, ch)) {
                return adv;
            }
            let font = resolve_font_for_char(primary, fallbacks, ch);
            let font_idx = if std::ptr::eq(font, primary) {
                0
            } else {
                fallbacks
                    .iter()
                    .position(|f| std::ptr::eq(f, font))
                    .map_or(0, |i| i + 1)
            };
            let adv = font.as_scaled(scale).h_advance(font.glyph_id(ch));
            cache.insert((primary_key, size_key, ch), (font_idx, adv));
            adv
        })
        .sum()
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    pixmap: &mut Pixmap,
    adv_cache: &mut TextAdvanceCache,
    primary: &FontArc,
    fallbacks: &[FontArc],
    text: &str,
    x: f32,
    baseline_y: f32,
    px_size: f32,
    color: Color,
    max_width: f32,
) {
    let scale = PxScale::from(px_size);
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();
    let fg_r = color.red();
    let fg_g = color.green();
    let fg_b = color.blue();
    let fg_a = color.alpha();

    let ellipsis = '…';
    let ellipsis_w = if max_width > 0.0 {
        let mut s = String::with_capacity(4);
        s.push(ellipsis);
        let w = measure_text_cached(adv_cache, primary, fallbacks, &s, px_size);
        if w > 0.0 {
            w
        } else {
            measure_text_cached(adv_cache, primary, fallbacks, "...", px_size)
        }
    } else {
        0.0
    };
    let total_w = if max_width > 0.0 {
        measure_text_cached(adv_cache, primary, fallbacks, text, px_size)
    } else {
        0.0
    };
    let needs_ellipsis = max_width > 0.0 && total_w > max_width;
    let effective_limit = if needs_ellipsis {
        x + (max_width - ellipsis_w).max(0.0)
    } else {
        x + max_width
    };

    let mut draw_glyph = |ch: char, cursor_x: &mut f32| -> f32 {
        let font = resolve_font_for_char(primary, fallbacks, ch);
        let scaled = font.as_scaled(scale);
        let gid = font.glyph_id(ch);
        let advance = scaled.h_advance(gid);
        let glyph = gid.with_scale_and_position(scale, point(*cursor_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px < 0 || py < 0 || px >= pw || py >= ph {
                    return;
                }
                let src_a = fg_a * cov;
                if src_a <= 0.001 {
                    return;
                }
                let idx = ((py * pw + px) * 4) as usize;
                let dst_r = data[idx] as f32 / 255.0;
                let dst_g = data[idx + 1] as f32 / 255.0;
                let dst_b = data[idx + 2] as f32 / 255.0;
                let dst_a = data[idx + 3] as f32 / 255.0;
                let inv = 1.0 - src_a;
                // Premultiplied Porter-Duff source-over
                let out_r = fg_r * src_a + dst_r * inv;
                let out_g = fg_g * src_a + dst_g * inv;
                let out_b = fg_b * src_a + dst_b * inv;
                let out_a = src_a + dst_a * inv;
                data[idx] = (out_r.clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 1] = (out_g.clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 2] = (out_b.clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
            });
        }
        *cursor_x += advance;
        advance
    };

    let mut cursor_x = x;
    let mut truncated = false;
    for ch in text.chars() {
        let font = resolve_font_for_char(primary, fallbacks, ch);
        let advance = font.as_scaled(scale).h_advance(font.glyph_id(ch));
        if max_width > 0.0 && cursor_x + advance > effective_limit {
            truncated = needs_ellipsis;
            break;
        }
        draw_glyph(ch, &mut cursor_x);
    }
    if truncated {
        if resolve_font_for_char(primary, fallbacks, ellipsis)
            .glyph_id(ellipsis)
            .0
            != 0
        {
            draw_glyph(ellipsis, &mut cursor_x);
        } else {
            for dot in "...".chars() {
                draw_glyph(dot, &mut cursor_x);
            }
        }
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let radius = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + radius, y);
    pb.line_to(x + w - radius, y);
    pb.quad_to(x + w, y, x + w, y + radius);
    pb.line_to(x + w, y + h - radius);
    pb.quad_to(x + w, y + h, x + w - radius, y + h);
    pb.line_to(x + radius, y + h);
    pb.quad_to(x, y + h, x, y + h - radius);
    pb.line_to(x, y + radius);
    pb.quad_to(x, y, x + radius, y);
    pb.close();
    pb.finish()
}

fn fill_rounded_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    color: Color,
) {
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Default::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn is_modifier_token(token: &str) -> bool {
    matches!(
        token.to_ascii_uppercase().as_str(),
        "CTRL" | "LCTRL" | "RCTRL" | "ALT" | "LALT" | "RALT" | "SHIFT" | "LSHIFT" | "RSHIFT"
    )
}

fn fill_triangle(pixmap: &mut Pixmap, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(b.0, b.1);
    pb.line_to(c.0, c.1);
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

enum KeyIconKind {
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    MouseLeft,
    MouseRight,
    MouseMiddle,
    MouseSide1,
    MouseSide2,
}

fn classify_key_icon(token: &str) -> Option<KeyIconKind> {
    match token.to_ascii_uppercase().as_str() {
        "UP" => Some(KeyIconKind::ArrowUp),
        "DOWN" => Some(KeyIconKind::ArrowDown),
        "LEFT" => Some(KeyIconKind::ArrowLeft),
        "RIGHT" => Some(KeyIconKind::ArrowRight),
        "D-UP" => Some(KeyIconKind::DpadUp),
        "D-DOWN" => Some(KeyIconKind::DpadDown),
        "D-LEFT" => Some(KeyIconKind::DpadLeft),
        "D-RIGHT" => Some(KeyIconKind::DpadRight),
        "LMB" => Some(KeyIconKind::MouseLeft),
        "RMB" => Some(KeyIconKind::MouseRight),
        "MMB" => Some(KeyIconKind::MouseMiddle),
        "X1" | "M4" => Some(KeyIconKind::MouseSide1),
        "X2" | "M5" => Some(KeyIconKind::MouseSide2),
        _ => None,
    }
}

fn is_shoulder_or_trigger(token: &str) -> bool {
    matches!(
        token.to_ascii_uppercase().as_str(),
        "LB" | "RB" | "LT" | "RT"
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_key_icon(
    pixmap: &mut Pixmap,
    kind: &KeyIconKind,
    cx: f32,
    cy: f32,
    key_h: f32,
    fg: Color,
    muted: Color,
    accent: Color,
) {
    let r = (key_h * 0.24).max(3.5);
    match kind {
        KeyIconKind::ArrowUp => {
            fill_triangle(
                pixmap,
                (cx, cy - r),
                (cx - r, cy + r * 0.7),
                (cx + r, cy + r * 0.7),
                fg,
            );
        }
        KeyIconKind::ArrowDown => {
            fill_triangle(
                pixmap,
                (cx, cy + r),
                (cx - r, cy - r * 0.7),
                (cx + r, cy - r * 0.7),
                fg,
            );
        }
        KeyIconKind::ArrowLeft => {
            fill_triangle(
                pixmap,
                (cx - r, cy),
                (cx + r * 0.7, cy - r),
                (cx + r * 0.7, cy + r),
                fg,
            );
        }
        KeyIconKind::ArrowRight => {
            fill_triangle(
                pixmap,
                (cx + r, cy),
                (cx - r * 0.7, cy - r),
                (cx - r * 0.7, cy + r),
                fg,
            );
        }
        KeyIconKind::DpadUp
        | KeyIconKind::DpadDown
        | KeyIconKind::DpadLeft
        | KeyIconKind::DpadRight => {
            let arm = (key_h * 0.28).max(4.5);
            let thick = (arm * 0.56).max(2.6);
            fill_rounded_rect(
                pixmap,
                cx - thick * 0.5,
                cy - arm,
                thick,
                arm * 2.0,
                1.0,
                muted,
            );
            fill_rounded_rect(
                pixmap,
                cx - arm,
                cy - thick * 0.5,
                arm * 2.0,
                thick,
                1.0,
                muted,
            );
            match kind {
                KeyIconKind::DpadUp => {
                    fill_rounded_rect(pixmap, cx - thick * 0.5, cy - arm, thick, arm, 1.0, accent);
                }
                KeyIconKind::DpadDown => {
                    fill_rounded_rect(pixmap, cx - thick * 0.5, cy, thick, arm, 1.0, accent);
                }
                KeyIconKind::DpadLeft => {
                    fill_rounded_rect(pixmap, cx - arm, cy - thick * 0.5, arm, thick, 1.0, accent);
                }
                KeyIconKind::DpadRight => {
                    fill_rounded_rect(pixmap, cx, cy - thick * 0.5, arm, thick, 1.0, accent);
                }
                _ => {}
            }
        }
        KeyIconKind::MouseLeft
        | KeyIconKind::MouseRight
        | KeyIconKind::MouseMiddle
        | KeyIconKind::MouseSide1
        | KeyIconKind::MouseSide2 => {
            let mw = (key_h * 0.50).max(9.0);
            let mh = (key_h * 0.68).max(12.0);
            let mx = cx - mw * 0.5;
            let my = cy - mh * 0.5;
            let btn_h = mh * 0.44;
            stroke_rounded_rect(pixmap, mx, my, mw, mh, mw * 0.46, 1.2, muted);
            match kind {
                KeyIconKind::MouseLeft => {
                    fill_rounded_rect(
                        pixmap,
                        mx + 1.0,
                        my + 1.0,
                        mw * 0.48 - 1.0,
                        btn_h,
                        2.0,
                        accent,
                    );
                }
                KeyIconKind::MouseRight => {
                    fill_rounded_rect(pixmap, cx, my + 1.0, mw * 0.48 - 1.0, btn_h, 2.0, accent);
                }
                KeyIconKind::MouseMiddle => {
                    let ww = (mw * 0.24).max(2.2);
                    fill_rounded_rect(
                        pixmap,
                        cx - ww * 0.5,
                        my + 2.5,
                        ww,
                        btn_h * 0.72,
                        1.2,
                        accent,
                    );
                }
                KeyIconKind::MouseSide1 => {
                    fill_rounded_rect(
                        pixmap,
                        mx - 1.5,
                        my + btn_h + 2.0,
                        2.6,
                        mh * 0.24,
                        1.0,
                        accent,
                    );
                }
                KeyIconKind::MouseSide2 => {
                    fill_rounded_rect(
                        pixmap,
                        mx - 1.5,
                        my + btn_h * 0.55,
                        2.6,
                        mh * 0.24,
                        1.0,
                        accent,
                    );
                }
                _ => {}
            }
            fill_rounded_rect(
                pixmap,
                mx + 1.5,
                my + btn_h + 1.0,
                mw - 3.0,
                1.0,
                0.5,
                muted,
            );
        }
    }
}

fn pill_width_for_part(part: &str, text_w: f32, key_h: f32, has_icon: bool) -> f32 {
    let pad_x = (key_h * 0.32).max(6.0);
    if has_icon {
        (key_h * 1.18).max(24.0)
    } else if part.eq_ignore_ascii_case("SPACE") {
        (text_w + pad_x * 2.8).max(key_h * 2.1)
    } else {
        (text_w + pad_x * 2.0).max(key_h)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_key_combo_pills(
    pixmap: &mut Pixmap,
    fonts: &CardFontStack,
    adv_cache: &mut TextAdvanceCache,
    combo: &str,
    mut x: f32,
    y: f32,
    key_h: f32,
    font_size: f32,
    palette: &CardPalette,
) -> f32 {
    let parts: Vec<&str> = combo.split('+').filter(|p| !p.is_empty()).collect();
    let display_parts: Vec<&str> = if parts.is_empty() { vec![combo] } else { parts };
    for (idx, part) in display_parts.iter().enumerate() {
        if idx > 0 {
            draw_text(
                pixmap,
                adv_cache,
                &fonts.regular,
                &fonts.fallbacks,
                "+",
                x,
                y + key_h * 0.72,
                font_size * 0.85,
                palette.muted,
                16.0,
            );
            x += 10.0;
        }
        let is_mod = idx + 1 < display_parts.len() && is_modifier_token(part);
        let icon = if is_mod {
            None
        } else {
            classify_key_icon(part)
        };
        let is_shoulder = !is_mod && icon.is_none() && is_shoulder_or_trigger(part);
        let radius = if is_shoulder { key_h * 0.42 } else { 5.0 };
        let tw = measure_text_cached(adv_cache, &fonts.bold, &fonts.fallbacks, part, font_size);
        let pw = pill_width_for_part(part, tw, key_h, icon.is_some());
        if is_mod {
            fill_rounded_rect(pixmap, x, y + 1.8, pw, key_h, radius, palette.key_shadow);
            fill_rounded_rect(pixmap, x, y, pw, key_h, radius, palette.mod_bg);
            fill_rounded_rect(
                pixmap,
                x + 3.0,
                y + 1.2,
                (pw - 6.0).max(2.0),
                1.2,
                0.6,
                Color::from_rgba8(255, 255, 255, 34),
            );
            stroke_rounded_rect(pixmap, x, y, pw, key_h, radius, 1.0, palette.mod_border);
            draw_text(
                pixmap,
                adv_cache,
                &fonts.bold,
                &fonts.fallbacks,
                part,
                x + (pw - tw) * 0.5,
                y + key_h * 0.73,
                font_size,
                palette.mod_text,
                pw,
            );
        } else {
            // Consistent 3D keycap shell: bottom lip shadow + top highlight bevel
            fill_rounded_rect(pixmap, x, y + 2.0, pw, key_h, radius, palette.key_shadow);
            fill_rounded_rect(pixmap, x, y, pw, key_h, radius, palette.key_bg);
            fill_rounded_rect(
                pixmap,
                x + 3.0,
                y + 1.2,
                (pw - 6.0).max(2.0),
                1.3,
                0.6,
                Color::from_rgba8(255, 255, 255, 38),
            );
            stroke_rounded_rect(pixmap, x, y, pw, key_h, radius, 1.0, palette.key_border);
            if let Some(ref kind) = icon {
                draw_key_icon(
                    pixmap,
                    kind,
                    x + pw * 0.5,
                    y + key_h * 0.5,
                    key_h,
                    palette.key_text,
                    palette.muted,
                    palette.mod_border,
                );
            } else if part.eq_ignore_ascii_case("SPACE") {
                let space_px = font_size * 0.9;
                let space_w =
                    measure_text_cached(adv_cache, &fonts.bold, &fonts.fallbacks, part, space_px);
                draw_text(
                    pixmap,
                    adv_cache,
                    &fonts.bold,
                    &fonts.fallbacks,
                    part,
                    x + (pw - space_w) * 0.5,
                    y + key_h * 0.65,
                    space_px,
                    palette.key_text,
                    pw,
                );
                fill_rounded_rect(
                    pixmap,
                    x + pw * 0.25,
                    y + key_h - 4.2,
                    pw * 0.5,
                    1.6,
                    0.8,
                    palette.muted,
                );
            } else {
                draw_text(
                    pixmap,
                    adv_cache,
                    &fonts.bold,
                    &fonts.fallbacks,
                    part,
                    x + (pw - tw) * 0.5,
                    y + key_h * 0.73,
                    font_size,
                    palette.key_text,
                    pw,
                );
            }
        }
        x += pw + 4.0;
    }
    x
}

fn premultiplied_to_straight_rgba(pixmap: &Pixmap) -> RgbaImage {
    let w = pixmap.width();
    let h = pixmap.height();
    let src = pixmap.data();
    let mut dst = vec![0u8; src.len()];
    for i in (0..src.len()).step_by(4) {
        let a = src[i + 3];
        if a == 0 {
            continue;
        }
        if a == 255 {
            dst[i] = src[i];
            dst[i + 1] = src[i + 1];
            dst[i + 2] = src[i + 2];
            dst[i + 3] = 255;
        } else {
            let af = a as f32 / 255.0;
            dst[i] = ((src[i] as f32 / af).clamp(0.0, 255.0)).round() as u8;
            dst[i + 1] = ((src[i + 1] as f32 / af).clamp(0.0, 255.0)).round() as u8;
            dst[i + 2] = ((src[i + 2] as f32 / af).clamp(0.0, 255.0)).round() as u8;
            dst[i + 3] = a;
        }
    }
    RgbaImage::from_raw(w, h, dst).expect("pixmap dimensions match RGBA buffer")
}

/// If `back_keys` is a single combo adding modifier(s) to the exact same base key as
/// `primary_keys` (e.g., `6` vs `Alt+6`, `Z` vs `Shift+Z`), returns only the extra modifier(s)
/// (e.g., `"Alt"`, `"Shift"`) so the card never renders a duplicate keycap.
pub fn extract_same_base_back_modifier(
    primary_keys: &[String],
    back_keys: &[String],
) -> Option<String> {
    if primary_keys.len() != 1 || back_keys.len() != 1 {
        return None;
    }
    let p_parts: Vec<&str> = primary_keys[0]
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let b_parts: Vec<&str> = back_keys[0]
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if p_parts.is_empty() || b_parts.len() <= p_parts.len() {
        return None;
    }
    let p_base = p_parts.last()?;
    let b_base = b_parts.last()?;
    if !p_base.eq_ignore_ascii_case(b_base) {
        return None;
    }
    let p_mods = &p_parts[..p_parts.len() - 1];
    let b_mods = &b_parts[..b_parts.len() - 1];
    if !p_mods
        .iter()
        .all(|pm| b_mods.iter().any(|bm| bm.eq_ignore_ascii_case(pm)))
    {
        return None;
    }
    let extra: Vec<&str> = b_mods
        .iter()
        .copied()
        .filter(|bm| is_modifier_token(bm) && !p_mods.iter().any(|pm| pm.eq_ignore_ascii_case(bm)))
        .collect();
    (!extra.is_empty()).then(|| extra.join("+"))
}

fn format_back_hint_text(primary_keys: &[String], back_keys: &[String]) -> Option<String> {
    if back_keys.is_empty() {
        return None;
    }
    if let Some(extra_mod) = extract_same_base_back_modifier(primary_keys, back_keys) {
        return Some(extra_mod);
    }
    Some(back_keys.join(" / "))
}

fn estimate_logical_card_width(page: &KeyViewerCardPage) -> f32 {
    let mut widest = 460.0_f32;
    for item in &page.items {
        if let KeyViewerCardItem::Binding {
            primary_keys,
            back_keys,
            is_hold,
            label,
            cycle_summary,
            is_conflict,
            ..
        } = item
        {
            let primary_chars: usize = primary_keys.iter().map(|k| k.chars().count() + 3).sum();
            let back_chars = format_back_hint_text(primary_keys, back_keys)
                .map_or(0, |txt| txt.chars().count() + 3);
            let key_chars = primary_chars + back_chars + usize::from(*is_hold) * 5;
            let key_px = (key_chars as f32 * 8.0).max(80.0);
            let label_chars = label.chars().count()
                + cycle_summary
                    .as_deref()
                    .map_or(0, |s| s.chars().count() + 2);
            let label_px = label_chars as f32 * 8.0;
            let badge_px = if *is_conflict { 72.0 } else { 0.0 };
            let needed = 36.0 + key_px + 18.0 + label_px + badge_px;
            widest = widest.max(needed);
        }
    }
    widest.clamp(460.0, 640.0)
}

fn card_zoom(scale_pct: u8) -> f32 {
    (scale_pct.clamp(75, 140) as f32 / 100.0).clamp(0.85, 1.35) * CARD_RENDER_DPI
}

/// Computes deterministic pixel dimensions for a card page without requiring font loading.
pub fn compute_card_dimensions(page: &KeyViewerCardPage, scale_pct: u8) -> (u32, u32) {
    let zoom = card_zoom(scale_pct);
    let logical_w = estimate_logical_card_width(page);
    let card_w = (logical_w * zoom).round() as u32;
    let pad_y = 14.0 * zoom;
    let row_h = 30.0 * zoom;
    let header_h = 36.0 * zoom;
    let footer_h = 28.0 * zoom;

    let mut content_h = 0.0;
    for item in &page.items {
        content_h += match item {
            KeyViewerCardItem::ModHeader { .. } => 24.0 * zoom,
            KeyViewerCardItem::Note { .. } => 24.0 * zoom,
            KeyViewerCardItem::Binding { .. } => row_h,
            KeyViewerCardItem::Empty { .. } => row_h,
        };
    }
    let card_h = (pad_y + header_h + content_h + footer_h + pad_y).ceil() as u32;
    // Align to 4px blocks for crisp BC7 DDS compression with zero edge padding artifacts.
    let aligned_w = (card_w.max(360) + 3) & !3;
    let aligned_h = (card_h.max(180) + 3) & !3;
    (aligned_w, aligned_h)
}

struct CardRenderCache {
    entries: HashMap<u64, RgbaImage>,
    order: std::collections::VecDeque<u64>,
    total_bytes: usize,
}

impl CardRenderCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: std::collections::VecDeque::new(),
            total_bytes: 0,
        }
    }

    fn get(&self, key: &u64) -> Option<RgbaImage> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: u64, img: RgbaImage) {
        let img_bytes = img.as_raw().len();
        if img_bytes > CARD_CACHE_MAX_BYTES {
            return;
        }
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.as_raw().len());
            self.order.retain(|k| *k != key);
        }
        while self.total_bytes.saturating_add(img_bytes) > CARD_CACHE_MAX_BYTES {
            let Some(evict_key) = self.order.pop_front() else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&evict_key) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.as_raw().len());
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(img_bytes);
        self.order.push_back(key);
        self.entries.insert(key, img);
    }
}

fn card_render_cache() -> &'static Mutex<CardRenderCache> {
    static CACHE: OnceLock<Mutex<CardRenderCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(CardRenderCache::new()))
}

fn card_cache_key(
    page: &KeyViewerCardPage,
    theme: KeyViewerOverlayTheme,
    bg_opacity_pct: u8,
    scale_pct: u8,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    page.hash(&mut hasher);
    (theme as u8).hash(&mut hasher);
    bg_opacity_pct.hash(&mut hasher);
    scale_pct.hash(&mut hasher);
    hasher.finish()
}

/// Renders one `KeyViewerCardPage` into a crisp HiDPI straight-RGBA image (with byte-budgeted FIFO caching).
pub fn render_card_to_rgba(
    page: &KeyViewerCardPage,
    theme: KeyViewerOverlayTheme,
    bg_opacity_pct: u8,
    scale_pct: u8,
) -> Result<RgbaImage, AppError> {
    let cache_key = card_cache_key(page, theme, bg_opacity_pct, scale_pct);
    if let Some(hit) = crate::shared::sync::lock(card_render_cache()).get(&cache_key) {
        return Ok(hit);
    }

    let fonts = load_font_stack().ok_or_else(|| {
        AppError::Io("No usable system font found for KeyViewer card rendering".to_string())
    })?;
    let palette = palette_for(theme, bg_opacity_pct);

    let zoom = card_zoom(scale_pct);
    let (card_w, card_h) = compute_card_dimensions(page, scale_pct);
    let pad_x = 18.0 * zoom;
    let pad_y = 14.0 * zoom;
    let title_px = 18.0 * zoom;
    let body_px = 14.0 * zoom;
    let key_px = 12.5 * zoom;
    let key_h = 22.0 * zoom;
    let row_h = 30.0 * zoom;
    let header_h = 36.0 * zoom;
    let footer_h = 28.0 * zoom;

    let mut pixmap = Pixmap::new(card_w, card_h).ok_or_else(|| {
        AppError::Internal("Failed to allocate KeyViewer card pixmap".to_string())
    })?;

    let w = pixmap.width() as f32;
    let h = pixmap.height() as f32;
    fill_rounded_rect(&mut pixmap, 1.0, 1.0, w - 2.0, h - 2.0, 14.0, palette.bg);
    stroke_rounded_rect(
        &mut pixmap,
        1.0,
        1.0,
        w - 2.0,
        h - 2.0,
        14.0,
        1.5,
        palette.border,
    );

    // Header
    let mut adv_cache = TextAdvanceCache::new();
    draw_text(
        &mut pixmap,
        &mut adv_cache,
        &fonts.bold,
        &fonts.fallbacks,
        &page.title,
        pad_x,
        pad_y + title_px * 1.1,
        title_px,
        palette.title,
        w - pad_x * 2.0,
    );
    let div_y = pad_y + header_h - 6.0 * zoom;
    fill_rounded_rect(
        &mut pixmap,
        pad_x,
        div_y,
        w - pad_x * 2.0,
        1.2,
        0.5,
        palette.divider,
    );

    // Pre-compute tight shared label column so single-key rows and key+back rows align crisply.
    let mut max_key_col_w = 56.0 * zoom;
    for item in &page.items {
        if let KeyViewerCardItem::Binding {
            primary_keys,
            back_keys,
            is_hold,
            ..
        } = item
        {
            let mut row_w = 0.0_f32;
            for (i, combo) in primary_keys.iter().enumerate() {
                if i > 0 {
                    row_w += 10.0;
                }
                let parts: Vec<&str> = combo.split('+').filter(|p| !p.is_empty()).collect();
                let display_parts: Vec<&str> = if parts.is_empty() { vec![combo] } else { parts };
                for (pi, part) in display_parts.iter().enumerate() {
                    if pi > 0 {
                        row_w += 10.0;
                    }
                    let tw = measure_text_cached(
                        &mut adv_cache,
                        &fonts.bold,
                        &fonts.fallbacks,
                        part,
                        key_px,
                    );
                    let has_icon =
                        pi + 1 == display_parts.len() && classify_key_icon(part).is_some();
                    let pw = pill_width_for_part(part, tw, key_h, has_icon);
                    row_w += pw + 4.0;
                }
            }
            if let Some(back_txt) = format_back_hint_text(primary_keys, back_keys) {
                let back_px = key_px * 0.84;
                let back_label = format!("/ {back_txt}");
                row_w += 3.0 * zoom
                    + measure_text_cached(
                        &mut adv_cache,
                        &fonts.regular,
                        &fonts.fallbacks,
                        &back_label,
                        back_px,
                    )
                    + 4.0 * zoom;
            }
            if *is_hold {
                row_w += 34.0 * zoom;
            }
            max_key_col_w = max_key_col_w.max(row_w);
        }
    }
    let shared_label_x = (pad_x + max_key_col_w + 10.0 * zoom).min(w * 0.52);

    let mut y = pad_y + header_h;
    for item in &page.items {
        match item {
            KeyViewerCardItem::ModHeader { name } => {
                draw_text(
                    &mut pixmap,
                    &mut adv_cache,
                    &fonts.bold,
                    &fonts.fallbacks,
                    name,
                    pad_x,
                    y + 15.0 * zoom,
                    body_px * 0.88,
                    palette.muted,
                    w - pad_x * 2.0,
                );
                y += 24.0 * zoom;
            }
            KeyViewerCardItem::Note {
                text,
                is_lock_notice,
            } => {
                let note_color = if *is_lock_notice {
                    palette.lock_text
                } else {
                    palette.muted
                };
                if *is_lock_notice {
                    fill_rounded_rect(
                        &mut pixmap,
                        pad_x,
                        y + 2.0,
                        w - pad_x * 2.0,
                        19.0 * zoom,
                        5.0,
                        palette.lock_bg,
                    );
                }
                draw_text(
                    &mut pixmap,
                    &mut adv_cache,
                    &fonts.bold,
                    &fonts.fallbacks,
                    text,
                    pad_x + if *is_lock_notice { 8.0 } else { 0.0 },
                    y + 15.5 * zoom,
                    body_px * 0.82,
                    note_color,
                    w - pad_x * 2.0 - 16.0,
                );
                y += 24.0 * zoom;
            }
            KeyViewerCardItem::Empty { message } => {
                draw_text(
                    &mut pixmap,
                    &mut adv_cache,
                    &fonts.regular,
                    &fonts.fallbacks,
                    message,
                    pad_x,
                    y + 19.0 * zoom,
                    body_px,
                    palette.muted,
                    w - pad_x * 2.0,
                );
                y += row_h;
            }
            KeyViewerCardItem::Binding {
                primary_keys,
                back_keys,
                is_hold,
                label,
                role,
                cycle_summary,
                is_conflict,
            } => {
                let key_y = y + (row_h - key_h) * 0.5;
                let mut cx = pad_x;
                for (i, combo) in primary_keys.iter().enumerate() {
                    if i > 0 {
                        draw_text(
                            &mut pixmap,
                            &mut adv_cache,
                            &fonts.regular,
                            &fonts.fallbacks,
                            "/",
                            cx,
                            key_y + key_h * 0.72,
                            key_px * 0.9,
                            palette.muted,
                            14.0,
                        );
                        cx += 10.0;
                    }
                    cx = draw_key_combo_pills(
                        &mut pixmap,
                        fonts,
                        &mut adv_cache,
                        combo,
                        cx,
                        key_y,
                        key_h,
                        key_px,
                        &palette,
                    );
                }
                if let Some(back_txt) = format_back_hint_text(primary_keys, back_keys) {
                    // Render reverse/back binding as a crisp muted inline `/ <label>` note
                    // instead of a duplicate raised keycap.
                    let back_px = key_px * 0.84;
                    let back_label = format!("/ {back_txt}");
                    let text_x = cx + 3.0 * zoom;
                    let back_w = measure_text_cached(
                        &mut adv_cache,
                        &fonts.regular,
                        &fonts.fallbacks,
                        &back_label,
                        back_px,
                    );
                    draw_text(
                        &mut pixmap,
                        &mut adv_cache,
                        &fonts.regular,
                        &fonts.fallbacks,
                        &back_label,
                        text_x,
                        key_y + key_h * 0.71,
                        back_px,
                        palette.muted,
                        back_w + 6.0,
                    );
                    cx = text_x + back_w + 4.0 * zoom;
                }
                if *is_hold {
                    draw_text(
                        &mut pixmap,
                        &mut adv_cache,
                        &fonts.regular,
                        &fonts.fallbacks,
                        "Hold",
                        cx + 2.0,
                        key_y + key_h * 0.72,
                        key_px * 0.78,
                        palette.muted,
                        36.0 * zoom,
                    );
                    cx += 34.0 * zoom;
                }

                let label_color = match role {
                    KeyControlRole::Lock => palette.lock_text,
                    KeyControlRole::Reset => palette.reset_text,
                    KeyControlRole::Help => palette.muted,
                    KeyControlRole::Regular => palette.text,
                };
                let full_label = match cycle_summary.as_deref() {
                    Some(cs) if !cs.trim().is_empty() => format!("{label}  {cs}"),
                    _ => label.clone(),
                };
                let label_x = (cx + 10.0 * zoom).max(shared_label_x);
                let right_reserve = if *is_conflict { 68.0 * zoom } else { 0.0 };
                draw_text(
                    &mut pixmap,
                    &mut adv_cache,
                    &fonts.regular,
                    &fonts.fallbacks,
                    &full_label,
                    label_x,
                    key_y + key_h * 0.72,
                    body_px,
                    label_color,
                    (w - pad_x - label_x - right_reserve).max(40.0),
                );
                if *is_conflict {
                    let badge_w = 60.0 * zoom;
                    let bx = w - pad_x - badge_w;
                    fill_rounded_rect(
                        &mut pixmap,
                        bx,
                        key_y + 2.0,
                        badge_w,
                        key_h - 4.0,
                        4.0,
                        palette.conflict_bg,
                    );
                    draw_text(
                        &mut pixmap,
                        &mut adv_cache,
                        &fonts.bold,
                        &fonts.fallbacks,
                        "CONFLICT",
                        bx + 6.0,
                        key_y + key_h * 0.68,
                        key_px * 0.68,
                        palette.conflict_text,
                        badge_w - 8.0,
                    );
                }
                y += row_h;
            }
        }
    }

    // Footer with consistent mini keycap pills
    let foot_div_y = h - pad_y - footer_h + 2.0 * zoom;
    fill_rounded_rect(
        &mut pixmap,
        pad_x,
        foot_div_y,
        w - pad_x * 2.0,
        1.0,
        0.5,
        palette.divider,
    );
    let foot_key_h = 17.0 * zoom;
    let foot_key_px = 9.8 * zoom;
    let foot_label_px = body_px * 0.78;
    let foot_y = h - pad_y - foot_key_h - 1.0;
    let mut fx = draw_key_combo_pills(
        &mut pixmap,
        fonts,
        &mut adv_cache,
        &page.toggle_key,
        pad_x,
        foot_y,
        foot_key_h,
        foot_key_px,
        &palette,
    );
    draw_text(
        &mut pixmap,
        &mut adv_cache,
        &fonts.regular,
        &fonts.fallbacks,
        "Toggle",
        fx + 2.0,
        foot_y + foot_key_h * 0.74,
        foot_label_px,
        palette.muted,
        64.0 * zoom,
    );
    fx += measure_text_cached(
        &mut adv_cache,
        &fonts.regular,
        &fonts.fallbacks,
        "Toggle",
        foot_label_px,
    ) + 14.0 * zoom;
    if page.total_pages > 1 {
        fx = draw_key_combo_pills(
            &mut pixmap,
            fonts,
            &mut adv_cache,
            &page.page_prev_key,
            fx,
            foot_y,
            foot_key_h,
            foot_key_px,
            &palette,
        );
        fx = draw_key_combo_pills(
            &mut pixmap,
            fonts,
            &mut adv_cache,
            &page.page_next_key,
            fx,
            foot_y,
            foot_key_h,
            foot_key_px,
            &palette,
        );
        let page_label = format!("Page {}/{}", page.page, page.total_pages);
        let page_label_w = measure_text_cached(
            &mut adv_cache,
            &fonts.regular,
            &fonts.fallbacks,
            &page_label,
            foot_label_px,
        );
        draw_text(
            &mut pixmap,
            &mut adv_cache,
            &fonts.regular,
            &fonts.fallbacks,
            &page_label,
            fx + 2.0,
            foot_y + foot_key_h * 0.74,
            foot_label_px,
            palette.muted,
            (w - pad_x - fx).max(40.0),
        );
        // Right-aligned pagination dots only when they fit without overlapping the page label.
        let dot_r = 2.6 * zoom;
        let dot_gap = 9.0 * zoom;
        let total_dots_w = (page.total_pages as f32 - 1.0) * dot_gap + dot_r * 2.4;
        let label_right = fx + 2.0 + page_label_w + 10.0 * zoom;
        if page.total_pages <= 12 && label_right + total_dots_w <= w - pad_x {
            let dot_cy = foot_y + foot_key_h * 0.5;
            let mut dx = w - pad_x - total_dots_w;
            for dot_idx in 0..page.total_pages {
                let active = dot_idx + 1 == page.page;
                let color = if active {
                    palette.mod_border
                } else {
                    palette.divider
                };
                let size = if active { dot_r * 2.4 } else { dot_r * 1.8 };
                fill_rounded_rect(
                    &mut pixmap,
                    dx,
                    dot_cy - size * 0.5,
                    size,
                    size,
                    size * 0.5,
                    color,
                );
                dx += dot_gap;
            }
        }
    }

    let rgba = premultiplied_to_straight_rgba(&pixmap);
    crate::shared::sync::lock(card_render_cache()).insert(cache_key, rgba.clone());
    Ok(rgba)
}

/// Strictly validates a BC7-compressed DX10 `.dds` payload against expected pixel dimensions.
pub fn validate_dds_bytes(bytes: &[u8], expected_size: (u32, u32)) -> bool {
    if bytes.len() < 148 || !bytes.starts_with(b"DDS ") {
        return false;
    }
    let header_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if header_size != 124 || &bytes[84..88] != b"DX10" {
        return false;
    }
    let height = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let width = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if (width, height) != expected_size {
        return false;
    }
    let dxgi_format = u32::from_le_bytes([bytes[128], bytes[129], bytes[130], bytes[131]]);
    if dxgi_format != 98 {
        return false;
    }
    let blocks_w = (width as usize).div_ceil(4);
    let blocks_h = (height as usize).div_ceil(4);
    let expected_payload = blocks_w.saturating_mul(blocks_h).saturating_mul(16);
    bytes.len() == 148 + expected_payload
}

/// Encodes an RGBA8 image as a BC7-compressed DX10 `.dds` texture (4x smaller VRAM/bandwidth than RGBA8).
pub fn encode_card_dds(image: &RgbaImage) -> Result<Vec<u8>, AppError> {
    let surface = SurfaceRgba8::from_image(image);
    let encoded = surface
        .encode(ImageFormat::BC7RgbaUnorm, Quality::Fast, Mipmaps::Disabled)
        .map_err(|err| AppError::Internal(format!("Card DDS encode failed: {err}")))?;
    let dds = encoded
        .to_dds()
        .map_err(|err| AppError::Internal(format!("Card DDS container failed: {err}")))?;
    let mut bytes = Vec::new();
    dds.write(&mut bytes)
        .map_err(|err| AppError::Internal(format!("Card DDS write failed: {err}")))?;
    Ok(bytes)
}

/// Encodes an RGBA8 card image into a PNG base64 data URL for Settings live preview.
pub fn encode_card_png_data_url(image: &RgbaImage) -> Result<String, AppError> {
    let mut png_bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png_bytes), ImgFormat::Png)
        .map_err(|err| AppError::Internal(format!("Card PNG encode failed: {err}")))?;
    Ok(format!(
        "data:image/png;base64,{}",
        BASE64_STANDARD.encode(&png_bytes)
    ))
}
