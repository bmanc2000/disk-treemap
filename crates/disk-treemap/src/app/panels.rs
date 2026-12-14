//! The main window's furniture: the toolbar, the status bar, and the two dock panels, the
//! Explorer (folder tree) and Details. Like dock widgets in Qt or VS Code, a dock panel sits
//! beside the treemap or floats in a window of its own. Drag a panel by its title bar to float
//! it; drag it back near its side of the main window, where the place it will dock lights up, and
//! let go to dock it. The title bar's float/dock button (or a double-click on the title) does
//! the same, and its close button hides the panel.
//!
//! On Windows the app moves a dragged panel's window itself, every frame, so the panel's frosted
//! background keeps up. Elsewhere (Wayland doesn't let apps place windows) dragging a docked
//! panel's title floats it, and a floating panel moves with its window's own title bar.

use super::{
    Action, App, Cmd, Selection, SC_DETAILS, SC_OPEN, SC_PANELS, SC_SEE_THROUGH, SC_TREE, SC_UP,
    SEE_THROUGH,
};
use crate::blur::{self, Backdrop};
use crate::icons::{self, Icon};
use crate::settings::FloatingPanels;
use crate::{style, tree};
use dtm_core::{format, Category, DirNode, DirState};
use eframe::egui::{self, Align, Color32, CursorIcon, Layout, Margin, Rect, RichText, Sense, Vec2};
use std::sync::Arc;
use std::time::Instant;

const DETAILS_W: f32 = 300.0;
const TREE_MIN_W: f32 = 220.0;
/// Narrowest the treemap gets beside the docked panels.
const MAP_MIN_W: f32 = 240.0;
const HEADER_H: f32 = 28.0;

/// The panels that can dock beside the treemap or float in windows of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    Explorer,
    Details,
}

impl Dock {
    pub const ALL: [Dock; 2] = [Dock::Explorer, Dock::Details];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn title(self) -> &'static str {
        match self {
            Dock::Explorer => "Explorer",
            Dock::Details => "Details",
        }
    }

    fn min_size(self) -> Vec2 {
        match self {
            Dock::Explorer => egui::vec2(TREE_MIN_W, 240.0),
            Dock::Details => egui::vec2(DETAILS_W, 240.0),
        }
    }

    pub fn slot(self, floating: &mut FloatingPanels) -> &mut Option<[f32; 4]> {
        match self {
            Dock::Explorer => &mut floating.explorer,
            Dock::Details => &mut floating.details,
        }
    }
}

/// What a dock panel's title bar asked for.
#[derive(Clone, Copy, PartialEq)]
enum HeaderAction {
    None,
    /// Float a docked panel, or dock a floating one.
    ToggleFloat,
    /// Hide the panel.
    Close,
    /// The title bar started being dragged, from this point (the window's points).
    Drag(egui::Pos2),
}

/// A dock panel being dragged by its title bar (Windows).
#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
pub struct DockDrag {
    dock: Dock,
    /// Where in the panel's window the pointer holds it (points from its top-left corner).
    grab: Vec2,
    /// Where the drag started on the screen (points), to tell a drag from a click.
    start: egui::Pos2,
    /// The panel's size when the drag started.
    size: Vec2,
    /// It started docked and hasn't come out yet.
    docked: bool,
}

/// How near (points) to its side of the main window a dragged panel's pointer must come for the
/// panel to dock there.
#[cfg(windows)]
const DOCK_REACH: f32 = 72.0;

/// The cursor on the screen, in points of the main window, read from the system (Windows).
#[cfg(windows)]
fn cursor_screen(ctx: &egui::Context) -> Option<egui::Pos2> {
    let ppp = ctx.pixels_per_point();
    crate::backing::cursor_px().map(|(x, y)| egui::pos2(x / ppp, y / ppp))
}

impl App {
    pub(super) fn is_shown(&self, dock: Dock) -> bool {
        match dock {
            Dock::Explorer => self.settings.show_tree,
            Dock::Details => self.settings.show_details,
        }
    }

