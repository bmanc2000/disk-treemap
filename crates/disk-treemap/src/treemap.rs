//! Central panel: zoomable nested treemap.

use crate::app::{key, Action, Selection};
use crate::{style, tree};
use dtm_core::{format, DirNode};
use dtm_layout::{hit_test, layout, NestedOptions, Rect as LRect, Tile, TileKind};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Folder and file names are shown this many levels below the focused folder; deeper tiles are
/// drawn without labels.
const LABEL_DEPTH: u16 = 2;

#[derive(Default)]
pub struct TreemapView {
    tiles: Vec<Tile>,
    key: (usize, [i32; 4]),
    built_at: Option<Instant>,
    built_final: bool,
    hover: Option<String>,
    context_tile: Option<usize>,
}

impl TreemapView {
    pub fn invalidate(&mut self) {
        self.tiles.clear();
        self.built_at = None;
        self.built_final = false;
        self.key = (0, [0; 4]);
        self.context_tile = None;
    }

    pub fn hover_text(&self) -> Option<&str> {
        self.hover.as_deref()
    }

    fn relayout(&mut self, focus: &Arc<DirNode>, rect: Rect, finished: bool) {
        let k = (
            key(focus),
            [
                rect.left() as i32,
                rect.top() as i32,
                rect.right() as i32,
                rect.bottom() as i32,
            ],
        );
        let stale = self
            .built_at
            .map(|t| t.elapsed() > Duration::from_millis(300))
            .unwrap_or(true);
        if k == self.key && !(!finished && stale) && !(finished && !self.built_final) {
            return;
        }
        let opts = NestedOptions {
            max_tiles: 25_000,
            label_depth: LABEL_DEPTH,
            ..NestedOptions::default()
        };
        // The focused folder itself has no label strip, so it fills the view exactly.
        let b = LRect::new(
            rect.left() as f64,
            rect.top() as f64,
            rect.width() as f64,
            rect.height() as f64,
        );
        self.tiles = layout(focus, b, &opts);
        self.key = k;
        self.built_at = Some(Instant::now());
        self.built_final = finished;
        self.context_tile = None;
    }

    fn tile_path(&self, i: usize) -> PathBuf {
        let t = &self.tiles[i];
        match &t.kind {
            TileKind::Dir(d) => d.path(),
            TileKind::File(_) => self
                .parent_dir(i)
                .map(|d| d.path().join(&*t.name))
                .unwrap_or_default(),
            TileKind::Small { .. } => self.parent_dir(i).map(|d| d.path()).unwrap_or_default(),
        }
    }

    fn parent_dir(&self, i: usize) -> Option<Arc<DirNode>> {
        let p = self.tiles[i].parent?;
        self.tiles[p].dir().cloned()
    }

    fn selection_for(&self, i: usize) -> Option<Selection> {
        let t = &self.tiles[i];
        match &t.kind {
            TileKind::Dir(d) => Some(Selection::dir(d.clone())),
            TileKind::File(_) => Some(Selection {
                dir: self.parent_dir(i)?,
                file: Some((t.name.clone(), t.size)),
            }),
            TileKind::Small { .. } => Some(Selection::dir(self.parent_dir(i)?)),
        }
    }

    fn is_selected(&self, i: usize, sel: &Selection) -> bool {
        let t = &self.tiles[i];
        match &t.kind {
            TileKind::Dir(d) => sel.is_dir(d),
            TileKind::File(_) => self
                .parent_dir(i)
                .map(|p| sel.is_file(&p, &t.name))
                .unwrap_or(false),
            TileKind::Small { .. } => false,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        focus: &Arc<DirNode>,
        finished: bool,
        selection: Option<&Selection>,
        actions: &mut Vec<Action>,
    ) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        self.relayout(focus, rect, finished);
        let v = ui.visuals().clone();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, v.extreme_bg_color);

