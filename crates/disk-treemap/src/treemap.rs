//! Central panel: zoomable nested treemap.

use crate::app::{key, Action, Selection};
use crate::blur::{Backdrop, Scene, SLOT_TOOLTIP};
use crate::{style, tree};
use dtm_core::{format, DirNode};
use dtm_layout::{hit_test, layout, NestedOptions, Rect as LRect, Tile, TileKind};
use eframe::egui::{
    self, Align2, Color32, FontId, Id, LayerId, Order, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Folder and file names are shown this many levels below the focused folder; deeper tiles are
/// drawn without labels.
const LABEL_DEPTH: u16 = 2;
/// Each tile is drawn this much inside its layout rectangle, leaving a gap between neighbours.
const INSET: f32 = 1.0;

#[derive(Default)]
pub struct TreemapView {
    tiles: Vec<Tile>,
    key: (usize, [i32; 4]),
    built_at: Option<Instant>,
    built_final: bool,
    context_tile: Option<usize>,
    /// Bumped on every relayout, so the blur copy knows when to rebuild.
    layout_gen: u64,
    /// The tiles as plain rectangles for the panels' blurred backgrounds, and what it was built
    /// from: (layout_gen, dark mode, tile colours).
    scene: Arc<Scene>,
    scene_key: Option<(u64, bool, style::TileColors)>,
}

impl TreemapView {
    pub fn invalidate(&mut self) {
        self.tiles.clear();
        self.built_at = None;
        self.built_final = false;
        self.key = (0, [0; 4]);
        self.context_tile = None;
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
            header: 20.0,
            padding: 3.0,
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
        self.layout_gen += 1;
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

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        focus: &Arc<DirNode>,
        finished: bool,
        selection: Option<&Selection>,
        backdrop_radius: Option<f32>,
        gpu_fade: Option<f32>,
        actions: &mut Vec<Action>,
    ) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        self.relayout(focus, rect, finished);
        let v = ui.visuals().clone();
        self.update_scene(rect, &v);
        let painter = ui.painter_at(rect);
        // On a see-through window the tiles are painted solid and then faded together on the
        // GPU (`gpu_fade`), so overlapping tiles don't add up to something more opaque. Labels
        // and outlines go on top, solid. Without the GPU renderer each fill is translucent.
        let gpu_fade = gpu_fade.filter(|a| *a < 1.0);
        let fill = |c: Color32| {
            if gpu_fade.is_some() {
                c
            } else {
                style::see_through(c)
            }
        };
        painter.rect_filled(rect, 0.0, fill(v.extreme_bg_color));
        let fills_idx = painter.add(Shape::Noop);
        let fade_idx = painter.add(Shape::Noop);
        let mut fills = Vec::with_capacity(self.tiles.len());

        let label_font = FontId::proportional(11.5);
        let header_font = FontId::proportional(12.0);
        let border = style::folder_border(&v);
        for t in self.tiles.iter().skip(1) {
            let r = to_rect(&t.rect);
            if r.width() < 0.5 || r.height() < 0.5 {
                continue;
            }
            let pr = inset(r);
            let labelled = t.depth <= LABEL_DEPTH;
            match &t.kind {
                TileKind::Dir(_) => {
                    let radius = if t.header > 0.0 { 5.0 } else { 3.0 };
                    fills.push(Shape::rect_filled(
                        pr,
                        corner(pr, radius),
                        fill(tile_fill(&v, t)),
                    ));
                    if t.header > 0.0 && pr.width() > 30.0 {
                        let hr = Rect::from_min_size(
                            pr.min,
                            egui::vec2(pr.width(), t.header as f32 - INSET),
                        );
                        let clip = painter.with_clip_rect(hr.shrink2(egui::vec2(4.0, 0.0)));
                        let name = clip.layout_no_wrap(
                            t.name.to_string(),
                            header_font.clone(),
                            v.text_color(),
                        );
                        let pos = hr.left_center() + egui::vec2(7.0, -name.size().y / 2.0);
                        let name_w = name.size().x;
                        clip.galley(pos, name, v.text_color());
                        clip.text(
                            egui::pos2(pos.x + name_w + 7.0, hr.center().y),
                            Align2::LEFT_CENTER,
                            format::bytes(t.size),
                            header_font.clone(),
                            v.weak_text_color(),
                        );
                    }
                }
                TileKind::File(cat) => {
                    fills.push(Shape::rect_filled(
                        pr,
                        corner(pr, 3.0),
                        fill(tile_fill(&v, t)),
                    ));
                    if labelled && pr.width() > 40.0 && pr.height() > 15.0 {
                        let ink = style::category_text(&v, *cat);
                        let clip = painter.with_clip_rect(pr.shrink(2.0));
                        clip.text(
                            pr.min + egui::vec2(5.0, 3.0),
                            Align2::LEFT_TOP,
                            &*t.name,
                            label_font.clone(),
                            ink,
                        );
                        if pr.height() > 34.0 {
                            clip.text(
                                pr.min + egui::vec2(5.0, 18.0),
                                Align2::LEFT_TOP,
                                format::bytes(t.size),
                                label_font.clone(),
                                ink.gamma_multiply(0.75),
                            );
                        }
                    }
                }
                TileKind::Small { count, category } => {
                    let ink = match category {
                        // Pick the ink against the colour actually painted, which is
                        // blended toward the background.
                        Some(_) => style::ink_on(tile_fill(&v, t)),
                        None => v.weak_text_color(),
                    };
                    fills.push(Shape::rect_filled(
                        pr,
                        corner(pr, 3.0),
                        fill(tile_fill(&v, t)),
                    ));
                    if labelled && pr.width() > 70.0 && pr.height() > 16.0 {
                        painter.with_clip_rect(pr.shrink(2.0)).text(
                            pr.center(),
                            Align2::CENTER_CENTER,
                            format!("{} small items", format::count(*count as u64)),
                            label_font.clone(),
                            ink,
                        );
                    }
                }
            }
        }
        painter.set(fills_idx, Shape::Vec(fills));
        if let Some(a) = gpu_fade {
            painter.set(fade_idx, crate::blur::fade(rect, a));
        }
        // Labelled folders (the top levels) get a faint outline, so the groups stay readable.
        for t in self.tiles.iter().skip(1).filter(|t| t.header > 0.0) {
            let pr = inset(to_rect(&t.rect));
            painter.rect_stroke(
                pr,
                corner(pr, 5.0),
                Stroke::new(1.0, border.gamma_multiply(0.6)),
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
                let pr = inset(to_rect(&self.tiles[i].rect));
                painter.rect_stroke(
                    pr,
                    corner(pr, 3.0),
                    Stroke::new(2.0, style::accent(&v)),
                    StrokeKind::Outside,
                );
            }
        }

        // Hover: outline the tile and show a floating label next to the pointer.
        if let Some((i, pos)) = resp.hover_pos().and_then(|p| Some((self.hit(p)?, p))) {
            let t = &self.tiles[i];
            let outline = if v.dark_mode {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            let pr = inset(to_rect(&t.rect));
            painter.rect_stroke(
                pr,
                corner(pr, 3.0),
                Stroke::new(1.5, outline),
                StrokeKind::Inside,
            );
            let (title, kind) = match &t.kind {
                TileKind::Dir(_) => (t.name.to_string(), "Folder"),
                TileKind::File(cat) => (t.name.to_string(), cat.label()),
                TileKind::Small { count, .. } => (
                    format!("{} small items", format::count(*count as u64)),
                    "Too small to show",
                ),
            };
            let mut detail = format!("{} · {}", format::bytes(t.size), kind);
            if let Some(p) = self.parent_dir(i) {
                detail += &format!(
                    " · {} of {}",
                    format::percent(t.size, p.size()),
                    p.name.trim_end_matches('\\')
                );
            }
            let backdrop = backdrop_radius.map(|r| self.backdrop(ui.ctx(), r));
            tooltip(ui.ctx(), rect, pos, &title, &detail, backdrop.as_ref());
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
                tree::rescan_item(ui, d, actions);
            }
            tree::context_menu(ui, self.tile_path(i), actions);
        });
    }

    /// What the floating panels need to draw the treemap blurred behind them.
    /// The blurred treemap for frosted shapes, from the main window's `ctx`.
    pub fn backdrop(&self, ctx: &egui::Context, radius: f32) -> Backdrop {
        let size = ctx.content_rect().size();
        let origin = ctx
            .input(|i| i.viewport().inner_rect)
            .map_or(egui::Pos2::ZERO, |r| r.min);
        Backdrop {
            scene: self.scene.clone(),
            radius,
            frame: ctx.cumulative_frame_nr(),
            window: Rect::from_min_size(origin, size),
            pixels_per_point: ctx.pixels_per_point(),
        }
    }

    fn update_scene(&mut self, rect: Rect, v: &egui::Visuals) {
        let k = (self.layout_gen, v.dark_mode, style::tile_colors());
        if self.scene_key == Some(k) {
            return;
        }
        self.scene_key = Some(k);
        let mut scene = Scene {
            version: self.scene.version + 1,
            instances: Vec::with_capacity(self.tiles.len() * crate::blur::INSTANCE_BYTES),
        };
        // The window's own background first, so the parts of a floating panel over the toolbar or
        // the docked panels blur to their colour rather than to black.
        scene.push(
            Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(16384.0, 16384.0)),
            v.panel_fill,
        );
        scene.push(rect, v.extreme_bg_color);
        for t in self.tiles.iter().skip(1) {
            let r = to_rect(&t.rect);
            if r.width() >= 0.5 && r.height() >= 0.5 {
                scene.push(inset(r), tile_fill(v, t));
            }
        }
        self.scene = Arc::new(scene);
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