    fn set_shown(&mut self, dock: Dock, shown: bool) {
        match dock {
            Dock::Explorer => self.settings.show_tree = shown,
            Dock::Details => self.settings.show_details = shown,
        }
    }

    pub(super) fn is_floating(&mut self, dock: Dock) -> bool {
        dock.slot(&mut self.settings.floating).is_some()
    }

    /// Float a docked panel in a window of its own, beside where it was docked. `docked` is the
    /// panel's rectangle in the main window (points).
    fn float(&mut self, ctx: &egui::Context, dock: Dock, docked: Rect) {
        let origin = ctx
            .input(|i| i.viewport().inner_rect)
            .map(|r| r.min)
            .unwrap_or_default();
        let at = origin + docked.min.to_vec2() + egui::vec2(24.0, 24.0);
        let size = docked
            .size()
            .max(dock.min_size())
            .min(egui::vec2(480.0, 900.0));
        *dock.slot(&mut self.settings.floating) = Some([at.x, at.y, size.x, size.y]);
        self.float_spawn[dock.index()] = None;
        self.settings.save();
    }

    fn dock(&mut self, dock: Dock) {
        *dock.slot(&mut self.settings.floating) = None;
        self.float_spawn[dock.index()] = None;
        self.settings.save();
    }

    /// Dock every panel again.
    pub(super) fn dock_all(&mut self) {
        self.settings.floating = FloatingPanels::default();
        self.float_spawn = Default::default();
    }

