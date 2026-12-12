//! Colours and frames shared by the tree, the treemap and the floating panels.

use dtm_core::Category;
use eframe::egui::{Color32, Frame, Shadow, Stroke, Visuals};
use std::sync::atomic::{AtomicU32, Ordering};

/// Opacity of the floating panels (an f32 stored as bits), set from the settings each frame.
static PANEL_OPACITY: AtomicU32 = AtomicU32::new(0x3F38_51EC); // 0.72

pub fn set_panel_opacity(opacity: f32) {
    PANEL_OPACITY.store(opacity.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

fn panel_alpha() -> u8 {
    (f32::from_bits(PANEL_OPACITY.load(Ordering::Relaxed)) * 255.0).round() as u8
}

/// Folder icon colour, and the dark ink drawn on it.
pub const FOLDER: Color32 = Color32::from_rgb(0xEF, 0x9F, 0x27);
pub const FOLDER_INK: Color32 = Color32::from_rgb(0x41, 0x24, 0x02);

/// Tile colour for a file category. Dark mode uses deeper shades, so tiles don't glare.
pub fn category_fill(v: &Visuals, cat: Category) -> Color32 {
    let ([r, g, b], _) = cat.colors();
    let light = Color32::from_rgb(r, g, b);
    if v.dark_mode {
        lerp(light, Color32::from_rgb(12, 14, 20), 0.5)
    } else {
        light
    }
}

/// Label colour on a tile of that category.
pub fn category_text(v: &Visuals, cat: Category) -> Color32 {
    let ([r, g, b], [tr, tg, tb]) = cat.colors();
    if v.dark_mode {
        lerp(Color32::from_rgb(r, g, b), Color32::WHITE, 0.88)
    } else {
        Color32::from_rgb(tr, tg, tb)
    }
}

/// Fill for a folder frame at a given depth.
pub fn folder_fill(v: &Visuals, depth: u16) -> Color32 {
    let base = v.extreme_bg_color;
    let ink = v.text_color();
    let t = (0.05 + 0.03 * depth.min(5) as f32).min(0.2);
    lerp(base, ink, t)
}

pub fn folder_border(v: &Visuals) -> Color32 {
    lerp(v.extreme_bg_color, v.text_color(), 0.3)
}

pub fn small_items(v: &Visuals) -> Color32 {
    lerp(v.extreme_bg_color, v.text_color(), 0.18)
}

pub fn accent(v: &Visuals) -> Color32 {
    v.selection.stroke.color
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Background of a floating panel. Its opacity is a setting, so the treemap can show through.
pub fn glass_fill(v: &Visuals) -> Color32 {
    let a = panel_alpha();
    if v.dark_mode {
        Color32::from_rgba_unmultiplied(20, 22, 28, a)
    } else {
        Color32::from_rgba_unmultiplied(250, 250, 248, a)
    }
}

pub fn glass_stroke(v: &Visuals) -> Stroke {
    let c = if v.dark_mode {
        Color32::from_rgba_unmultiplied(255, 255, 255, 26)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 24)
    };
    Stroke::new(1.0, c)
}

/// Frame of a floating panel over the treemap.
pub fn glass_frame(v: &Visuals) -> Frame {
    Frame::new()
        .fill(glass_fill(v))
        .stroke(glass_stroke(v))
        .corner_radius(12.0)
        .inner_margin(10.0)
        .shadow(Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(if v.dark_mode { 120 } else { 45 }),
        })
}

/// A faint fill for chips and buttons on a floating panel.
pub fn chip_fill(v: &Visuals, hovered: bool) -> Color32 {
    let a = if hovered { 2 } else { 1 };
    if v.dark_mode {
        Color32::from_white_alpha(14 * a)
    } else {
        Color32::from_black_alpha(10 * a)
    }
}