        let label_font = FontId::proportional(11.5);
        let border = style::folder_border(&v);
        // One physical pixel: tiles are separated by hairlines, not borders.
        let hair = 1.0 / ui.ctx().pixels_per_point();
        // A hairline on the top and left edges, a shade darker than the tile. Between two tiles of
        // the same colour it reads as a thin separator; next to a different colour it disappears.
        let separate = |r: Rect, fill: Color32| {
            let sep = style::lerp(fill, Color32::BLACK, 0.22);
            painter.rect_filled(
                Rect::from_min_size(r.min, egui::vec2(r.width(), hair)),
                0.0,
                sep,
            );
            painter.rect_filled(
                Rect::from_min_size(r.min, egui::vec2(hair, r.height())),
                0.0,
                sep,
            );
        };
        for t in self.tiles.iter().skip(1) {
            let r = to_rect(&t.rect);
            if r.width() < 0.5 || r.height() < 0.5 {
                continue;
            }
            let labelled = t.depth <= LABEL_DEPTH;
            match &t.kind {
                TileKind::Dir(_) => {
                    let fill = style::folder_fill(&v, t.depth);
                    painter.rect_filled(r, 0.0, fill);
                    separate(r, fill);
                    if t.header > 0.0 && r.width() > 30.0 {
                        let hr = Rect::from_min_size(r.min, egui::vec2(r.width(), t.header as f32));
                        painter
                            .with_clip_rect(hr.shrink2(egui::vec2(3.0, 0.0)))
                            .text(
                                hr.left_center() + egui::vec2(4.0, 0.0),
                                Align2::LEFT_CENTER,
                                format!("{}  {}", t.name, format::bytes(t.size)),
                                label_font.clone(),
                                v.text_color(),
                            );
                    }
                }
                TileKind::File(cat) => {
                    let fill = style::category_fill(*cat);
                    painter.rect_filled(r, 0.0, fill);
                    separate(r, fill);
                    if labelled && r.width() > 40.0 && r.height() > 15.0 {
                        painter.with_clip_rect(r.shrink(2.0)).text(
                            r.min + egui::vec2(4.0, 2.0),
                            Align2::LEFT_TOP,
                            &*t.name,
                            label_font.clone(),
                            style::category_text(*cat),
                        );
                    }
                }
                TileKind::Small { count, category } => {
                    let (fill, ink) = match category {
                        Some(c) => (
                            style::lerp(style::category_fill(*c), v.extreme_bg_color, 0.35),
                            style::category_text(*c),
                        ),
                        None => (style::small_items(&v), v.weak_text_color()),
                    };
                    painter.rect_filled(r, 0.0, fill);
                    separate(r, fill);
                    if labelled && r.width() > 70.0 && r.height() > 16.0 {
                        painter.with_clip_rect(r.shrink(2.0)).text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            format!("{} small items", format::count(*count as u64)),
                            label_font.clone(),
                            ink,
                        );
                    }
                }
            }
        }
        // Labelled folders (the top levels) get a hairline outline over their contents, so the
        // groups stay readable without padding.
        for t in self.tiles.iter().skip(1).filter(|t| t.header > 0.0) {
            painter.rect_stroke(
                to_rect(&t.rect),
                0.0,
                Stroke::new(hair, border),
                StrokeKind::Inside,
            );
        }

        if self.tiles.len() <= 1 {
            let msg = if focus.state() == dtm_core::DirState::Error {
                "This folder couldn't be read"
            } else if finished {
                "This folder is empty"
            } else {
                "Scanning…"
            };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(14.0),
                v.weak_text_color(),
            );
        }

        // Selection outline.
        if let Some(sel) = selection {
            if let Some(i) = (1..self.tiles.len()).find(|&i| self.is_selected(i, sel)) {
                painter.rect_stroke(
                    to_rect(&self.tiles[i].rect),
                    0.0,
                    Stroke::new(2.0, style::accent(&v)),
                    StrokeKind::Inside,
                );
            }
        }

        // Hover. The status bar is drawn before this panel, so repaint when the text changes.
        let previous_hover = self.hover.take();
        let hovered = resp.hover_pos().and_then(|p| self.hit(p));
        if let Some(i) = hovered {
            let t = &self.tiles[i];
            let outline = if v.dark_mode {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            painter.rect_stroke(
                to_rect(&t.rect),
                0.0,
                Stroke::new(1.5, outline),
                StrokeKind::Inside,
            );
            let what = match &t.kind {
                TileKind::Small { count, .. } => format!(
                    "{} items too small to show in {}",
                    format::count(*count as u64),
                    self.tile_path(i).display()
                ),
                _ => self.tile_path(i).display().to_string(),
            };
            self.hover = Some(format!(
                "{} — {} ({} of {})",
                what,
                format::bytes(t.size),
                format::percent(t.size, focus.size()),
                focus.name
            ));
        }
        if self.hover != previous_hover {
            ui.ctx().request_repaint();
        }

        // Clicks.
        if let Some(i) = resp.interact_pointer_pos().and_then(|p| self.hit(p)) {
            if resp.double_clicked() {
                let target = match &self.tiles[i].kind {
                    TileKind::Dir(d) => Some(d.clone()),
                    _ => self.parent_dir(i),
                };
                if let Some(d) = target.filter(|d| !Arc::ptr_eq(d, focus)) {
                    actions.push(Action::Focus(d));
                }
            } else if resp.clicked() {
                if let Some(sel) = self.selection_for(i) {
                    actions.push(Action::Select {
                        sel,
                        zoom: false,
                        reveal: true,
                    });
                }
            }
        }
        if resp.secondary_clicked() {
            self.context_tile = resp.interact_pointer_pos().and_then(|p| self.hit(p));
        }
        let ctx_tile = self.context_tile.filter(|&i| i < self.tiles.len());
        resp.context_menu(|ui| {
            let Some(i) = ctx_tile else {
                ui.close();
                return;
            };
            if let TileKind::Dir(d) = &self.tiles[i].kind {
                if ui.button("Zoom into folder").clicked() {
                    actions.push(Action::Focus(d.clone()));
                    ui.close();
                }
            }
            tree::context_menu(ui, self.tile_path(i), actions);
        });
    }

    fn hit(&self, p: Pos2) -> Option<usize> {
        hit_test(&self.tiles, p.x as f64, p.y as f64).filter(|&i| i > 0)
    }
}

fn to_rect(r: &LRect) -> Rect {
    Rect::from_min_size(
        Pos2::new(r.x as f32, r.y as f32),
        egui::vec2(r.w as f32, r.h as f32),
    )
}