    /// The toolbar under the menu bar. Call before the side panels and the treemap.
    pub(super) fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<Action>,
        cmds: &mut Vec<Cmd>,
    ) {
        let frame = egui::Frame::side_top_panel(ui.style())
            .fill(style::see_through(ui.visuals().panel_fill))
            .inner_margin(Margin::symmetric(8, 5));
        egui::Panel::top("toolbar").frame(frame).show(ui, |ui| {
            let crumbs_w = (ui.available_width() - 330.0).max(80.0);
            self.command_bar_contents(ui, crumbs_w, actions, cmds);
        });
    }

    /// The status bar along the bottom, once something has been scanned.
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        if self.scan.is_none() {
            return;
        }
        let frame = egui::Frame::side_top_panel(ui.style())
            .fill(style::see_through(ui.visuals().panel_fill))
            .inner_margin(Margin::symmetric(10, 4));
        egui::Panel::bottom("status").frame(frame).show(ui, |ui| {
            self.status_contents(ui, cmds);
        });
    }

    /// The dock panels that aren't floating, beside the treemap: the Explorer on the left and
    /// Details on the right. Call before the treemap's central panel.
    pub(super) fn docked_panels(
        &mut self,
        ui: &mut egui::Ui,
        root: &Arc<DirNode>,
        focus: &Arc<DirNode>,
        actions: &mut Vec<Action>,
    ) {
        let ctx = ui.ctx().clone();
        let frame = egui::Frame::side_top_panel(ui.style())
            .fill(style::see_through(ui.visuals().panel_fill))
            .inner_margin(Margin::symmetric(8, 6));
        let details_docked = self.is_shown(Dock::Details) && !self.is_floating(Dock::Details);

        if self.is_shown(Dock::Explorer) && !self.is_floating(Dock::Explorer) {
            // Leave room for docked Details and some treemap, whatever the saved width.
            let details_w = if details_docked {
                DETAILS_W + 20.0
            } else {
                0.0
            };
            let max_w = (ui.available_width() - details_w - MAP_MIN_W).max(TREE_MIN_W);
            let reveal = std::mem::take(&mut self.reveal_in_tree);
            let mut action = HeaderAction::None;
            let r = egui::Panel::left("dock-explorer")
                .frame(frame)
                .resizable(true)
                .default_size(self.settings.tree_width.min(max_w))
                .size_range(TREE_MIN_W..=max_w)
                .show(ui, |ui| {
                    let size = format::bytes(root.size());
                    action = dock_header(ui, Dock::Explorer, false, Some(&size));
                    self.explorer_contents(ui, root, reveal, actions);
                })
                .response;
            self.header_action(&ctx, Dock::Explorer, action, r.rect);
            // Keep the width it was dragged to, for next time; not a width forced on it by a
            // narrower window (that would lose the chosen width).
            let w = r.rect.width().round();
            if action == HeaderAction::None
                && w < max_w - 1.0
                && (w - self.settings.tree_width).abs() >= 1.0
                && !ctx.input(|i| i.pointer.any_down())
            {
                self.settings.tree_width = w;
                self.settings.save();
            }
        }

        if details_docked {
            let finished = !self.scanning();
            let totals = self.breakdown.get(focus, finished, &ctx);
            let sel = self.selection.clone();
            let mut action = HeaderAction::None;
            let r = egui::Panel::right("dock-details")
                .frame(frame.inner_margin(Margin::symmetric(12, 6)))
                .exact_size(DETAILS_W)
                .show(ui, |ui| {
                    action = dock_header(ui, Dock::Details, false, None);
                    egui::ScrollArea::vertical()
                        .id_salt("dock-details-scroll")
                        .show(ui, |ui| match &sel {
                            Some(sel) => details(ui, sel, focus, totals.as_deref(), actions),
                            None => {
                                ui.weak("Nothing is selected.");
                            }
                        });
                })
                .response;
            self.header_action(&ctx, Dock::Details, action, r.rect);
        }
    }

    fn header_action(&mut self, ctx: &egui::Context, dock: Dock, action: HeaderAction, at: Rect) {
        match action {
            HeaderAction::None => {}
            HeaderAction::Drag(press) => self.start_drag(ctx, dock, press, at),
            HeaderAction::ToggleFloat => {
                if self.is_floating(dock) {
                    self.dock(dock);
                } else {
                    self.float(ctx, dock, at);
                }
            }
            HeaderAction::Close => {
                self.set_shown(dock, false);
                self.settings.save();
            }
        }
    }

    /// A dock panel's title bar started being dragged at `press` (points in the window it's in);
    /// `at` is the panel's rectangle there (`Rect::NOTHING` for a floating panel, whose window is
    /// the panel).
    fn start_drag(&mut self, ctx: &egui::Context, dock: Dock, press: egui::Pos2, at: Rect) {
        let floating = self.is_floating(dock);
        #[cfg(windows)]
        {
            let Some(start) = cursor_screen(ctx) else {
                return;
            };
            let (grab, size) = if floating {
                let size = ctx.input(|i| i.viewport().inner_rect).map(|r| r.size());
                (press.to_vec2(), size.unwrap_or(dock.min_size()))
            } else {
                (press - at.min, at.size())
            };
            self.dock_drag = Some(DockDrag {
                dock,
                grab,
                start,
                size,
                docked: !floating,
            });
            ctx.request_repaint();
        }
        #[cfg(not(windows))]
        {
            let _ = press;
            if floating {
                // The window system moves it, by the window's own title bar's rules.
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            } else {
                self.float(ctx, dock, at);
            }
        }
    }

    /// Follow a dragged dock panel (Windows): float it once it leaves its dock, move its window
    /// with the cursor, light up the place it would dock while the cursor is near its side of the
    /// main window, and when the button is let go, dock it there or leave it floating. Call once
    /// a frame from the main window, after the panels.
    #[cfg(windows)]
    pub(super) fn follow_dock_drag(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dock_drag else {
            return;
        };
        let released = !crate::backing::left_button_down();
        let (Some(cursor), Some(main)) =
            (cursor_screen(ctx), ctx.input(|i| i.viewport().inner_rect))
        else {
            self.dock_drag = None;
            return;
        };
        if d.docked {
            if released {
                // A click on the title, not a drag.
                self.dock_drag = None;
                return;
            }
            if (cursor - d.start).length() < 8.0 {
                ctx.request_repaint();
                return;
            }
            // Out of the dock: a window of its own, under the pointer.
            let at = cursor - d.grab;
            let size = d.size.max(d.dock.min_size()).min(egui::vec2(480.0, 900.0));
            *d.dock.slot(&mut self.settings.floating) = Some([at.x, at.y, size.x, size.y]);
            self.float_spawn[d.dock.index()] = None;
            d.docked = false;
        } else {
            ctx.send_viewport_cmd_to(
                panel_viewport(d.dock),
                egui::ViewportCommand::OuterPosition(cursor - d.grab),
            );
        }
        let target = self.dock_target(d.dock, cursor - main.min.to_vec2());
        if released {
            self.dock_drag = None;
            if target.is_some() {
                self.dock(d.dock);
            } else {
                self.settings.save();
            }
            return;
        }
        if let Some(t) = target {
            // Where it will dock if let go now: VS Code's translucent overlay.
            let v = ctx.global_style().visuals.clone();
            let accent = style::accent(&v);
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("dock-target"),
            ));
            painter.rect(
                t.shrink(2.0),
                6.0,
                accent.gamma_multiply(0.22),
                egui::Stroke::new(2.0, accent.gamma_multiply(0.8)),
                egui::StrokeKind::Inside,
            );
        }
        self.dock_drag = Some(d);
        ctx.request_repaint();
    }

    /// Where `dock` would dock if a drag ended with the pointer at `pointer` (main-window points),
    /// or `None` if the pointer isn't near enough to the panel's side of the main window.
    #[cfg(windows)]
    fn dock_target(&self, dock: Dock, pointer: egui::Pos2) -> Option<Rect> {
        let body = self.body_rect;
        if !body.is_positive() || pointer.y < body.top() || pointer.y > body.bottom() {
            return None;
        }
        match dock {
            Dock::Explorer
                if pointer.x >= body.left() - 8.0 && pointer.x < body.left() + DOCK_REACH =>
            {
                let w = self
                    .settings
                    .tree_width
                    .clamp(TREE_MIN_W, body.width() * 0.5);
                Some(Rect::from_min_size(body.min, egui::vec2(w, body.height())))
            }
            Dock::Details
                if pointer.x <= body.right() + 8.0 && pointer.x > body.right() - DOCK_REACH =>
            {
                let w = DETAILS_W.min(body.width() * 0.5);
                Some(Rect::from_min_max(
                    egui::pos2(body.right() - w, body.top()),
                    body.max,
                ))
            }
            _ => None,
        }
    }

    /// The floating dock panels, each in a window of its own. `scan` is what there is to show:
    /// (root, focus), or nothing before the first scan.
    /// `backdrop`, when the blur is on, frosts the panels' windows where they lie over the main
    /// window.
    pub(super) fn floating_panels(
        &mut self,
        ctx: &egui::Context,
        scan: Option<(&Arc<DirNode>, &Arc<DirNode>)>,
        backdrop: Option<&Backdrop>,
        actions: &mut Vec<Action>,
    ) {
        for dock in Dock::ALL {
            if !self.is_shown(dock) {
                // A hidden panel's window is closed; shown again, it opens where it was saved.
                self.float_spawn[dock.index()] = None;
                continue;
            }
            if !self.is_floating(dock) {
                continue;
            }
            match (dock, scan) {
                (Dock::Explorer, Some((root, _))) => {
                    let reveal = std::mem::take(&mut self.reveal_in_tree);
                    let size = format::bytes(root.size());
                    self.floating_panel(ctx, dock, Some(size), backdrop, |app, ui| {
                        app.explorer_contents(ui, root, reveal, actions);
                    });
                }
                (Dock::Details, Some((_, focus))) => {
                    let finished = !self.scanning();
                    let totals = self.breakdown.get(focus, finished, ctx);
                    let sel = self.selection.clone();
                    self.floating_panel(ctx, dock, None, backdrop, |_, ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| match &sel {
                            Some(sel) => details(ui, sel, focus, totals.as_deref(), actions),
                            None => {
                                ui.weak("Nothing is selected.");
                            }
                        });
                    });
                }
                (_, None) => {
                    self.floating_panel(ctx, dock, None, None, |_, ui| {
                        ui.weak("Nothing scanned yet.");
                    });
                }
            }
        }
    }

    /// Show a dock panel in a native window of its own. Its title bar's button docks it again;
    /// closing the window hides the panel.
    fn floating_panel(
        &mut self,
        ctx: &egui::Context,
        dock: Dock,
        info: Option<String>,
        backdrop: Option<&Backdrop>,
        add_contents: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let Some(rect) = *dock.slot(&mut self.settings.floating) else {
            return;
        };
        // The window is created where it was last saved; after that the OS moves it and it
        // reports back, so the builder must not change (a change would move the window back).
        let spawn = *self.float_spawn[dock.index()].get_or_insert(rect);
        let builder = egui::ViewportBuilder::default()
            .with_title(format!("{} — Disk Treemap", dock.title()))
            .with_icon(crate::app_icon())
            .with_position([spawn[0], spawn[1]])
            .with_inner_size([spawn[2], spawn[3]])
            .with_min_inner_size(dock.min_size())
            // A tool window of the main one: no taskbar button of its own.
            .with_taskbar(false)
            // On Windows the panel's own title bar is the window's (see the module docs).
            .with_decorations(!cfg!(windows))
            .with_transparent(SEE_THROUGH);
        let mut add_contents = Some(add_contents);
        let mut action = HeaderAction::None;
        ctx.show_viewport_immediate(panel_viewport(dock), builder, |ui, _class| {
            // Keyboard shortcuts work while a panel's window has focus too.
            let mut keys = Vec::new();
            self.shortcuts(ui.ctx(), &mut keys);
            self.viewport_cmds.extend(keys);
            // Frosted glass where the window is over the main one: the blurred treemap under
            // it, tinted. Otherwise the plain panel colour.
            let mut fill = style::see_through(ui.visuals().panel_fill);
            let origin = ui.ctx().input(|i| i.viewport().inner_rect).map(|r| r.min);
            if let (Some(b), Some(origin)) = (backdrop, origin) {
                let rect = ui.ctx().content_rect();
                let tint = style::glass_fill(ui.visuals());
                let slot = blur::SLOT_PANEL + dock.index() as u32;
                ui.painter()
                    .add(b.shape_in(rect, 0.0, slot, tint, Some(origin)));
                fill = Color32::TRANSPARENT;
            }
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::central_panel(ui.style())
                        .fill(fill)
                        .inner_margin(Margin::symmetric(10, 6)),
                )
                .show(ui, |ui| {
                    action = dock_header(ui, dock, true, info.as_deref());
                    // A drag is measured in the panel's own window, so it starts here.
                    if let HeaderAction::Drag(press) = action {
                        self.start_drag(ui.ctx(), dock, press, Rect::NOTHING);
                        action = HeaderAction::None;
                    }
                    if let Some(add) = add_contents.take() {
                        add(self, ui);
                    }
                });
            if cfg!(windows) {
                window_edges(ui);
            }
            let (close, inner, outer) = ui.ctx().input(|i| {
                let v = i.viewport();
                (v.close_requested(), v.inner_rect, v.outer_rect)
            });
            if close {
                // Like a floating dock widget: closing hides the panel. Showing it again
                // (View menu, toolbar or shortcut) brings the window back.
                action = HeaderAction::Close;
            } else if let Some(r) = inner {
                // The builder places the window by its outer frame and sizes it by its
                // client area, so save the same.
                let min = outer.map_or(r.min, |o| o.min);
                let now = [min.x, min.y, r.width(), r.height()];
                let slot = dock.slot(&mut self.settings.floating);
                if *slot != Some(now) {
                    *slot = Some(now);
                    self.float_save_due.get_or_insert_with(Instant::now);
                }
            }
        });
        self.header_action(ctx, dock, action, Rect::NOTHING);
    }

    /// The toolbar's buttons.
    fn command_bar_contents(
        &mut self,
        ui: &mut egui::Ui,
        crumbs_w: f32,
        actions: &mut Vec<Action>,
        cmds: &mut Vec<Cmd>,
    ) {
        let ctx = ui.ctx().clone();
        let can_up = self.focus_parent().is_some();
        let scanning = self.scanning();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding = egui::vec2(8.0, 6.0);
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
                    "Explorer panel ({})\nHide or show both panels: {}",
                    ctx.format_shortcut(&SC_TREE),
                    ctx.format_shortcut(&SC_PANELS)
                ),
            );
            if r.clicked() {
                cmds.push(Cmd::ToggleTree);
            }
            let r = icons::button(ui, Icon::Details, self.settings.show_details, true)
                .on_hover_text(format!(
                    "Details panel ({})\nHide or show both panels: {}",
                    ctx.format_shortcut(&SC_DETAILS),
                    ctx.format_shortcut(&SC_PANELS)
                ));
            if r.clicked() {
                cmds.push(Cmd::ToggleDetails);
            }
            if SEE_THROUGH {
                ui.separator();
                let r = icons::button(ui, Icon::SeeThrough, self.settings.see_through, true)
                    .on_hover_text(format!(
                        "Let the desktop show through the window ({})\nHow much: Settings",
                        ctx.format_shortcut(&SC_SEE_THROUGH)
                    ));
                if r.clicked() {
                    cmds.push(Cmd::ToggleSeeThrough);
                }
            }
        });
    }

    fn drive_picker(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        let current = self
            .root
            .as_ref()
            .and_then(|r| {
                let path = r.path();
                match crate::wsl::parse_unc(&path) {
                    Some((distro, _)) => Some(distro),
                    None => crate::drives::holding(self.drives.get(), &path).map(|d| d.letter()),
                }
            })
            .unwrap_or_else(|| "Drive".into());
        egui::ComboBox::from_id_salt("drive")
            .selected_text(RichText::new(current).strong())
            .width(56.0)
            .height(480.0)
            .show_ui(ui, |ui| {
                ui.set_min_width(330.0);
                if let Some(root) = self.drive_rows(ui, 330.0) {
                    cmds.push(Cmd::Scan(root));
                    ui.close();
                }
            })
            .response
            .on_hover_text("Scan a drive");
    }

    /// The Explorer's folder tree.
    fn explorer_contents(
        &mut self,
        ui: &mut egui::Ui,
        root: &Arc<DirNode>,
        reveal: bool,
        actions: &mut Vec<Action>,
    ) {
        tree::show(
            ui,
            root,
            &self.expanded,
            self.selection.as_ref(),
            reveal,
            actions,
        );
    }

    /// Scan state, totals and the unreadable-items button.
    fn status_contents(&self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        let pending = |ui: &mut egui::Ui| {
            if let Some((p, _)) = &self.pending {
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(p.status());
            }
        };
        let (Some(scan), Some(root)) = (&self.scan, &self.root) else {
            ui.horizontal(|ui| match &self.error {
                _ if self.pending.is_some() => pending(ui),
                Some(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                None => {
                    ui.weak("Nothing scanned yet.");
                }
            });
            return;
        };
        let p = scan.progress();
        ui.horizontal(|ui| {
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
            // A folder being read again ("Rescan this folder"), or the last one.
            if let Some(r) = &self.folder_rescan {
                ui.separator();
                let p = r.progress();
                let name = short_name(r.root());
                if let Some(why) = r.failure() {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("Couldn't rescan {name}: {why}"),
                    );
                } else if p.finished {
                    let verb = if p.cancelled { "Stopped rescanning" } else { "Rescanned" };
                    ui.weak(format!(
                        "{verb} {name} in {:.1} s · {}",
                        p.elapsed.as_secs_f32(),
                        format::bytes(r.root().size())
                    ));
                } else {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(format!("Rescanning {name}… {}", format::bytes(r.root().size())));
                }
            }
            if let Some(why) = scan.failure() {
                ui.separator();
                ui.colored_label(ui.visuals().error_fg_color, why);
                // A WSL distro went away: scanning again reconnects (and starts it).
                if ui
                    .button("Scan again")
                    .on_hover_text("Reconnect and scan this folder again (F5)")
                    .clicked()
                {
                    cmds.push(Cmd::Rescan);
                }
            }
            if self.pending.is_some() {
                ui.separator();
                pending(ui);
            }
            if let Some(e) = &self.error {
                ui.separator();
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        });
    }
}

