//! Left panel: folder tree, expanded one level at a time, sorted by size.

use crate::app::{key, Action, Selection};
use crate::style;
use dtm_core::{format, Category, DirNode, DirState};
use eframe::egui::{self, Align2, FontId, Rect, Sense, Stroke, StrokeKind};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Whether "Rescan this folder" is offered: not while a scan is running. Set each frame.
static CAN_RESCAN: AtomicBool = AtomicBool::new(false);

pub fn set_can_rescan(can: bool) {
    CAN_RESCAN.store(can, Ordering::Relaxed);
}

const ROW_H: f32 = 22.0;
const INDENT: f32 = 14.0;
const MAX_FILES: usize = 500;

enum Kind {
    Dir(Arc<DirNode>),
    File {
        parent: Arc<DirNode>,
        name: Box<str>,
        size: u64,
    },
    More {
        count: usize,
    },
}

struct Row {
    open: bool,
    depth: usize,
    parent_size: u64,
    kind: Kind,
}

fn build(
    node: &Arc<DirNode>,
    depth: usize,
    parent_size: u64,
    expanded: &HashSet<usize>,
    rows: &mut Vec<Row>,
) {
    let open = expanded.contains(&key(node));
    rows.push(Row {
        open,
        depth,
        parent_size,
        kind: Kind::Dir(node.clone()),
    });
    if !open {
        return;
    }
    let size = node.size();
    for c in node.sorted_children() {
        build(&c, depth + 1, size, expanded, rows);
    }
    let files = node.sorted_files();
    let extra = files.len().saturating_sub(MAX_FILES);
    for f in files.into_iter().take(MAX_FILES) {
        rows.push(Row {
            open: false,
            depth: depth + 1,
            parent_size: size,
            kind: Kind::File {
                parent: node.clone(),
                name: f.name,
                size: f.size,
            },
        });
    }
    if extra > 0 {
        rows.push(Row {
            open: false,
            depth: depth + 1,
            parent_size: size,
            kind: Kind::More { count: extra },
        });
    }
}

pub fn show(
    ui: &mut egui::Ui,
    root: &Arc<DirNode>,
    expanded: &HashSet<usize>,
    selection: Option<&Selection>,
    reveal: bool,
    actions: &mut Vec<Action>,
) {
    let mut rows = Vec::new();
    build(root, 0, root.size(), expanded, &mut rows);

    // Column header.
    let (hdr, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::hover());
    let weak = ui.visuals().weak_text_color();
    let p = ui.painter();
    p.text(
        hdr.left_center() + egui::vec2(6.0, 0.0),
        Align2::LEFT_CENTER,
        "Name",
        FontId::proportional(12.0),
        weak,
    );
    p.text(
        hdr.right_center() - egui::vec2(56.0, 0.0),
        Align2::RIGHT_CENTER,
        "Size",
        FontId::proportional(12.0),
        weak,
    );
    p.text(
        hdr.right_center() - egui::vec2(6.0, 0.0),
        Align2::RIGHT_CENTER,
        "%",
        FontId::proportional(12.0),
        weak,
    );

    let selected_index = selection.and_then(|s| {
        rows.iter().position(|r| match &r.kind {
            Kind::Dir(d) => s.is_dir(d),
            Kind::File { parent, name, .. } => s.is_file(parent, name),
            Kind::More { .. } => false,
        })
    });

    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    if reveal {
        if let Some(i) = selected_index {
            let viewport_h = ui.available_height();
            area = area.vertical_scroll_offset((i as f32 * ROW_H - viewport_h / 2.0).max(0.0));
        }
    }
    area.show_rows(ui, ROW_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for i in range {
            row_ui(ui, &rows[i], selected_index == Some(i), actions);
        }
    });
}

