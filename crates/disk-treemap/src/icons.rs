//! Small vector icons drawn with the painter, so they look the same whatever fonts Windows has.
//! Each icon is drawn on a 16 × 16 grid and scaled to the rectangle it is given.

use crate::style;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

#[derive(Clone, Copy)]
pub enum Icon {
    Up,
    Open,
    Rescan,
    Stop,
    Tree,
    Details,
    Explorer,
    Copy,
    ZoomIn,
    Folder,
    File,
    Warn,
    /// Six dots: "drag me".
    Grip,
    /// Two overlapping windows: "open in its own window".
    PopOut,
    /// A window with glints: "let the desktop show through".
    SeeThrough,
    /// A window split into columns: "dock the panels along the edges".
    Dock,
}

/// Paint `icon` centred in `rect`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height()) / 16.0;
    let o = rect.center() - Vec2::splat(8.0 * s);
    let pt = |x: f32, y: f32| o + egui::vec2(x * s, y * s);
    let stroke = Stroke::new((1.4 * s).max(1.0), color);
    let line = |pts: &[(f32, f32)]| {
        p.line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke);
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(
            pts.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ));
    };
    let frame = |x0: f32, y0: f32, x1: f32, y1: f32| {
        p.rect_stroke(
            Rect::from_min_max(pt(x0, y0), pt(x1, y1)),
            1.5 * s,
            stroke,
            egui::StrokeKind::Middle,
        );
    };
    match icon {
        Icon::Up => {
            line(&[(8.0, 13.0), (8.0, 3.0)]);
            line(&[(4.0, 7.0), (8.0, 3.0), (12.0, 7.0)]);
        }
        Icon::Open => {
            line(&[
                (2.0, 12.0),
                (2.0, 3.5),
                (6.0, 3.5),
                (7.5, 5.0),
                (12.5, 5.0),
                (12.5, 7.0),
            ]);
            closed(&[(2.0, 12.5), (4.0, 7.5), (15.0, 7.5), (13.0, 12.5)]);
        }
        Icon::Rescan => {
            // A clockwise arc with an arrowhead at its end.
            let (c, r) = (pt(8.0, 8.0), 5.0 * s);
            let (start, sweep) = (-50f32.to_radians(), 290f32.to_radians());
            let at = |t: f32| {
                let a = start + sweep * t;
                c + egui::vec2(a.cos(), a.sin()) * r
            };
            p.line((0..=24).map(|i| at(i as f32 / 24.0)).collect(), stroke);
            let end = at(1.0);
            let a = start + sweep;
            let dir = egui::vec2(-a.sin(), a.cos());
            arrowhead(p, end, dir, 3.2 * s, stroke);
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_min_max(pt(4.0, 4.0), pt(12.0, 12.0)),
                1.5 * s,
                color,
            );
        }
        Icon::Tree => {
            frame(2.0, 3.0, 14.0, 13.0);
            line(&[(6.0, 3.0), (6.0, 13.0)]);
        }
        Icon::Details => {
            frame(2.0, 3.0, 14.0, 13.0);
            line(&[(10.0, 3.0), (10.0, 13.0)]);
        }
        Icon::Explorer => {
            line(&[(9.0, 3.0), (13.0, 3.0), (13.0, 7.0)]);
            line(&[(13.0, 3.0), (7.0, 9.0)]);
            line(&[
                (11.0, 9.5),
                (11.0, 13.0),
                (3.0, 13.0),
                (3.0, 5.0),
                (6.5, 5.0),
            ]);
        }
        Icon::Copy => {
            frame(5.5, 5.5, 13.5, 13.5);
            line(&[(3.0, 10.5), (3.0, 3.0), (10.5, 3.0)]);
        }
        Icon::ZoomIn => {
            p.circle_stroke(pt(7.0, 7.0), 4.5 * s, stroke);
            line(&[(10.5, 10.5), (14.0, 14.0)]);
            line(&[(5.0, 7.0), (9.0, 7.0)]);
            line(&[(7.0, 5.0), (7.0, 9.0)]);
        }
        Icon::Folder => {
            closed(&[
                (2.0, 4.0),
                (6.0, 4.0),
                (7.5, 5.5),
                (14.0, 5.5),
                (14.0, 12.5),
                (2.0, 12.5),
            ]);
        }
        Icon::File => {
            closed(&[
                (4.0, 2.0),
                (9.5, 2.0),
                (12.5, 5.0),
                (12.5, 14.0),
                (4.0, 14.0),
            ]);
            line(&[(9.5, 2.0), (9.5, 5.0), (12.5, 5.0)]);
        }
        Icon::PopOut => {
            frame(2.0, 6.0, 10.0, 14.0);
            line(&[
                (6.0, 6.0),
                (6.0, 2.0),
                (14.0, 2.0),
                (14.0, 10.0),
                (10.0, 10.0),
            ]);
        }
        Icon::SeeThrough => {
            frame(2.0, 3.0, 14.0, 13.0);
            line(&[(5.0, 10.0), (9.0, 6.0)]);
            line(&[(8.0, 11.0), (11.0, 8.0)]);
        }
        Icon::Dock => {
            frame(2.0, 3.0, 14.0, 13.0);
            line(&[(6.0, 3.0), (6.0, 13.0)]);
            line(&[(10.5, 3.0), (10.5, 13.0)]);
        }
        Icon::Grip => {
            for (x, y) in [
                (6.0, 4.0),
                (10.0, 4.0),
                (6.0, 8.0),
                (10.0, 8.0),
                (6.0, 12.0),
                (10.0, 12.0),
            ] {
                p.circle_filled(pt(x, y), 1.2 * s, color);
            }
        }
        Icon::Warn => {
            closed(&[(8.0, 2.0), (14.5, 13.5), (1.5, 13.5)]);
            line(&[(8.0, 6.5), (8.0, 9.5)]);
            p.circle_filled(pt(8.0, 11.6), 0.9 * s, color);
        }
    }
}

