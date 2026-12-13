//! Floating panels over the treemap: the command bar, the Explorer (folder tree), the details
//! panel and the status pill. Each can be hidden; see `Cmd::ToggleTree` and friends.

use super::{
    drive_row, Action, App, Cmd, Selection, SC_DETAILS, SC_DOCK, SC_OPEN, SC_PANELS,
    SC_SEE_THROUGH, SC_TREE, SC_UP, SEE_THROUGH,
};
use crate::blur::{self, Backdrop};
use crate::icons::{self, Icon};
use crate::settings::{FloatingPanels, PanelOffsets};
use crate::{style, tree};
use dtm_core::{format, Category, DirNode, DirState};
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Id, Layout, Margin, Order, Pos2, Rect, Response,
    RichText, Sense, Vec2,
};
use std::sync::Arc;
use std::time::Instant;

/// Space between the panels and the edge of the treemap.
const EDGE: f32 = 12.0;
/// Height of the command bar, including its frame.
const BAR_H: f32 = 46.0;
const DETAILS_W: f32 = 290.0;
const TREE_MIN_W: f32 = 220.0;
/// Narrowest the treemap gets beside panels docked along the edges.
const MAP_MIN_W: f32 = 240.0;

/// The panels that float over the treemap, or in windows of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    CommandBar,
    Explorer,
    Details,
    Status,
}

impl PanelKind {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn title(self) -> &'static str {
        match self {
            PanelKind::CommandBar => "Commands",
            PanelKind::Explorer => "Explorer",
            PanelKind::Details => "Details",
            PanelKind::Status => "Status",
        }
    }

    fn min_size(self) -> Vec2 {
        match self {
            PanelKind::CommandBar | PanelKind::Status => egui::vec2(240.0, 40.0),
            PanelKind::Explorer => egui::vec2(TREE_MIN_W, 200.0),
            PanelKind::Details => egui::vec2(DETAILS_W, 200.0),
        }
    }

    fn slot(self, floating: &mut FloatingPanels) -> &mut Option<[f32; 4]> {
        match self {
            PanelKind::CommandBar => &mut floating.command_bar,
            PanelKind::Explorer => &mut floating.explorer,
            PanelKind::Details => &mut floating.details,
            PanelKind::Status => &mut floating.status,
        }
    }
}

impl App {
    /// Where a panel's own window is, if it has been moved out of the main window.
    fn floating_rect(&mut self, kind: PanelKind) -> Option<[f32; 4]> {
        *kind.slot(&mut self.settings.floating)
    }

    /// Move a panel into a window of its own. `panel` is where it is now (main-window points);
    /// `at`, if given, is where its top-left corner should go (main-window points, may be
    /// outside the window).
    fn pop_out(&mut self, ctx: &egui::Context, kind: PanelKind, panel: Rect, at: Option<Pos2>) {
        let origin = ctx
            .input(|i| i.viewport().inner_rect)
            .map(|r| r.min)
            .unwrap_or_default();
        let local = at.unwrap_or(panel.min + egui::vec2(24.0, 24.0));
        let screen = origin + local.to_vec2();
        // Room for the window's own margins around the panel's contents.
        let size = (panel.size() + egui::vec2(8.0, 8.0)).max(kind.min_size());
        *kind.slot(&mut self.settings.floating) = Some([screen.x, screen.y, size.x, size.y]);
        self.float_spawn[kind.index()] = None;
        self.settings.save();
    }

    /// Put every panel back into the main window.
    pub(super) fn dock_all(&mut self) {
        self.settings.floating = FloatingPanels::default();
        self.float_spawn = Default::default();
    }

