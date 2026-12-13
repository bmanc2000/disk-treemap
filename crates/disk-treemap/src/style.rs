//! Colours and frames shared by the tree, the treemap and the floating panels.

use dtm_core::Category;
use eframe::egui::{Color32, Frame, Shadow, Stroke, Visuals};
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};

/// Opacity of the floating panels (an f32 stored as bits), set from the settings each frame.
static PANEL_OPACITY: AtomicU32 = AtomicU32::new(0x3F38_51EC); // 0.72

pub fn set_panel_opacity(opacity: f32) {
    PANEL_OPACITY.store(opacity.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

fn panel_alpha() -> u8 {
    (f32::from_bits(PANEL_OPACITY.load(Ordering::Relaxed)) * 255.0).round() as u8
}

/// Opacity of the window over the desktop (an f32 stored as bits): 1.0 unless the window is set
/// to let the desktop show through.
static WINDOW_OPACITY: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0

pub fn set_window_opacity(opacity: f32) {
    WINDOW_OPACITY.store(opacity.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

pub fn window_opacity() -> f32 {
    f32::from_bits(WINDOW_OPACITY.load(Ordering::Relaxed))
}

/// `c` as painted on the window's own background (the treemap, the menu bar), which lets the
/// desktop show through when the window is see-through.
pub fn see_through(c: Color32) -> Color32 {
    c.gamma_multiply(window_opacity())
}

/// Folder icon colour, and the dark ink drawn on it.
pub const FOLDER: Color32 = Color32::from_rgb(0xEF, 0x9F, 0x27);
pub const FOLDER_INK: Color32 = Color32::from_rgb(0x41, 0x24, 0x02);

/// A set of tile colours, one per file category. Chosen in Settings, independent of the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileColors {
    /// Bright, saturated colours.
    Vivid,
    /// The original pastels (also used by the Explorer preview).
    Classic,
    /// Deep, muted shades.
    Deep,
    /// The Okabe–Ito palette, which stays distinct with the common kinds of colour blindness.
    ColorBlind,
}

impl TileColors {
    pub const ALL: [TileColors; 4] = [
        TileColors::Vivid,
        TileColors::Classic,
        TileColors::Deep,
        TileColors::ColorBlind,
    ];

    /// The name saved in settings.
    pub fn key(self) -> &'static str {
        match self {
            TileColors::Vivid => "vivid",
            TileColors::Classic => "classic",
            TileColors::Deep => "deep",
            TileColors::ColorBlind => "colorblind",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|t| t.key() == key)
            .unwrap_or(TileColors::Vivid)
    }

    pub fn label(self) -> &'static str {
        match self {
            TileColors::Vivid => "Vivid",
            TileColors::Classic => "Classic",
            TileColors::Deep => "Deep",
            TileColors::ColorBlind => "Colour-blind safe",
        }
    }

    pub fn fill(self, cat: Category) -> Color32 {
        let hex = |h: u32| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
        let classic = || {
            let ([r, g, b], _) = cat.colors();
            Color32::from_rgb(r, g, b)
        };
        match self {
            TileColors::Classic => classic(),
            TileColors::Deep => lerp(classic(), Color32::from_rgb(12, 14, 20), 0.5),
            TileColors::Vivid => hex(match cat {
                Category::Video => 0x4DA3F5,
                Category::Audio => 0x2FCB9E,
                Category::Image => 0x9ACD4E,
                Category::Code => 0xA08CFA,
                Category::Archive => 0xFFC145,
                Category::Binary => 0xFF8A5C,
                Category::Document => 0xF472B6,
                Category::Other => 0xC2C6CF,
            }),
            TileColors::ColorBlind => hex(match cat {
                Category::Video => 0x56B4E9,
                Category::Audio => 0x009E73,
                Category::Image => 0xF0E442,
                Category::Code => 0x0072B2,
                Category::Archive => 0xE69F00,
                Category::Binary => 0xD55E00,
                Category::Document => 0xCC79A7,
                Category::Other => 0x999999,
            }),
        }
    }
}

/// The tile colours in use, set from the settings each frame.
static TILE_COLORS: AtomicU8 = AtomicU8::new(0);

pub fn set_tile_colors(t: TileColors) {
    let i = TileColors::ALL.iter().position(|x| *x == t).unwrap_or(0);
    TILE_COLORS.store(i as u8, Ordering::Relaxed);
}

pub fn tile_colors() -> TileColors {
    TileColors::ALL[(TILE_COLORS.load(Ordering::Relaxed) as usize).min(TileColors::ALL.len() - 1)]
}

/// Tile colour for a file category, in the chosen scheme.
pub fn category_fill(_v: &Visuals, cat: Category) -> Color32 {
    tile_colors().fill(cat)
}

/// Label colour on a tile of that category: a dark or a light tint of the tile, whichever reads
/// better on it.
pub fn category_text(_v: &Visuals, cat: Category) -> Color32 {
    ink_on(tile_colors().fill(cat))
}

/// Text colour for a label on `fill`: a dark or a light tint of the fill, whichever contrasts
/// more. If neither reaches 4.5:1 (WCAG AA for small text), plain black or white instead.
pub fn ink_on(fill: Color32) -> Color32 {
    let dark = lerp(fill, Color32::from_rgb(10, 12, 16), 0.82);
    let light = lerp(fill, Color32::WHITE, 0.9);
    let (cd, cl) = (contrast(fill, dark), contrast(fill, light));
    if cd.max(cl) >= 4.5 {
        if cd >= cl {
            dark
        } else {
            light
        }
    } else if contrast(fill, Color32::BLACK) >= contrast(fill, Color32::WHITE) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// WCAG contrast ratio between two colours, 1 to 21.
fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Relative luminance (WCAG) of an sRGB colour, 0 to 1.
fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_reach_aa_contrast_on_every_scheme() {
        for scheme in TileColors::ALL {
            for cat in Category::ALL {
                let fill = scheme.fill(cat);
                let c = contrast(fill, ink_on(fill));
                assert!(c >= 4.5, "{scheme:?} {cat:?}: {c:.2}:1");
            }
        }
    }
}