fn row_ui(ui: &mut egui::Ui, row: &Row, selected: bool, actions: &mut Vec<Action>) {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::click());
    let visuals = ui.visuals().clone();
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, 3.0, visuals.selection.bg_fill);
    } else if resp.hovered() {
        painter.rect_filled(rect, 3.0, visuals.widgets.hovered.weak_bg_fill);
    }
    let text_color = if selected {
        visuals.selection.stroke.color
    } else {
        visuals.text_color()
    };

    let x0 = rect.left() + 4.0 + row.depth as f32 * INDENT;
    let arrow = Rect::from_min_size(egui::pos2(x0, rect.top()), egui::vec2(INDENT, ROW_H));
    let icon = Rect::from_center_size(
        egui::pos2(x0 + INDENT + 5.0, rect.center().y),
        egui::vec2(10.0, 10.0),
    );
    let bar_w = 40.0;
    let size_w = 72.0;
    let bar = Rect::from_min_size(
        egui::pos2(rect.right() - bar_w - 6.0, rect.center().y - 3.0),
        egui::vec2(bar_w, 6.0),
    );
    let size_right = bar.left() - 8.0;
    let name_rect = Rect::from_min_max(
        egui::pos2(icon.right() + 6.0, rect.top()),
        egui::pos2(size_right - size_w, rect.bottom()),
    );
    let font = FontId::proportional(13.0);

    let (name, size, has_children) = match &row.kind {
        Kind::Dir(d) => (
            // The scanned folder by its full path; for WSL, as `u24: /home/me`.
            if d.is_root() {
                crate::wsl::display(&d.path())
            } else {
                d.name.to_string()
            },
            Some(d.size()),
            d.dir_count() > 0 || !d.files().is_empty(),
        ),
        Kind::File { name, size, .. } => (name.to_string(), Some(*size), false),
        Kind::More { count } => (
            format!("{} more files…", format::count(*count as u64)),
            None,
            false,
        ),
    };

    match &row.kind {
        Kind::Dir(_) => {
            if has_children {
                let glyph = if row.open { "▾" } else { "▸" };
                painter.text(
                    arrow.center(),
                    Align2::CENTER_CENTER,
                    glyph,
                    font.clone(),
                    visuals.weak_text_color(),
                );
            }
            painter.rect_filled(icon, 2.0, style::FOLDER);
        }
        Kind::File { name, .. } => {
            painter.rect_filled(
                icon,
                2.0,
                style::category_fill(&visuals, Category::from_name(name)),
            );
        }
        Kind::More { .. } => {}
    }
    let unreadable = matches!(&row.kind, Kind::Dir(d) if d.state() == DirState::Error);
    let name_color = match &row.kind {
        Kind::More { .. } => visuals.weak_text_color(),
        _ if unreadable && !selected => visuals.warn_fg_color,
        _ => text_color,
    };
    let name = if unreadable {
        format!("{name}  (no access)")
    } else {
        name
    };
    painter.with_clip_rect(name_rect).text(
        name_rect.left_center(),
        Align2::LEFT_CENTER,
        &name,
        font.clone(),
        name_color,
    );

    if let Some(size) = size {
        painter.text(
            egui::pos2(size_right, rect.center().y),
            Align2::RIGHT_CENTER,
            format::bytes(size),
            font,
            text_color,
        );
        let frac = if row.parent_size > 0 {
            size as f32 / row.parent_size as f32
        } else {
            0.0
        };
        painter.rect_filled(bar, 2.0, visuals.faint_bg_color);
        let filled = Rect::from_min_size(
            bar.min,
            egui::vec2(bar.width() * frac.clamp(0.0, 1.0), bar.height()),
        );
        painter.rect_filled(filled, 2.0, style::accent(&visuals));
        painter.rect_stroke(
            bar,
            2.0,
            Stroke::new(0.5, style::folder_border(&visuals)),
            StrokeKind::Inside,
        );
    }

    let pointer_in_arrow = resp
        .interact_pointer_pos()
        .map(|p| arrow.contains(p))
        .unwrap_or(false);
    match &row.kind {
        Kind::Dir(d) => {
            if resp.clicked() {
                if pointer_in_arrow && has_children {
                    actions.push(Action::Toggle(d.clone()));
                } else {
                    actions.push(Action::Select {
                        sel: Selection::dir(d.clone()),
                        zoom: true,
                        reveal: false,
                    });
                }
            }
            if resp.double_clicked() && has_children {
                actions.push(Action::Toggle(d.clone()));
            }
            let path = d.path();
            resp.context_menu(|ui| {
                rescan_item(ui, d, actions);
                context_menu(ui, path, actions);
            });
        }
        Kind::File { parent, name, size } => {
            let sel = Selection {
                dir: parent.clone(),
                file: Some((name.clone(), *size)),
            };
            if resp.clicked() {
                actions.push(Action::Select {
                    sel: sel.clone(),
                    zoom: false,
                    reveal: false,
                });
            }
            let path = sel.path();
            resp.context_menu(|ui| context_menu(ui, path, actions));
        }
        Kind::More { .. } => {}
    }
}

/// "Rescan this folder", for a folder's right-click menu: reads it again from disk, to bring its
/// size up to date (say, while watching it grow).
pub fn rescan_item(ui: &mut egui::Ui, dir: &Arc<DirNode>, actions: &mut Vec<Action>) {
    let r = ui
        .add_enabled(
            CAN_RESCAN.load(Ordering::Relaxed),
            egui::Button::new("Rescan this folder"),
        )
        .on_hover_text("Read this folder again, to bring its size up to date")
        .on_disabled_hover_text("Wait for the scan to finish");
    if r.clicked() {
        actions.push(Action::RescanFolder(dir.clone()));
        ui.close();
    }
    ui.separator();
}

pub fn context_menu(ui: &mut egui::Ui, path: std::path::PathBuf, actions: &mut Vec<Action>) {
    if ui.button("Open in Explorer").clicked() {
        actions.push(Action::OpenInExplorer(path.clone()));
        ui.close();
    }
    let linux = crate::wsl::parse_unc(&path).map(|(_, linux)| linux);
    if ui.button("Copy path").clicked() {
        actions.push(Action::CopyPath(path));
        ui.close();
    }
    if let Some(linux) = linux {
        if ui
            .button("Copy Linux path")
            .on_hover_text(linux.as_str())
            .clicked()
        {
            actions.push(Action::CopyText(linux));
            ui.close();
        }
    }
}