    /// Show a panel in a native window of its own. Closing the window docks the panel again.
    fn floating_panel(
        &mut self,
        ctx: &egui::Context,
        kind: PanelKind,
        add_contents: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let Some(rect) = self.floating_rect(kind) else {
            return;
        };
        // The window is created where it was last saved; after that the OS moves it and it
        // reports back, so the builder must not change (a change would move the window back).
        let spawn = *self.float_spawn[kind.index()].get_or_insert(rect);
        let builder = egui::ViewportBuilder::default()
            .with_title(format!("{} — Disk Treemap", kind.title()))
            .with_position([spawn[0], spawn[1]])
            .with_inner_size([spawn[2], spawn[3]])
            .with_min_inner_size(kind.min_size())
            .with_transparent(SEE_THROUGH);
        let mut add_contents = Some(add_contents);
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of(("dtm-panel", kind.index())),
            builder,
            |ui, _class| {
                // Keyboard shortcuts work while a panel's window has focus too.
                let mut keys = Vec::new();
                self.shortcuts(ui.ctx(), &mut keys);
                self.viewport_cmds.extend(keys);
                let fill = style::see_through(ui.visuals().panel_fill);
                egui::CentralPanel::default()
                    .frame(egui::Frame::central_panel(ui.style()).fill(fill))
                    .show(ui, |ui| {
                        if let Some(add) = add_contents.take() {
                            add(self, ui);
                        }
                    });
                let (close, inner, outer) = ui.ctx().input(|i| {
                    let v = i.viewport();
                    (v.close_requested(), v.inner_rect, v.outer_rect)
                });
                if close {
                    *kind.slot(&mut self.settings.floating) = None;
                    self.float_spawn[kind.index()] = None;
                    self.settings.save();
                } else if let Some(r) = inner {
                    // The builder places the window by its outer frame and sizes it by its
                    // client area, so save the same.
                    let min = outer.map_or(r.min, |o| o.min);
                    let now = [min.x, min.y, r.width(), r.height()];
                    let slot = kind.slot(&mut self.settings.floating);
                    if *slot != Some(now) {
                        *slot = Some(now);
                        self.float_save_due.get_or_insert_with(Instant::now);
                    }
                }
            },
        );
    }

    /// Panels in windows of their own while nothing has been scanned yet.
    pub(super) fn floating_without_scan(&mut self, ctx: &egui::Context, cmds: &mut Vec<Cmd>) {
        let mut actions = Vec::new();
        if self.floating_rect(PanelKind::CommandBar).is_some() {
            self.floating_panel(ctx, PanelKind::CommandBar, |app, ui| {
                let crumbs_w = (ui.available_width() - 330.0).max(80.0);
                app.command_bar_contents(ui, crumbs_w, false, None, &mut actions, cmds)
            });
        }
        if !self.settings.show_tree {
            self.float_spawn[PanelKind::Explorer.index()] = None;
        } else if self.floating_rect(PanelKind::Explorer).is_some() {
            self.floating_panel(ctx, PanelKind::Explorer, |_, ui| {
                ui.weak("Nothing scanned yet.");
            });
        }
        if !self.settings.show_details {
            self.float_spawn[PanelKind::Details.index()] = None;
        } else if self.floating_rect(PanelKind::Details).is_some() {
            self.floating_panel(ctx, PanelKind::Details, |_, ui| {
                ui.weak("Nothing scanned yet.");
            });
        }
        if self.floating_rect(PanelKind::Status).is_some() {
            self.floating_panel(ctx, PanelKind::Status, |app, ui| {
                app.status_contents(ui, false, None, cmds);
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn overlays(
        &mut self,
        ctx: &egui::Context,
        map: Rect,
        root: &Arc<DirNode>,
        focus: &Arc<DirNode>,
        backdrop: Option<&Backdrop>,
        actions: &mut Vec<Action>,
        cmds: &mut Vec<Cmd>,
    ) {
        let panels_top = map.top() + EDGE + BAR_H + 10.0;
        // Docked along the edges, panels without a window of their own are in `edge_panels`.
        let over = !self.settings.dock_panels;

        if self.floating_rect(PanelKind::CommandBar).is_some() {
            self.floating_panel(ctx, PanelKind::CommandBar, |app, ui| {
                // Leave room for the buttons after the breadcrumb.
                let crumbs_w = (ui.available_width() - 330.0).max(80.0);
                app.command_bar_contents(ui, crumbs_w, false, None, actions, cmds)
            });
        } else if over {
            self.command_bar(ctx, map, backdrop, actions, cmds);
        }

        // A hidden panel's window is closed; when shown again it opens where it was saved.
        if !self.settings.show_tree {
            self.float_spawn[PanelKind::Explorer.index()] = None;
        }
        if !self.settings.show_details {
            self.float_spawn[PanelKind::Details.index()] = None;
        }

        if self.settings.show_tree {
            if self.floating_rect(PanelKind::Explorer).is_some() {
                let reveal = std::mem::take(&mut self.reveal_in_tree);
                self.floating_panel(ctx, PanelKind::Explorer, |app, ui| {
                    app.explorer_contents(ui, root, reveal, false, false, actions);
                });
            } else if over {
                self.explorer_panel(ctx, map, panels_top, root, backdrop, actions);
            }
        }

        if self.settings.show_details {
            let finished = !self.scanning();
            let totals = self.breakdown.get(focus, finished, ctx);
            let sel = self.selection.clone();
            if self.floating_rect(PanelKind::Details).is_some() {
                self.floating_panel(ctx, PanelKind::Details, |_, ui| match &sel {
                    Some(sel) => details(ui, sel, focus, totals.as_deref(), actions),
                    None => {
                        ui.weak("Nothing is selected.");
                    }
                });
            } else if let Some(sel) = sel.filter(|_| over) {
                let place = Placement {
                    default: egui::pos2(map.right() - EDGE - DETAILS_W, panels_top),
                    bounds: Rect::from_min_max(
                        egui::pos2(map.left() - DETAILS_W + 80.0, map.top()),
                        egui::pos2(map.right() - 80.0, map.bottom() - 60.0),
                    ),
                };
                let pos = place.pos(self.settings.panel_offsets.details);
                let max_h = map.bottom() - EDGE - pos.y - 10.0;
                let mut pop = false;
                let r = egui::Area::new(Id::unique("details-panel"))
                    .order(Order::Middle)
                    .fixed_pos(pos)
                    .sense(Sense::drag())
                    .constrain(false)
                    .show(ctx, |ui| {
                        let frame = style::glass_frame(ui.visuals()).inner_margin(14.0);
                        blur::glass(ui, frame, blur::SLOT_DETAILS, backdrop, |ui| {
                            ui.set_width(DETAILS_W - 30.0);
                            ui.set_max_height(max_h.max(120.0));
                            pop = corner_controls(ui);
                            details(ui, &sel, focus, totals.as_deref(), actions);
                        });
                    })
                    .response;
                if pop {
                    self.pop_out(ctx, PanelKind::Details, r.rect, None);
                } else {
                    self.drag_panel(ctx, &r, place, PanelKind::Details, |o| &mut o.details);
                }
            }
        }

        if self.floating_rect(PanelKind::Status).is_some() {
            self.floating_panel(ctx, PanelKind::Status, |app, ui| {
                app.status_contents(ui, false, None, cmds);
            });
        } else if over {
            self.status_pill(ctx, map, backdrop, cmds);
        }
    }

    /// The panels docked along the window's edges (those without windows of their own): the
    /// command bar at the top, the status at the bottom, the Explorer on the left and the
    /// details on the right. Call before the treemap's central panel.
    pub(super) fn edge_panels(
        &mut self,
        ui: &mut egui::Ui,
        root: &Arc<DirNode>,
        focus: &Arc<DirNode>,
        actions: &mut Vec<Action>,
        cmds: &mut Vec<Cmd>,
    ) {
        let ctx = ui.ctx().clone();
        let fill = style::see_through(ui.visuals().panel_fill);
        let frame = egui::Frame::side_top_panel(ui.style())
            .fill(fill)
            .inner_margin(Margin::symmetric(8, 6));

        if self.floating_rect(PanelKind::CommandBar).is_none() {
            let mut pop = false;
            let r = egui::Panel::top("edge-commands")
                .frame(frame)
                .show(ui, |ui| {
                    let crumbs_w = (ui.available_width() - 360.0).max(80.0);
                    self.command_bar_contents(ui, crumbs_w, false, Some(&mut pop), actions, cmds);
                })
                .response;
            if pop {
                self.pop_out(&ctx, PanelKind::CommandBar, r.rect, None);
            }
        }

        if self.scan.is_some() && self.floating_rect(PanelKind::Status).is_none() {
            let mut pop = false;
            let r = egui::Panel::bottom("edge-status")
                .frame(frame)
                .show(ui, |ui| {
                    self.status_contents(ui, false, Some(&mut pop), cmds)
                })
                .response;
            if pop {
                self.pop_out(&ctx, PanelKind::Status, r.rect, None);
            }
        }

        if self.settings.show_tree && self.floating_rect(PanelKind::Explorer).is_none() {
            // Leave room for the docked details panel and some treemap, whatever the saved width.
            let details_w =
                if self.settings.show_details && self.floating_rect(PanelKind::Details).is_none() {
                    DETAILS_W + 30.0
                } else {
                    0.0
                };
            let max_w = (ui.available_width() - details_w - MAP_MIN_W).max(TREE_MIN_W);
            let reveal = std::mem::take(&mut self.reveal_in_tree);
            let mut pop = false;
            let r = egui::Panel::left("edge-explorer")
                .frame(frame)
                .resizable(true)
                .default_size(self.settings.tree_width.min(max_w))
                .size_range(TREE_MIN_W..=max_w)
                .show(ui, |ui| {
                    pop = self.explorer_contents(ui, root, reveal, false, true, actions);
                })
                .response;
            if pop {
                self.pop_out(&ctx, PanelKind::Explorer, r.rect, None);
            } else {
                // Keep the width it was dragged to, for next time.
                let w = r.rect.width().round();
                if (w - self.settings.tree_width).abs() >= 1.0
                    && !ctx.input(|i| i.pointer.any_down())
                {
                    self.settings.tree_width = w;
                    self.settings.save();
                }
            }
        }

        if self.settings.show_details && self.floating_rect(PanelKind::Details).is_none() {
            let finished = !self.scanning();
            let totals = self.breakdown.get(focus, finished, &ctx);
            let sel = self.selection.clone();
            let mut pop = false;
            let r = egui::Panel::right("edge-details")
                .frame(frame.inner_margin(12.0))
                .exact_size(DETAILS_W)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Details").strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            pop = pop_out_button(ui);
                        });
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .id_salt("edge-details-scroll")
                        .show(ui, |ui| match &sel {
                            Some(sel) => details(ui, sel, focus, totals.as_deref(), actions),
                            None => {
                                ui.weak("Nothing is selected.");
                            }
                        });
                })
                .response;
            if pop {
                self.pop_out(&ctx, PanelKind::Details, r.rect, None);
            }
        }
    }

    fn command_bar(
        &mut self,
        ctx: &egui::Context,
        map: Rect,
        backdrop: Option<&Backdrop>,
        actions: &mut Vec<Action>,
        cmds: &mut Vec<Cmd>,
    ) {
        let crumbs_w = (map.width() * 0.45 - 260.0).clamp(120.0, 520.0);
        let place = Placement {
            default: egui::pos2(map.center().x, map.top() + EDGE),
            bounds: map
                .shrink2(egui::vec2(100.0, 0.0))
                .with_max_y(map.bottom() - 50.0),
        };
        let pos = place.pos(self.settings.panel_offsets.command_bar);
        let mut pop = false;
        let r = egui::Area::new(Id::unique("command-bar"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos)
            .sense(Sense::drag())
            .constrain(false)
            .show(ctx, |ui| {
                let frame = style::glass_frame(ui.visuals())
                    .corner_radius(14.0)
                    .inner_margin(Margin::symmetric(6, 6));
                blur::glass(ui, frame, blur::SLOT_COMMAND_BAR, backdrop, |ui| {
                    self.command_bar_contents(ui, crumbs_w, true, Some(&mut pop), actions, cmds);
                });
            })
            .response;
        if pop {
            self.pop_out(ctx, PanelKind::CommandBar, r.rect, None);
        } else {
            self.drag_panel(ctx, &r, place, PanelKind::CommandBar, |o| {
                &mut o.command_bar
            });
        }
    }

    /// The command bar's buttons, after a drag grip if `grip`. `pop`, if given, gets an "own
    /// window" button and is set when it is clicked.
    fn command_bar_contents(
        &mut self,
        ui: &mut egui::Ui,
        crumbs_w: f32,
        grip: bool,
        pop: Option<&mut bool>,
        actions: &mut Vec<Action>,
        cmds: &mut Vec<Cmd>,
    ) {
        let ctx = ui.ctx().clone();
        let can_up = self.focus_parent().is_some();
        let scanning = self.scanning();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding = egui::vec2(8.0, 6.0);
            if grip {
                self::grip(ui);
            }
            self.drive_picker(ui, cmds);
            ui.separator();
            let r = icons::button(ui, Icon::Up, false, can_up).on_hover_text(format!(
                "Up one level ({} or Backspace)",
                ctx.format_shortcut(&SC_UP)
            ));
            if r.clicked() {
                cmds.push(Cmd::Up);
            }
            self.breadcrumb(ui, crumbs_w, actions);
            ui.separator();
            let r = icons::button(ui, Icon::Open, false, true)
                .on_hover_text(format!("Open folder… ({})", ctx.format_shortcut(&SC_OPEN)));
            if r.clicked() {
                cmds.push(Cmd::OpenFolder);
            }
            if scanning {
                let r = icons::button(ui, Icon::Stop, false, true)
                    .on_hover_text("Stop the scan; what's been read so far stays");
                if r.clicked() {
                    cmds.push(Cmd::Cancel);
                }
            } else if icons::button(ui, Icon::Rescan, false, true)
                .on_hover_text("Scan again (F5)")
                .clicked()
            {
                cmds.push(Cmd::Rescan);
            }
            ui.separator();
            let r = icons::button(ui, Icon::Tree, self.settings.show_tree, true).on_hover_text(
                format!(
                    "Explorer panel ({})\nHide or show all panels: {}",
                    ctx.format_shortcut(&SC_TREE),
                    ctx.format_shortcut(&SC_PANELS)
                ),
            );
            if r.clicked() {
                cmds.push(Cmd::ToggleTree);
            }
            let r = icons::button(ui, Icon::Details, self.settings.show_details, true)
                .on_hover_text(format!(
                    "Details panel ({})\nHide or show all panels: {}",
                    ctx.format_shortcut(&SC_DETAILS),
                    ctx.format_shortcut(&SC_PANELS)
                ));
            if r.clicked() {
                cmds.push(Cmd::ToggleDetails);
            }
            ui.separator();
            let r = icons::button(ui, Icon::Dock, self.settings.dock_panels, true).on_hover_text(
                format!(
                    "Dock the panels along the window's edges ({})",
                    ctx.format_shortcut(&SC_DOCK)
                ),
            );
            if r.clicked() {
                cmds.push(Cmd::ToggleDock);
            }
            if SEE_THROUGH {
                let r = icons::button(ui, Icon::SeeThrough, self.settings.see_through, true)
                    .on_hover_text(format!(
                        "Let the desktop show through the window ({})\nHow much: Settings",
                        ctx.format_shortcut(&SC_SEE_THROUGH)
                    ));
                if r.clicked() {
                    cmds.push(Cmd::ToggleSeeThrough);
                }
            }
            if let Some(pop) = pop {
                *pop |= pop_out_button(ui);
            }
        });
    }

    /// Move a panel by the amount its background was dragged, and save once the drag ends. The
    /// drag starts from where the panel is shown and the result is clamped, so dragging past an
    /// edge never builds up a hidden overshoot. Released outside the main window, the panel
    /// moves into a window of its own there.
    fn drag_panel(
        &mut self,
        ctx: &egui::Context,
        r: &Response,
        place: Placement,
        kind: PanelKind,
        which: impl Fn(&mut PanelOffsets) -> &mut [f32; 2],
    ) {
        if r.drag_started() {
            // The press position is gone by the time the drag stops, so keep the grab point.
            self.drag_grab = ctx
                .input(|i| i.pointer.press_origin())
                .map(|o| o - r.rect.min);
        }
        if r.dragged() {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
            let o = which(&mut self.settings.panel_offsets);
            let moved = place.pos(*o) + r.drag_delta();
            *o = place.offset_of(moved);
        } else if r.hovered() {
            ctx.set_cursor_icon(CursorIcon::Grab);
        }
        if r.drag_stopped() {
            let grab = self.drag_grab.take().unwrap_or_default();
            let pointer = ctx.input(|i| i.pointer.latest_pos());
            match pointer {
                Some(p) if !ctx.content_rect().shrink(2.0).contains(p) => {
                    // Keep the point that was grabbed under the pointer.
                    self.pop_out(ctx, kind, r.rect, Some(p - grab));
                }
                _ => self.settings.save(),
            }
        }
    }

    fn drive_picker(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        let current = self
            .root
            .as_ref()
            .and_then(|r| crate::drives::holding(self.drives.get(), &r.path()).map(|d| d.letter()))
            .unwrap_or_else(|| "Drive".into());
        egui::ComboBox::from_id_salt("drive")
            .selected_text(RichText::new(current).strong())
            .width(56.0)
            .height(480.0)
            .show_ui(ui, |ui| {
                ui.set_min_width(330.0);
                for d in self.drives.get().to_vec() {
                    if drive_row(ui, &d, 330.0).clicked() {
                        cmds.push(Cmd::Scan(d.root.clone()));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Scan a drive");
    }

    fn explorer_panel(
        &mut self,
        ctx: &egui::Context,
        map: Rect,
        top: f32,
        root: &Arc<DirNode>,
        backdrop: Option<&Backdrop>,
        actions: &mut Vec<Action>,
    ) {
        let max_w = (map.width() * 0.45).max(TREE_MIN_W);
        let w = self.settings.tree_width.clamp(TREE_MIN_W, max_w);
        // It keeps reaching down to the bottom edge, so dragging it down makes it shorter.
        let place = Placement {
            default: egui::pos2(map.left() + EDGE, top),
            bounds: Rect::from_min_max(
                egui::pos2(map.left() - w + 80.0, map.top()),
                egui::pos2(map.right() - 80.0, map.bottom() - EDGE - 160.0),
            ),
        };
        let pos = place.pos(self.settings.panel_offsets.explorer);
        let rect = Rect::from_min_max(pos, egui::pos2(pos.x + w, map.bottom() - EDGE));
        if rect.height() < 120.0 {
            return;
        }
        let margin = Margin {
            left: 6,
            right: 6,
            top: 10,
            bottom: 6,
        };
        // Frame margins plus its 1-point stroke on each side.
        let inner = rect.size() - margin.sum() - egui::vec2(2.0, 2.0);
        let reveal = std::mem::take(&mut self.reveal_in_tree);
        let mut new_width = None;
        let mut pop = false;
        let area = egui::Area::new(Id::unique("explorer-panel"))
            .order(Order::Middle)
            .fixed_pos(rect.min)
            .sense(Sense::drag())
            .constrain(false)
            .show(ctx, |ui| {
                let frame = style::glass_frame(ui.visuals()).inner_margin(margin);
                blur::glass(ui, frame, blur::SLOT_EXPLORER, backdrop, |ui| {
                    ui.set_min_size(inner);
                    ui.set_max_size(inner);
                    pop = self.explorer_contents(ui, root, reveal, true, true, actions);
                });
                // Drag the right edge to resize.
                let handle = Rect::from_min_max(
                    egui::pos2(rect.right() - 5.0, rect.top() + 14.0),
                    egui::pos2(rect.right(), rect.bottom() - 14.0),
                );
                let r = ui.interact(handle, Id::unique("explorer-resize"), Sense::drag());
                if r.hovered() || r.dragged() {
                    ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
                if r.dragged() {
                    new_width = Some((w + r.drag_delta().x).clamp(TREE_MIN_W, max_w));
                }
                if r.drag_stopped() {
                    new_width = Some(w);
                }
            });
        if pop {
            self.pop_out(ctx, PanelKind::Explorer, area.response.rect, None);
            return;
        }
        self.drag_panel(ctx, &area.response, place, PanelKind::Explorer, |o| {
            &mut o.explorer
        });
        if let Some(nw) = new_width {
            self.settings.tree_width = nw;
            if !ctx.input(|i| i.pointer.any_down()) {
                self.settings.save();
            }
        }
    }

    /// The Explorer's header and folder tree, with a drag grip if `grip` and an "own window"
    /// button if `pop_button`. Returns true if that button was clicked.
    fn explorer_contents(
        &mut self,
        ui: &mut egui::Ui,
        root: &Arc<DirNode>,
        reveal: bool,
        grip: bool,
        pop_button: bool,
        actions: &mut Vec<Action>,
    ) -> bool {
        let mut pop = false;
        ui.horizontal(|ui| {
            if grip {
                self::grip(ui);
            } else {
                ui.add_space(6.0);
            }
            ui.label(RichText::new("Explorer").strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pop_button {
                    pop = pop_out_button(ui);
                }
                ui.add_space(6.0);
                ui.weak(format::bytes(root.size()));
            });
        });
        ui.add_space(4.0);
        tree::show(
            ui,
            root,
            &self.expanded,
            self.selection.as_ref(),
            reveal,
            actions,
        );
        pop
    }

    fn status_pill(
        &mut self,
        ctx: &egui::Context,
        map: Rect,
        backdrop: Option<&Backdrop>,
        cmds: &mut Vec<Cmd>,
    ) {
        if self.scan.is_none() || self.root.is_none() {
            return;
        }
        let place = Placement {
            default: egui::pos2(map.center().x, map.bottom() - EDGE),
            bounds: map
                .shrink2(egui::vec2(100.0, 0.0))
                .with_min_y(map.top() + 50.0),
        };
        let pos = place.pos(self.settings.panel_offsets.status);
        let mut pop = false;
        let r = egui::Area::new(Id::unique("status-pill"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos)
            .sense(Sense::drag())
            .constrain(false)
            .show(ctx, |ui| {
                let frame = style::glass_frame(ui.visuals()).inner_margin(Margin::symmetric(12, 6));
                blur::glass(ui, frame, blur::SLOT_STATUS, backdrop, |ui| {
                    self.status_contents(ui, true, Some(&mut pop), cmds);
                });
            })
            .response;
        if pop {
            self.pop_out(ctx, PanelKind::Status, r.rect, None);
        } else {
            self.drag_panel(ctx, &r, place, PanelKind::Status, |o| &mut o.status);
        }
    }

    /// Scan state, totals and the unreadable-items button, after a drag grip if `grip`. `pop`, if
    /// given, gets an "own window" button and is set when it is clicked.
    fn status_contents(
        &self,
        ui: &mut egui::Ui,
        grip: bool,
        pop: Option<&mut bool>,
        cmds: &mut Vec<Cmd>,
    ) {
        let (Some(scan), Some(root)) = (&self.scan, &self.root) else {
            ui.weak("Nothing scanned yet.");
            return;
        };
        let p = scan.progress();
        ui.horizontal(|ui| {
            if grip {
                self::grip(ui);
            }
            let secs = p.elapsed.as_secs_f32();
            let state = if !p.finished {
                ui.add(egui::Spinner::new().size(12.0));
                format!("Scanning… {secs:.1} s · {} threads", p.threads)
            } else {
                let (dot, text) = if p.cancelled {
                    (
                        Color32::from_rgb(0xF5, 0xB0, 0x40),
                        format!("Stopped after {secs:.1} s"),
                    )
                } else {
                    (
                        Color32::from_rgb(0x4A, 0xDE, 0x80),
                        format!("Scanned in {secs:.1} s · {} threads", p.threads),
                    )
                };
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, dot);
                text
            };
            ui.label(state);
            ui.separator();
            ui.label(format!(
                "{} files · {} folders · {}",
                format::count(root.file_count()),
                format::count(root.dir_count()),
                format::bytes(root.size())
            ));
            if p.errors > 0 {
                ui.separator();
                let warn = ui.visuals().warn_fg_color;
                let (ir, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
                icons::paint(ui.painter(), ir, Icon::Warn, warn);
                let r = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{} unreadable", format::count(p.errors)))
                                .color(warn),
                        )
                        .fill(warn.gamma_multiply(0.14))
                        .corner_radius(8.0),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(
                        "Some folders couldn't be read, so their size isn't counted.\nClick to see which ones.",
                    );
                if r.clicked() {
                    cmds.push(Cmd::ShowErrors);
                }
            }
            if let Some(e) = &self.error {
                ui.separator();
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            if let Some(pop) = pop {
                *pop |= pop_out_button(ui);
            }
        });
    }
}

/// The small "open in its own window" button on a docked panel.
fn pop_out_button(ui: &mut egui::Ui) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
    let v = ui.visuals();
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, 6.0, style::chip_fill(v, true));
    }
    icons::paint(
        ui.painter(),
        rect.shrink(4.0),
        Icon::PopOut,
        v.weak_text_color(),
    );
    resp.on_hover_text("Open in its own window. Drag a panel out of the window to do the same.")
        .clicked()
}

/// The grip and the "own window" button, floated in the top-right corner of the details panel
/// without taking space. Returns true if the button was clicked.
fn corner_controls(ui: &mut egui::Ui) -> bool {
    let r = ui.max_rect();
    let button = Rect::from_min_size(
        egui::pos2(r.right() - 20.0, r.top() - 8.0),
        egui::vec2(22.0, 22.0),
    );
    let resp = ui.interact(button, Id::unique("details-pop-out"), Sense::click());
    let v = ui.visuals();
    if resp.hovered() {
        ui.painter()
            .rect_filled(button, 6.0, style::chip_fill(v, true));
    }
    icons::paint(
        ui.painter(),
        button.shrink(4.0),
        Icon::PopOut,
        v.weak_text_color(),
    );
    let grip_rect = Rect::from_min_size(
        egui::pos2(button.left() - 16.0, button.top() + 4.0),
        egui::vec2(14.0, 14.0),
    );
    icons::paint(
        ui.painter(),
        grip_rect,
        Icon::Grip,
        v.weak_text_color().gamma_multiply(0.7),
    );
    resp.on_hover_text("Open in its own window. Drag a panel out of the window to do the same.")
        .clicked()
}

/// Where a panel may go: its default position, and the area its anchor is kept inside so it
/// can't be lost.
#[derive(Clone, Copy)]
struct Placement {
    default: Pos2,
    bounds: Rect,
}

impl Placement {
    /// The panel's position for a saved offset from the default, clamped to the bounds.
    fn pos(&self, offset: [f32; 2]) -> Pos2 {
        self.clamp(self.default + Vec2::new(offset[0], offset[1]))
    }

    /// The offset that puts the panel at `p`, clamped to the bounds.
    fn offset_of(&self, p: Pos2) -> [f32; 2] {
        let d = self.clamp(p) - self.default;
        [d.x, d.y]
    }

    fn clamp(&self, p: Pos2) -> Pos2 {
        let b = self.bounds;
        egui::pos2(
            p.x.clamp(b.left(), b.right().max(b.left())),
            p.y.clamp(b.top(), b.bottom().max(b.top())),
        )
    }
}

/// The "drag me" dots, at the start of a panel's row.
fn grip(ui: &mut egui::Ui) {
    let color = ui.visuals().weak_text_color().gamma_multiply(0.7);
    let (ir, _) = ui.allocate_exact_size(egui::vec2(12.0, 16.0), Sense::hover());
    icons::paint(ui.painter(), ir, Icon::Grip, color);
}

/// Contents of the details panel: what is selected, how big it is, actions, and the mix of file
/// types in the focused folder.
fn details(
    ui: &mut egui::Ui,
    sel: &Selection,
    focus: &Arc<DirNode>,
    totals: Option<&[(Category, u64)]>,
    actions: &mut Vec<Action>,
) {
    let v = ui.visuals().clone();
    let path = sel.path();
    let (name, size, parent, kind, color, ink, icon) = match &sel.file {
        Some((name, size)) => {
            let cat = Category::from_name(name);
            (
                name.to_string(),
                *size,
                Some(sel.dir.clone()),
                cat.label(),
                style::category_fill(&v, cat),
                style::category_text(&v, cat),
                Icon::File,
            )
        }
        None => (
            sel.dir.name.to_string(),
            sel.dir.size(),
            sel.dir.parent(),
            if sel.dir.state() == DirState::Error {
                "Folder · couldn't be read"
            } else {
                "Folder"
            },
            style::FOLDER,
            style::FOLDER_INK,
            Icon::Folder,
        ),
    };

    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::hover());
        ui.painter().rect_filled(r, 9.0, color);
        icons::paint(ui.painter(), r.shrink(9.0), icon, ink);
        ui.vertical(|ui| {
            ui.add(egui::Label::new(RichText::new(&name).strong().size(15.0)).truncate())
                .on_hover_text(path.display().to_string());
            let kind_line = match &parent {
                Some(p) => format!("{kind} · in {}", short_name(p)),
                None => kind.to_string(),
            };
            ui.add(egui::Label::new(RichText::new(kind_line).weak()).truncate());
        });
    });
    ui.add_space(10.0);
    ui.label(RichText::new(format::bytes(size)).size(28.0).strong());

    if let Some(p) = &parent {
        ui.add_space(4.0);
        let frac = if p.size() > 0 {
            (size as f64 / p.size() as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let (bar, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
        ui.painter()
            .rect_filled(bar, 3.0, style::chip_fill(&v, true));
        ui.painter().rect_filled(
            Rect::from_min_size(bar.min, egui::vec2(bar.width() * frac, bar.height())),
            3.0,
            style::accent(&v),
        );
        ui.horizontal(|ui| {
            ui.weak(format!(
                "{} of {}",
                format::percent(size, p.size()),
                short_name(p)
            ));
            if !Arc::ptr_eq(p, focus) && !Arc::ptr_eq(&sel.dir, focus) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.weak(format!(
                        "{} of {}",
                        format::percent(size, focus.size()),
                        short_name(focus)
                    ));
                });
            }
        });
    }
    if sel.file.is_none() {
        ui.weak(format!(
            "{} files · {} folders",
            format::count(sel.dir.file_count()),
            format::count(sel.dir.dir_count())
        ));
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let gap = 6.0;
        ui.spacing_mut().item_spacing.x = gap;
        let bw = (ui.available_width() - 2.0 * gap) / 3.0;
        if icons::tile_button(ui, Icon::Explorer, "Explorer", bw, true)
            .on_hover_text("Show in File Explorer")
            .clicked()
        {
            actions.push(Action::OpenInExplorer(path.clone()));
        }
        if icons::tile_button(ui, Icon::Copy, "Copy path", bw, true)
            .on_hover_text(path.display().to_string())
            .clicked()
        {
            actions.push(Action::CopyPath(path.clone()));
        }
        // Zoom into the selected folder, or into the folder holding the selected file.
        let can_zoom = !Arc::ptr_eq(&sel.dir, focus);
        if icons::tile_button(ui, Icon::ZoomIn, "Zoom in", bw, can_zoom)
            .on_hover_text("Show this folder in the treemap")
            .clicked()
        {
            actions.push(Action::Focus(sel.dir.clone()));
        }
    });

    ui.add_space(14.0);
    ui.label(
        RichText::new(format!("BY TYPE IN {}", short_name(focus).to_uppercase()))
            .small()
            .weak(),
    );
    ui.add_space(6.0);
    let Some(totals) = totals else {
        ui.weak("Counting…");
        return;
    };
    let total: u64 = totals.iter().map(|(_, b)| b).sum();
    if total == 0 {
        ui.weak("No files yet");
        return;
    }
    // A stacked bar, then the largest types.
    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), Sense::hover());
    let mut x = bar.left();
    for (cat, b) in totals {
        let w = bar.width() * (*b as f32 / total as f32);
        ui.painter().rect_filled(
            Rect::from_min_size(egui::pos2(x, bar.top()), egui::vec2(w, bar.height())),
            0.0,
            style::category_fill(&v, *cat),
        );
        x += w;
    }
    ui.add_space(6.0);
    for (cat, b) in totals.iter().take(6) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
            ui.painter()
                .rect_filled(r, 3.0, style::category_fill(&v, *cat));
            ui.label(cat.label());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(format::percent(*b, total));
                ui.label(format::bytes(*b));
            });
        });
    }
}

/// A folder's name for labels: "C:" rather than "C:\", and the last part of a scanned path.
fn short_name(d: &DirNode) -> String {
    let n = d.name.trim_end_matches(['\\', '/']);
    if n.is_empty() {
        return d.name.to_string(); // "/"
    }
    match n.rsplit_once(['\\', '/']) {
        Some((_, last)) if !last.is_empty() => last.to_string(),
        _ => n.to_string(),
    }
}