/// A dock panel's title bar: its name, optional `info` (weak, after it), a close button (docked
/// only; a floating window has its own) and a float/dock button. Double-clicking the title
/// floats or docks the panel too.
fn dock_header(ui: &mut egui::Ui, dock: Dock, floating: bool, info: Option<&str>) -> HeaderAction {
    let width = ui.available_width();
    let (rect, bar) = ui.allocate_exact_size(egui::vec2(width, HEADER_H), Sense::click_and_drag());
    let mut action = HeaderAction::None;
    if bar.double_clicked() {
        action = HeaderAction::ToggleFloat;
    } else if bar.drag_started() {
        if let Some(p) = bar.interact_pointer_pos() {
            action = HeaderAction::Drag(p);
        }
    }
    if bar.hovered() || bar.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Move);
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.add_space(2.0);
    row.label(RichText::new(dock.title()).strong());
    if let Some(info) = info {
        row.weak(info);
    }
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        // A floating panel on Windows has no window title bar, so it always gets the button.
        if (!floating || cfg!(windows)) && header_button(ui, Icon::Close, "Hide this panel") {
            action = HeaderAction::Close;
        }
        let (icon, tip) = if floating {
            (
                Icon::DockIn,
                "Dock this panel in the main window (or double-click the title)",
            )
        } else {
            (
                Icon::PopOut,
                "Float this panel in a window of its own (or double-click the title)",
            )
        };
        if header_button(ui, icon, tip) {
            action = HeaderAction::ToggleFloat;
        }
    });
    let v = ui.visuals();
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color),
    );
    ui.add_space(6.0);
    action
}