fn inset(r: Rect) -> Rect {
    if r.width() > 4.0 * INSET && r.height() > 4.0 * INSET {
        r.shrink(INSET)
    } else {
        r
    }
}

/// Corner radius for a tile: `radius`, or square corners when the tile is too small to round.
fn corner(r: Rect, radius: f32) -> f32 {
    if r.width().min(r.height()) > radius * 4.0 {
        radius
    } else {
        0.0
    }
}

/// Fill colour of a tile.
fn tile_fill(v: &egui::Visuals, t: &Tile) -> Color32 {
    match &t.kind {
        TileKind::Dir(_) => style::folder_fill(v, t.depth),
        TileKind::File(cat) => style::category_fill(v, *cat),
        TileKind::Small {
            category: Some(c), ..
        } => style::lerp(style::category_fill(v, *c), v.extreme_bg_color, 0.35),
        TileKind::Small { category: None, .. } => style::small_items(v),
    }
}

/// A frosted label near the pointer, kept inside `bounds`.
fn tooltip(
    ctx: &egui::Context,
    bounds: Rect,
    pointer: Pos2,
    title: &str,
    detail: &str,
    backdrop: Option<&Backdrop>,
) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("treemap-tooltip")));
    let v = ctx.global_style().visuals.clone();
    let title = painter.layout_no_wrap(
        title.to_owned(),
        FontId::proportional(13.0),
        v.strong_text_color(),
    );
    let detail = painter.layout_no_wrap(
        detail.to_owned(),
        FontId::proportional(12.0),
        v.weak_text_color(),
    );
    let pad = egui::vec2(11.0, 8.0);
    let size = egui::vec2(
        title.size().x.max(detail.size().x),
        title.size().y + 2.0 + detail.size().y,
    ) + pad * 2.0;
    let mut min = pointer + egui::vec2(16.0, 18.0);
    if min.x + size.x > bounds.right() {
        min.x = pointer.x - 12.0 - size.x;
    }
    if min.y + size.y > bounds.bottom() {
        min.y = pointer.y - 12.0 - size.y;
    }
    let r = Rect::from_min_size(min, size);
    painter.add(
        egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(if v.dark_mode { 110 } else { 40 }),
        }
        .as_shape(r, 8.0),
    );
    // With a backdrop, the tint is blended into it (see `Backdrop::shape`).
    let fill = match backdrop {
        Some(b) => {
            painter.add(b.shape(r, 8.0, SLOT_TOOLTIP, style::glass_fill(&v)));
            Color32::TRANSPARENT
        }
        None => style::glass_fill(&v),
    };
    painter.rect(r, 8.0, fill, style::glass_stroke(&v), StrokeKind::Inside);
    let title_h = title.size().y;
    painter.galley(r.min + pad, title, v.strong_text_color());
    painter.galley(
        r.min + pad + egui::vec2(0.0, title_h + 2.0),
        detail,
        v.weak_text_color(),
    );
}
