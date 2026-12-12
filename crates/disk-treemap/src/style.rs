//! Colours shared by the tree and the treemap.

use dtm_core::Category;
use eframe::egui::{Color32, Visuals};

pub fn category_fill(cat: Category) -> Color32 {
    let ([r, g, b], _) = cat.colors();
    Color32::from_rgb(r, g, b)
}

pub fn category_text(cat: Category) -> Color32 {
    let (_, [r, g, b]) = cat.colors();
    Color32::from_rgb(r, g, b)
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