/// The viewport (window) of a floating dock panel.
fn panel_viewport(dock: Dock) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("dtm-panel", dock.index()))
}

/// The edges of a floating panel's borderless window: a thin border, and handles to resize it
/// from its sides and corners, as a titled window has.
fn window_edges(ui: &mut egui::Ui) {
    use egui::ResizeDirection as Dir;
    let r = ui.ctx().content_rect();
    let v = ui.visuals();
    ui.ctx()
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("panel-border"),
        ))
        .rect_stroke(r, 0.0, v.window_stroke, egui::StrokeKind::Inside);
    let e = 5.0;
    let c = 12.0;
    let handles = [
        (
            Rect::from_min_max(
                egui::pos2(r.left() + c, r.top()),
                egui::pos2(r.right() - c, r.top() + e),
            ),
            Dir::North,
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_max(
                egui::pos2(r.left() + c, r.bottom() - e),
                egui::pos2(r.right() - c, r.bottom()),
            ),
            Dir::South,
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_max(
                egui::pos2(r.left(), r.top() + c),
                egui::pos2(r.left() + e, r.bottom() - c),
            ),
            Dir::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            Rect::from_min_max(
                egui::pos2(r.right() - e, r.top() + c),
                egui::pos2(r.right(), r.bottom() - c),
            ),
            Dir::East,
            CursorIcon::ResizeHorizontal,
        ),
        (
            Rect::from_min_size(r.min, egui::vec2(c, c)),
            Dir::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            Rect::from_min_size(egui::pos2(r.right() - c, r.top()), egui::vec2(c, c)),
            Dir::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_size(egui::pos2(r.left(), r.bottom() - c), egui::vec2(c, c)),
            Dir::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_size(egui::pos2(r.right() - c, r.bottom() - c), egui::vec2(c, c)),
            Dir::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
    ];
    for (i, (rect, dir, cursor)) in handles.into_iter().enumerate() {
        let resp = ui.interact(rect, egui::Id::unique(("panel-edge", i)), Sense::drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(cursor);
        }
        if resp.drag_started() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

/// A small icon button in a dock panel's title bar.
fn header_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
    let v = ui.visuals();
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, 5.0, style::chip_fill(v, true));
    }
    let color = if resp.hovered() {
        v.strong_text_color()
    } else {
        v.weak_text_color()
    };
    icons::paint(ui.painter(), rect.shrink(4.0), icon, color);
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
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