fn arrowhead(p: &Painter, tip: Pos2, dir: Vec2, len: f32, stroke: Stroke) {
    let back = -dir.normalized() * len;
    let rot = |v: Vec2, deg: f32| {
        let (sn, cs) = deg.to_radians().sin_cos();
        egui::vec2(v.x * cs - v.y * sn, v.x * sn + v.y * cs)
    };
    p.line(
        vec![tip + rot(back, 40.0), tip, tip + rot(back, -40.0)],
        stroke,
    );
}

/// A square icon button with no frame until hovered. `selected` shows it as switched on.
pub fn button(ui: &mut Ui, icon: Icon, selected: bool, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::click());
        let v = ui.visuals();
        let accent = style::accent(v);
        if selected {
            ui.painter()
                .rect_filled(rect, 8.0, accent.gamma_multiply(0.18));
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(rect, 8.0, style::chip_fill(v, true));
        }
        let color = if !enabled {
            v.weak_text_color().gamma_multiply(0.6)
        } else if selected {
            accent
        } else {
            v.text_color()
        };
        paint(ui.painter(), rect.shrink(8.0), icon, color);
        resp
    })
    .inner
}

/// A wide button with an icon above a short label, for a row of actions.
pub fn tile_button(ui: &mut Ui, icon: Icon, label: &str, width: f32, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 54.0), Sense::click());
        let v = ui.visuals();
        ui.painter()
            .rect_filled(rect, 10.0, style::chip_fill(v, resp.hovered()));
        let color = if enabled {
            v.text_color()
        } else {
            v.weak_text_color().gamma_multiply(0.6)
        };
        let icon_rect =
            Rect::from_center_size(rect.center() - egui::vec2(0.0, 9.0), Vec2::splat(16.0));
        paint(ui.painter(), icon_rect, icon, color);
        ui.painter().text(
            rect.center() + egui::vec2(0.0, 11.0),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.5),
            color,
        );
        resp
    })
    .inner
}
