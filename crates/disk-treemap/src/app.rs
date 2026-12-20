//! Application state, menu bar, commands and dialogs. The toolbar, status bar and dock panels
//! are in `panels`.

mod panels;

use crate::blur::GpuBlur;
use crate::breakdown::Breakdown;
use crate::drives::{Drive, Drives};
use crate::scan::Scan;
use crate::settings::Settings;
use crate::treemap::TreemapView;
use crate::wsl::{self, Wsl};
use crate::{style, tree, Args};
use dtm_core::{format, Category, DirNode, ScanOptions, Scanner};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Key, KeyboardShortcut, Layout, Modifiers, RichText, Sense,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SC_OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const SC_RESCAN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F5);
const SC_UP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp);
const SC_SETTINGS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma);
const SC_TREE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::B);
const SC_DETAILS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::I);
const SC_PANELS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Backslash);
const SC_SEE_THROUGH: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::T);
/// The see-through window is Windows-only (it relies on DirectComposition; see `backing`).
const SEE_THROUGH: bool = cfg!(windows);

/// Identity of a directory node, stable for the lifetime of a scan.
pub fn key(n: &Arc<DirNode>) -> usize {
    Arc::as_ptr(n) as usize
}

#[derive(Clone)]
pub struct Selection {
    pub dir: Arc<DirNode>,
    /// A file inside `dir`, if a file (not the folder itself) is selected.
    pub file: Option<(Box<str>, u64)>,
}

impl Selection {
    pub fn dir(dir: Arc<DirNode>) -> Self {
        Self { dir, file: None }
    }

    pub fn path(&self) -> PathBuf {
        match &self.file {
            Some((name, _)) => self.dir.path().join(&**name),
            None => self.dir.path(),
        }
    }

    pub fn is_dir(&self, d: &Arc<DirNode>) -> bool {
        self.file.is_none() && Arc::ptr_eq(&self.dir, d)
    }

    pub fn is_file(&self, parent: &Arc<DirNode>, name: &str) -> bool {
        matches!(&self.file, Some((n, _)) if &**n == name) && Arc::ptr_eq(&self.dir, parent)
    }
}

/// Things the tree, treemap and dialogs ask the app to do.
pub enum Action {
    /// Select an item. `zoom` also focuses the treemap on the selected folder.
    Select {
        sel: Selection,
        zoom: bool,
        reveal: bool,
    },
    /// Zoom the treemap into a folder.
    Focus(Arc<DirNode>),
    Toggle(Arc<DirNode>),
    /// Select a folder by path and show it in the tree (its parent in the treemap).
    Reveal(PathBuf),
    OpenInExplorer(PathBuf),
    CopyPath(PathBuf),
    CopyText(String),
    /// Read a folder again, to bring its size up to date.
    RescanFolder(Arc<DirNode>),
}

/// Menu, toolbar and keyboard commands.
enum Cmd {
    OpenFolder,
    ToggleSeeThrough,
    Scan(PathBuf),
    Rescan,
    Cancel,
    Up,
    Top,
    ShowErrors,
    ShowSettings,
    /// Show or hide the Explorer panel.
    ToggleTree,
    /// Show or hide the details panel.
    ToggleDetails,
    /// Hide every panel, or show them all again if none is shown.
    TogglePanels,
    /// Dock every floating panel in the main window again.
    DockAll,
    Exit,
}

pub struct App {
    settings: Settings,
    scan: Option<Scan>,
    /// A folder of the scan being read again ("Rescan this folder"); its root is that folder.
    folder_rescan: Option<Scan>,
    /// WSL distros, and connections to their servers.
    wsl: Arc<Wsl>,
    /// A WSL scan being set up (the distro starting, the server being installed): the current
    /// scan stays on screen until it starts.
    pending: Option<(wsl::Pending, PathBuf)>,
    /// The treemap and type breakdown have caught up with the finished folder rescan.
    folder_rescan_shown: bool,
    root: Option<Arc<DirNode>>,
    focus: Option<Arc<DirNode>>,
    selection: Option<Selection>,
    expanded: HashSet<usize>,
    treemap: TreemapView,
    breakdown: Breakdown,
    /// The graphics adapter, when the wgpu renderer (and so the blur) is available.
    renderer: Option<String>,
    /// Where each floating panel's window was created, indexed by `Dock::index`. Kept fixed
    /// while the window is open so egui doesn't move it back.
    float_spawn: [Option<[f32; 4]>; 2],
    /// A panel window moved or was resized: save the settings once it settles.
    float_save_due: Option<std::time::Instant>,
    /// Commands from keyboard shortcuts pressed in a panel's own window.
    viewport_cmds: Vec<Cmd>,
    /// A dock panel being dragged by its title bar.
    #[cfg(windows)]
    dock_drag: Option<panels::DockDrag>,
    /// The main window's area for the treemap and the docked panels (points), where a dragged
    /// panel can dock.
    #[cfg(windows)]
    body_rect: egui::Rect,
    /// Windows whose backing surface has been made transparent, and at what size (see
    /// `backing`), and when that was last checked.
    #[cfg(windows)]
    cleared_windows: std::collections::HashMap<isize, (i32, i32)>,
    #[cfg(windows)]
    cleared_at: Option<std::time::Instant>,

    reveal_in_tree: bool,
    threads_dirty: bool,
    /// After a rescan, re-focus this folder once the scan has found it.
    pending_focus: Option<PathBuf>,
    error: Option<String>,
    title: String,
    drives: Drives,
    show_errors: bool,
    show_settings: bool,
    error_filter: String,
    /// Snapshot of the scanner's error list, and the error count when it was taken.
    error_list: Vec<(PathBuf, String)>,
    error_list_count: Option<u64>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        let mut settings = Settings::load();
        apply_theme(&cc.egui_ctx, &settings.theme);
        // Dragging on a panel's text moves the panel, rather than selecting the text.
        cc.egui_ctx
            .all_styles_mut(|s| s.interaction.selectable_labels = false);
        if let Some(t) = args.threads {
            settings.threads = t.clamp(1, dtm_core::max_threads());
        }
        let mut app = Self {
            settings,
            scan: None,
            folder_rescan: None,
            wsl: Wsl::new(cc.egui_ctx.clone()),
            pending: None,
            folder_rescan_shown: false,
            root: None,
            focus: None,
            selection: None,
            expanded: HashSet::new(),
            treemap: TreemapView::default(),
            breakdown: Breakdown::default(),
            renderer: GpuBlur::install(cc),
            float_spawn: Default::default(),
            float_save_due: None,
            viewport_cmds: Vec::new(),
            #[cfg(windows)]
            dock_drag: None,
            #[cfg(windows)]
            body_rect: egui::Rect::NOTHING,
            #[cfg(windows)]
            cleared_windows: Default::default(),
            #[cfg(windows)]
            cleared_at: None,

            reveal_in_tree: false,
            threads_dirty: false,
            pending_focus: None,
            error: None,
            title: String::new(),
            drives: Drives::default(),
            show_errors: false,
            show_settings: false,
            error_filter: String::new(),
            error_list: Vec::new(),
            error_list_count: None,
        };
        if let Some(p) = args.path {
            app.start_scan(p);
        }
        app
    }

    /// Scan `path`: here, or in a WSL distro when it's a `\\wsl.localhost\...` path.
    fn start_scan(&mut self, path: PathBuf) {
        if let Some((distro, linux_path)) = wsl::parse_unc(&path) {
            self.error = None;
            let pending = self.wsl.scan(distro, linux_path, self.settings.threads);
            self.pending = Some((pending, path));
            return;
        }
        self.pending = None;
        match Scanner::start(
            &path,
            ScanOptions {
                threads: self.settings.threads,
                time_limit: None,
                ..Default::default()
            },
        ) {
            Ok(h) => self.show_scan(Scan::Local(h), path),
            Err(e) => {
                self.error = Some(format!(
                    "Can't scan {}: {}",
                    path.display(),
                    reason(&e.to_string())
                ))
            }
        }
    }

    /// A WSL scan being set up has started, or failed.
    fn poll_pending(&mut self) {
        let Some(result) = self.pending.as_ref().and_then(|(p, _)| p.poll()) else {
            return;
        };
        let Some((_, path)) = self.pending.take() else {
            return;
        };
        match result {
            Ok(remote) => self.show_scan(Scan::Wsl(remote), path),
            Err(e) => self.error = Some(e),
        }
    }

    /// Show `scan`, a scan of `path` that has just started, in place of the current one.
    fn show_scan(&mut self, scan: Scan, path: PathBuf) {
        if let Some(old) = self.scan.take() {
            old.cancel();
        }
        if let Some(old) = self.folder_rescan.take() {
            old.cancel();
        }
        let root = scan.root().clone();
        // Keep the focus on the same folder when rescanning, if it still exists.
        let old_focus = self.focus.as_ref().map(|f| f.path());
        self.expanded.clear();
        self.expanded.insert(key(&root));
        self.root = Some(root.clone());
        self.focus = Some(root.clone());
        self.selection = Some(Selection::dir(root.clone()));
        self.scan = Some(scan);
        self.error = None;
        self.error_list.clear();
        self.error_list_count = None;
        self.treemap.invalidate();
        self.breakdown.invalidate();
        // A WSL scan's root is the folder the server resolved (`~`, links): focus by that.
        let path = if wsl::parse_unc(&path).is_some() {
            root.path()
        } else {
            path
        };
        self.pending_focus = old_focus.filter(|p| p.starts_with(&path) && p != &path);
        self.settings.last_path = Some(path.display().to_string());
        self.settings.save();
    }

    fn rescan(&mut self) {
        if let Some(root) = &self.root {
            let p = root.path();
            self.start_scan(p);
        }
    }

    /// The node for `target`, if the scan has reached it.
    fn find(&self, target: &Path) -> Option<Arc<DirNode>> {
        let root = self.root.clone()?;
        let rel = target.strip_prefix(root.path()).ok()?;
        let mut node = root;
        for comp in rel.components() {
            let name = comp.as_os_str().to_string_lossy();
            let next = node.children().iter().find(|c| *c.name == *name).cloned()?;
            node = next;
        }
        Some(node)
    }

    fn resolve_pending_focus(&mut self) {
        let Some(target) = self.pending_focus.clone() else {
            return;
        };
        match self.find(&target) {
            Some(n) => {
                self.pending_focus = None;
                self.apply_focus(n);
            }
            None if !self.scanning() => self.pending_focus = None,
            None => {}
        }
    }

    fn apply_focus(&mut self, d: Arc<DirNode>) {
        for a in d.ancestry() {
            self.expanded.insert(key(&a));
        }
        self.selection = Some(Selection::dir(d.clone()));
        self.focus = Some(d);
        self.reveal_in_tree = true;
    }

    /// A scan, or a folder's rescan, is running: the tree is still changing.
    fn scanning(&self) -> bool {
        [&self.scan, &self.folder_rescan]
            .into_iter()
            .flatten()
            .any(|s| !s.is_finished())
    }

    /// Read `dir` again from disk (see `Scanner::rescan`). Anything shown from inside it moves up
    /// to it, since its contents are replaced.
    fn rescan_folder(&mut self, dir: Arc<DirNode>) {
        if self.scanning() {
            return;
        }
        let inside = |n: &Arc<DirNode>| n.ancestry().iter().any(|a| Arc::ptr_eq(a, &dir));
        if self
            .focus
            .as_ref()
            .is_some_and(|f| inside(f) && !Arc::ptr_eq(f, &dir))
        {
            self.focus = Some(dir.clone());
        }
        if self
            .selection
            .as_ref()
            .is_some_and(|s| inside(&s.dir) && (s.file.is_some() || !Arc::ptr_eq(&s.dir, &dir)))
        {
            self.selection = Some(Selection::dir(dir.clone()));
        }
        let Some(scan) = &self.scan else { return };
        match scan.rescan(&dir, self.settings.threads) {
            Ok(h) => {
                self.folder_rescan = Some(h);
                self.folder_rescan_shown = false;
                // A small folder can be read again between two frames, before the treemap and
                // the type breakdown notice anything is running: lay them out afresh.
                self.treemap.invalidate();
                self.breakdown.invalidate();
            }
            Err(e) => self.error = Some(format!("Couldn't rescan {}: {e}", dir.path().display())),
        }
    }

    fn error_count(&self) -> u64 {
        self.scan.as_ref().map(|s| s.progress().errors).unwrap_or(0)
    }

    /// The window lets the desktop show through: the setting, where it is supported.
    fn see_through(&self) -> bool {
        SEE_THROUGH && self.settings.see_through
    }

    /// Windows housekeeping for the panels' windows and the see-through window (see `backing`):
    /// make the main window the owner of each floating panel's window, and with see-through on,
    /// make the surface Windows puts under each window transparent, once the window is visible
    /// and again after it is resized. Windows are shown after their first frame and panels'
    /// windows open later, so this keeps looking until each one has been done.
    #[cfg(windows)]
    fn tend_windows(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        const EVERY: Duration = Duration::from_millis(200);
        let floating = panels::Dock::ALL
            .into_iter()
            .filter(|d| self.is_shown(*d) && self.is_floating(*d))
            .count();
        // Minimized, the panels' windows are hidden with it: nothing to do until it's back.
        let minimized = ctx.input(|i| i.viewport().minimized) == Some(true);
        if minimized || (floating == 0 && !self.see_through()) {
            return;
        }
        let since = self.cleared_at.map_or(EVERY, |t| t.elapsed());
        if since < EVERY {
            // Too soon to look again (say, mid-resize): come back when it's time.
            ctx.request_repaint_after(EVERY - since);
            return;
        }
        self.cleared_at = Some(std::time::Instant::now());
        let main = match frame.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => return,
        };
        let mut visible = crate::backing::own_panel_windows(main);
        if self.see_through() {
            visible = crate::backing::clear_windows(&mut self.cleared_windows);
        }
        if visible < 1 + floating {
            ctx.request_repaint_after(EVERY);
        }
    }

    fn focus_parent(&self) -> Option<Arc<DirNode>> {
        self.focus
            .as_ref()
            .and_then(|f| if f.is_root() { None } else { f.parent() })
    }

    fn apply(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Select { sel, zoom, reveal } => {
                for a in sel.dir.ancestry() {
                    if !Arc::ptr_eq(&a, &sel.dir) || sel.file.is_some() {
                        self.expanded.insert(key(&a));
                    }
                }
                if zoom {
                    self.focus = Some(sel.dir.clone());
                }
                self.reveal_in_tree = reveal;
                self.selection = Some(sel);
            }
            Action::Focus(d) => self.apply_focus(d),
            Action::Toggle(d) => {
                let k = key(&d);
                if !self.expanded.remove(&k) {
                    self.expanded.insert(k);
                }
            }
            Action::Reveal(p) => {
                if let Some(n) = self.find(&p) {
                    match n.parent() {
                        Some(parent) if !n.is_root() => self.apply_focus(parent),
                        _ => self.apply_focus(n.clone()),
                    }
                    self.selection = Some(Selection::dir(n));
                    self.reveal_in_tree = true;
                }
            }
            Action::OpenInExplorer(p) => open_in_explorer(&p),
            Action::CopyPath(p) => ctx.copy_text(p.display().to_string()),
            Action::CopyText(t) => ctx.copy_text(t),
            Action::RescanFolder(d) => self.rescan_folder(d),
        }
    }

    fn run(&mut self, cmd: Cmd, ctx: &egui::Context) {
        match cmd {
            Cmd::OpenFolder => {
                let mut dialog = rfd::FileDialog::new().set_title("Choose a folder to scan");
                if let Some(r) = &self.root {
                    dialog = dialog.set_directory(r.path());
                }
                if let Some(p) = dialog.pick_folder() {
                    self.start_scan(p);
                }
            }
            Cmd::Scan(p) => self.start_scan(p),
            Cmd::Rescan => self.rescan(),
            Cmd::Cancel => {
                for s in [&self.scan, &self.folder_rescan].into_iter().flatten() {
                    s.cancel();
                }
            }
            Cmd::Up => {
                if let Some(p) = self.focus_parent() {
                    self.apply_focus(p);
                }
            }
            Cmd::Top => {
                if let Some(r) = self.root.clone() {
                    self.apply_focus(r);
                }
            }
            Cmd::ShowErrors => self.show_errors = true,
            Cmd::ShowSettings => self.show_settings = true,
            Cmd::ToggleTree => {
                self.settings.show_tree = !self.settings.show_tree;
                self.settings.save();
            }
            Cmd::ToggleDetails => {
                self.settings.show_details = !self.settings.show_details;
                self.settings.save();
            }
            Cmd::DockAll => {
                self.dock_all();
                self.settings.save();
            }
            Cmd::ToggleSeeThrough => {
                self.settings.see_through = !self.settings.see_through;
                self.settings.save();
            }
            Cmd::TogglePanels => {
                let show = !(self.settings.show_tree || self.settings.show_details);
                self.settings.show_tree = show;
                self.settings.show_details = show;
                self.settings.save();
            }
            Cmd::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn shortcuts(&self, ctx: &egui::Context, cmds: &mut Vec<Cmd>) {
        let typing = ctx.egui_wants_keyboard_input();
        ctx.input_mut(|i| {
            if i.consume_shortcut(&SC_OPEN) {
                cmds.push(Cmd::OpenFolder);
            }
            if i.consume_shortcut(&SC_RESCAN) {
                cmds.push(Cmd::Rescan);
            }
            if i.consume_shortcut(&SC_UP)
                || (!typing && i.consume_key(Modifiers::NONE, Key::Backspace))
            {
                cmds.push(Cmd::Up);
            }
            if i.consume_shortcut(&SC_SETTINGS) {
                cmds.push(Cmd::ShowSettings);
            }
            if i.consume_shortcut(&SC_TREE) {
                cmds.push(Cmd::ToggleTree);
            }
            if i.consume_shortcut(&SC_DETAILS) {
                cmds.push(Cmd::ToggleDetails);
            }
            if i.consume_shortcut(&SC_PANELS) {
                cmds.push(Cmd::TogglePanels);
            }
            if SEE_THROUGH && i.consume_shortcut(&SC_SEE_THROUGH) {
                cmds.push(Cmd::ToggleSeeThrough);
            }
        });
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        let has_root = self.root.is_some();
        let scanning = self.scanning();
        let can_go_up = self.focus_parent().is_some();
        let errors = self.error_count();
        let (show_tree, show_details) = (self.settings.show_tree, self.settings.show_details);
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                let sc = ui.ctx().format_shortcut(&SC_OPEN);
                if ui
                    .add(egui::Button::new("Open folder…").shortcut_text(sc))
                    .clicked()
                {
                    cmds.push(Cmd::OpenFolder);
                }
                ui.menu_button("Scan drive", |ui| {
                    if let Some(root) = self.drive_rows(ui, 330.0) {
                        cmds.push(Cmd::Scan(root));
                        ui.close();
                    }
                });
                if let Some(last) = self.settings.last_path.clone().filter(|_| !has_root) {
                    if ui
                        .button(format!("Scan {} again", wsl::display(Path::new(&last))))
                        .clicked()
                    {
                        cmds.push(Cmd::Scan(PathBuf::from(last)));
                    }
                }
                ui.separator();
                if ui
                    .add_enabled(has_root, egui::Button::new("Rescan").shortcut_text("F5"))
                    .clicked()
                {
                    cmds.push(Cmd::Rescan);
                }
                if ui
                    .add_enabled(scanning, egui::Button::new("Stop scan"))
                    .clicked()
                {
                    cmds.push(Cmd::Cancel);
                }
                ui.separator();
                if ui.button("Exit").clicked() {
                    cmds.push(Cmd::Exit);
                }
            });
            ui.menu_button("View", |ui| {
                let sc = ui.ctx().format_shortcut(&SC_UP);
                if ui
                    .add_enabled(
                        can_go_up,
                        egui::Button::new("Up one level").shortcut_text(sc),
                    )
                    .clicked()
                {
                    cmds.push(Cmd::Up);
                }
                if ui
                    .add_enabled(has_root, egui::Button::new("Back to top"))
                    .clicked()
                {
                    cmds.push(Cmd::Top);
                }
                ui.separator();
                let panels = [
                    ("Explorer panel", show_tree, &SC_TREE, Cmd::ToggleTree),
                    (
                        "Details panel",
                        show_details,
                        &SC_DETAILS,
                        Cmd::ToggleDetails,
                    ),
                ];
                for (label, on, sc, cmd) in panels {
                    let sc = ui.ctx().format_shortcut(sc);
                    if ui
                        .add(egui::Button::new(label).selected(on).shortcut_text(sc))
                        .clicked()
                    {
                        cmds.push(cmd);
                    }
                }
                let all = if show_tree || show_details {
                    "Hide both panels"
                } else {
                    "Show both panels"
                };
                let sc = ui.ctx().format_shortcut(&SC_PANELS);
                if ui.add(egui::Button::new(all).shortcut_text(sc)).clicked() {
                    cmds.push(Cmd::TogglePanels);
                }
                if ui
                    .add_enabled(
                        self.settings.floating != Default::default(),
                        egui::Button::new("Dock all panels"),
                    )
                    .on_hover_text(
                        "A panel floats in a window of its own with the button in its title bar \
                         (or double-click the title). This docks them all again.",
                    )
                    .clicked()
                {
                    cmds.push(Cmd::DockAll);
                }
                if SEE_THROUGH {
                    ui.separator();
                    let sc = ui.ctx().format_shortcut(&SC_SEE_THROUGH);
                    if ui
                        .add(
                            egui::Button::new("See-through window")
                                .selected(self.settings.see_through)
                                .shortcut_text(sc),
                        )
                        .clicked()
                    {
                        cmds.push(Cmd::ToggleSeeThrough);
                    }
                }
                ui.separator();
                let label = format!("Unreadable items ({})", format::count(errors));
                if ui
                    .add_enabled(errors > 0, egui::Button::new(label))
                    .clicked()
                {
                    cmds.push(Cmd::ShowErrors);
                }
            });
            ui.menu_button("Settings", |ui| {
                let sc = ui.ctx().format_shortcut(&SC_SETTINGS);
                if ui
                    .add(egui::Button::new("Settings…").shortcut_text(sc))
                    .clicked()
                {
                    cmds.push(Cmd::ShowSettings);
                }
                ui.separator();
                ui.label(RichText::new("Theme").weak());
                let mut theme = self.settings.theme.clone();
                for (k, label) in [
                    ("system", "Follow Windows"),
                    ("light", "Light"),
                    ("dark", "Dark"),
                ] {
                    ui.radio_value(&mut theme, k.to_string(), label);
                }
                if theme != self.settings.theme {
                    self.settings.theme = theme;
                    apply_theme(ui.ctx(), &self.settings.theme);
                    self.settings.save();
                }
            });
        });
    }

    fn breadcrumb(&self, ui: &mut egui::Ui, max_width: f32, actions: &mut Vec<Action>) {
        let Some(focus) = &self.focus else { return };
        egui::ScrollArea::horizontal()
            .id_salt("crumbs")
            .max_width(max_width)
            .stick_to_right(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    ui.spacing_mut().button_padding = egui::vec2(4.0, 2.0);
                    let chain = focus.ancestry();
                    let n = chain.len();
                    for (i, node) in chain.into_iter().enumerate() {
                        let label = if node.is_root() {
                            wsl::display(&node.path())
                        } else {
                            node.name.to_string()
                        };
                        let label = label.trim_end_matches('\\').to_string();
                        let last = i + 1 == n;
                        let text = if last {
                            RichText::new(label).strong()
                        } else {
                            RichText::new(label)
                        };
                        let r = ui.add(egui::Button::new(text).frame(false));
                        if r.on_hover_text(format::bytes(node.size())).clicked() && !last {
                            actions.push(Action::Focus(node.clone()));
                        }
                        if !last {
                            ui.weak("›");
                        }
                    }
                });
            });
    }

    /// Thread count editor. Saves and restarts a running scan once editing ends.
    fn threads_control(&mut self, ui: &mut egui::Ui) {
        let max = dtm_core::max_threads();
        let r = ui
            .add(egui::DragValue::new(&mut self.settings.threads).range(1..=max).speed(0.2))
            .on_hover_text(format!(
                "Threads used to scan. Drag or type a number.\nDefault: {} (logical CPUs). Range 1–{max}.\nA change restarts a running scan.",
                dtm_core::default_threads()
            ));
        if r.changed() {
            self.threads_dirty = true;
        }
        if self.threads_dirty && !r.dragged() && !r.has_focus() {
            self.threads_dirty = false;
            self.settings.save();
            if self.scanning() {
                self.rescan();
            }
        }
    }

    fn errors_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.show_errors {
            return;
        }
        let Some(scan) = &self.scan else { return };
        let count = scan.progress().errors;
        if self.error_list_count != Some(count) {
            self.error_list = scan.errors();
            self.error_list_count = Some(count);
        }
        let root = self
            .root
            .as_ref()
            .map(|r| r.path().display().to_string())
            .unwrap_or_default();

        // Group by reason, most common first.
        let mut reasons: Vec<(String, usize)> = Vec::new();
        for (_, e) in &self.error_list {
            let r = reason(e);
            match reasons.iter_mut().find(|(k, _)| k == r) {
                Some((_, n)) => *n += 1,
                None => reasons.push((r.to_string(), 1)),
            }
        }
        reasons.sort_by_key(|x| std::cmp::Reverse(x.1));

        let mut open = true;
        let list = &self.error_list;
        let filter = &mut self.error_filter;
        egui::Window::new("Unreadable items")
            .order(egui::Order::Foreground)
            .open(&mut open)
            .default_size([780.0, 460.0])
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} items under {root} couldn't be read, so their size isn't counted.",
                    format::count(count)
                ));
                if (count as usize) > list.len() {
                    ui.weak(format!("Showing the first {}.", format::count(list.len() as u64)));
                }
                if reasons.iter().any(|(r, _)| r.contains("denied")) {
                    ui.weak("\"Access is denied\" usually means a system folder or another user's folder. Run Disk Treemap as administrator to include them.");
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Reasons:");
                    for (r, n) in &reasons {
                        let on = filter == r;
                        if ui.selectable_label(on, format!("{r} ({})", format::count(*n as u64))).clicked() {
                            *filter = if on { String::new() } else { r.clone() };
                        }
                    }
                });
                let needle = filter.to_lowercase();
                let shown: Vec<usize> = (0..list.len())
                    .filter(|&i| {
                        needle.is_empty()
                            || list[i].0.to_string_lossy().to_lowercase().contains(&needle)
                            || list[i].1.to_lowercase().contains(&needle)
                    })
                    .collect();
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(filter).hint_text("Filter by path or reason").desired_width(320.0));
                    if !filter.is_empty() && ui.small_button("Clear").clicked() {
                        filter.clear();
                    }
                    ui.weak(format!("{} shown", format::count(shown.len() as u64)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Copy list").on_hover_text("Copy the shown paths and reasons").clicked() {
                            let text: String = shown
                                .iter()
                                .map(|&i| format!("{}\t{}\r\n", list[i].0.display(), reason(&list[i].1)))
                                .collect();
                            ui.ctx().copy_text(text);
                        }
                    });
                });
                ui.separator();

                let row_h = 22.0;
                egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, row_h, shown.len(), |ui, range| {
                    for &i in &shown[range] {
                        let (path, err) = &list[i];
                        let w = ui.available_width();
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, row_h), Sense::click());
                        let v = ui.visuals();
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, 3.0, v.widgets.hovered.weak_bg_fill);
                        }
                        let reason_w = (w * 0.3).clamp(120.0, 260.0);
                        let path_rect = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - reason_w - 8.0, rect.bottom()));
                        let font = FontId::proportional(13.0);
                        ui.painter().with_clip_rect(path_rect).text(
                            path_rect.left_center() + egui::vec2(4.0, 0.0),
                            Align2::LEFT_CENTER,
                            path.display().to_string(),
                            font.clone(),
                            v.text_color(),
                        );
                        let reason_rect = egui::Rect::from_min_max(egui::pos2(rect.right() - reason_w, rect.top()), rect.max);
                        ui.painter().with_clip_rect(reason_rect).text(
                            reason_rect.left_center(),
                            Align2::LEFT_CENTER,
                            reason(err),
                            font,
                            v.weak_text_color(),
                        );
                        let resp = resp.on_hover_text(format!(
                            "{}\n{}\n\nClick to show it in the tree. Right-click for more.",
                            path.display(),
                            reason(err)
                        ));
                        if resp.clicked() {
                            actions.push(Action::Reveal(path.clone()));
                        }
                        resp.context_menu(|ui| {
                            if ui.button("Show in tree").clicked() {
                                actions.push(Action::Reveal(path.clone()));
                                ui.close();
                            }
                            tree::context_menu(ui, path.clone(), actions);
                        });
                    }
                });
            });
        self.show_errors = open;
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        egui::Window::new("Settings")
            .order(egui::Order::Foreground)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(RichText::new("Scanning").strong());
                ui.horizontal(|ui| {
                    ui.label("Threads");
                    self.threads_control(ui);
                    let def = dtm_core::default_threads();
                    if ui
                        .add_enabled(self.settings.threads != def, egui::Button::new(format!("Use default ({def})")))
                        .clicked()
                    {
                        self.settings.threads = def;
                        self.threads_dirty = true;
                    }
                });
                ui.weak(format!(
                    "Folders are read in parallel by this many threads. The default is the number of logical CPUs ({}); the most allowed is {}. Changing it restarts a running scan.",
                    dtm_core::default_threads(),
                    dtm_core::max_threads()
                ));
                ui.add_space(10.0);
                ui.label(RichText::new("Appearance").strong());
                ui.horizontal(|ui| {
                    let mut theme = self.settings.theme.clone();
                    for (k, label) in [("system", "Follow Windows"), ("light", "Light"), ("dark", "Dark")] {
                        ui.selectable_value(&mut theme, k.to_string(), label);
                    }
                    if theme != self.settings.theme {
                        self.settings.theme = theme;
                        apply_theme(ui.ctx(), &self.settings.theme);
                        self.settings.save();
                    }
                });
                ui.add_space(6.0);
                ui.label("Tile colours");
                for t in style::TileColors::ALL {
                    ui.horizontal(|ui| {
                        let on = style::TileColors::from_key(&self.settings.tile_colors) == t;
                        let r = ui.add_sized(
                            [150.0, 22.0],
                            egui::Button::selectable(on, t.label()),
                        );
                        for cat in Category::ALL {
                            let (sw, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
                            ui.painter().rect_filled(sw, 3.0, t.fill(cat));
                        }
                        if r.clicked() && !on {
                            self.settings.tile_colors = t.key().to_string();
                            self.settings.save();
                        }
                    });
                }
                ui.add_space(6.0);
                egui::Grid::new("panel-look").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Tooltip blur");
                    let r = ui
                        .add_enabled(
                            self.renderer.is_some(),
                            egui::Slider::new(&mut self.settings.panel_blur, 0.0..=40.0)
                                .suffix(" pt")
                                .fixed_decimals(0),
                        )
                        .on_hover_text("How much the treemap behind the tooltip is blurred. 0 turns it off.")
                        .on_disabled_hover_text("Blur needs the GPU renderer, which isn't available.");
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        self.settings.save();
                    }
                    ui.end_row();
                    if !SEE_THROUGH {
                        return;
                    }
                    ui.label("See-through window");
                    if ui
                        .checkbox(&mut self.settings.see_through, "")
                        .on_hover_text("Let the desktop show through the window.")
                        .changed()
                    {
                        self.settings.save();
                    }
                    ui.end_row();
                    ui.label("Window opacity");
                    let r = ui
                        .add_enabled(
                            self.settings.see_through,
                            egui::Slider::new(&mut self.settings.window_opacity, 0.3..=1.0)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                                .custom_parser(|s| {
                                    s.trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)
                                }),
                        )
                        .on_hover_text("How solid the window is over the desktop.")
                        .on_disabled_hover_text("Turn on See-through window first.");
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        self.settings.save();
                    }
                    ui.end_row();
                });
                match &self.renderer {
                    Some(name) => ui.weak(format!("Drawing with {name}.")),
                    None => ui.weak("Drawing without the GPU renderer, so blur is off."),
                };
                ui.add_space(10.0);
                if let Some(p) = crate::settings::path() {
                    ui.weak(format!("Settings are saved in {}.", p.display()));
                }
                ui.weak(format!("Disk Treemap {}", env!("CARGO_PKG_VERSION")));
            });
        self.show_settings = open;
    }

    fn empty_state(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.12).max(16.0));
            ui.label(RichText::new("What would you like to scan?").size(22.0).strong());
            ui.add_space(4.0);
            ui.weak("Pick a drive or a folder. Disk Treemap reads it with several threads and shows what takes up space.");
            ui.add_space(16.0);
            let width = 420.0f32.min(ui.available_width() - 20.0);
            egui::Frame::group(ui.style()).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(width);
                if let Some(root) = self.drive_rows(ui, width) {
                    cmds.push(Cmd::Scan(root));
                }
            });
            ui.add_space(12.0);
            if ui.add(egui::Button::new(RichText::new("Open folder…").size(14.0)).min_size(egui::vec2(140.0, 28.0))).clicked() {
                cmds.push(Cmd::OpenFolder);
            }
            if let Some(last) = self.settings.last_path.clone() {
                ui.add_space(8.0);
                if ui.link(format!("Scan {} again", wsl::display(Path::new(&last)))).clicked() {
                    cmds.push(Cmd::Scan(PathBuf::from(last)));
                }
            }
            if let Some((pending, _)) = &self.pending {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(pending.status());
                });
            }
            if let Some(e) = &self.error {
                ui.add_space(12.0);
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        });
    }

    /// The drives, then the WSL distros, as clickable rows: the root of the one clicked.
    /// Scanning a distro scans its `/` in the distro.
    fn drive_rows(&mut self, ui: &mut egui::Ui, width: f32) -> Option<PathBuf> {
        let mut picked = None;
        for d in self.drives.get().to_vec() {
            if drive_row(ui, &d, width).clicked() {
                picked = Some(d.root.clone());
            }
        }
        let distros = self.wsl.distros();
        if !distros.is_empty() {
            ui.add_space(4.0);
            ui.weak("  WSL");
        }
        for d in distros {
            let distro = Drive {
                root: wsl::unc(&d.name, "/"),
                label: if d.running {
                    "Linux · running"
                } else {
                    "Linux"
                }
                .into(),
                space: self.wsl.space(&d.name),
            };
            if drive_row(ui, &distro, width).clicked() {
                picked = Some(distro.root);
            }
        }
        picked
    }
}

/// io::Error text without the trailing " (os error N)".
fn reason(e: &str) -> &str {
    e.split(" (os error")
        .next()
        .unwrap_or(e)
        .trim()
        .trim_end_matches('.')
}

fn apply_theme(ctx: &egui::Context, theme: &str) {
    ctx.set_theme(match theme {
        "light" => egui::ThemePreference::Light,
        "dark" => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    });
}

/// A clickable drive entry: letter, label, free space and a usage bar.
fn drive_row(ui: &mut egui::Ui, d: &Drive, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 38.0), Sense::click());
    let v = ui.visuals().clone();
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 4.0, v.widgets.hovered.weak_bg_fill);
    }
    let y = rect.top() + 12.0;
    p.text(
        egui::pos2(rect.left() + 8.0, y),
        Align2::LEFT_CENTER,
        format!("{}  {}", d.letter(), d.label),
        FontId::proportional(13.5),
        v.text_color(),
    );
    if let Some((free, total)) = d.space {
        p.text(
            egui::pos2(rect.right() - 8.0, y),
            Align2::RIGHT_CENTER,
            format!("{} free of {}", format::bytes(free), format::bytes(total)),
            FontId::proportional(11.5),
            v.weak_text_color(),
        );
    }
    if let Some(f) = d.used_fraction() {
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 8.0, rect.bottom() - 12.0),
            egui::vec2(rect.width() - 16.0, 5.0),
        );
        p.rect_filled(bar, 2.5, style::lerp(v.window_fill, v.text_color(), 0.15));
        let fill = if f > 0.9 {
            Color32::from_rgb(214, 69, 65)
        } else {
            style::accent(&v)
        };
        p.rect_filled(
            egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * f, bar.height())),
            2.5,
            fill,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("Scan {}", d.root.display()))
}

#[cfg(windows)]
fn open_in_explorer(p: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", p.display()))
        .spawn();
}

/// Show `p` in the file manager. Under WSL that is Windows' File Explorer, when the path has a
/// Windows name (`wslpath -w`); otherwise whatever `xdg-open` opens for its folder.
#[cfg(not(windows))]
fn open_in_explorer(p: &Path) {
    use std::process::Command;
    if std::env::var_os("WSL_DISTRO_NAME").is_some() {
        if let Ok(out) = Command::new("wslpath").arg("-w").arg(p).output() {
            let win = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && !win.is_empty() {
                let _ = Command::new("explorer.exe")
                    .arg(format!("/select,{win}"))
                    .spawn();
                return;
            }
        }
    }
    let dir = if p.is_dir() {
        p
    } else {
        p.parent().unwrap_or(p)
    };
    let _ = Command::new("xdg-open").arg(dir).spawn();
}

impl eframe::App for App {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.see_through() {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.scanning() || self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.poll_pending();
        self.resolve_pending_focus();
        style::set_window_opacity(if self.see_through() {
            self.settings.window_opacity
        } else {
            1.0
        });
        style::set_tile_colors(style::TileColors::from_key(&self.settings.tile_colors));
        tree::set_can_rescan(self.root.is_some() && !self.scanning());
        if !self.folder_rescan_shown && self.folder_rescan.as_ref().is_some_and(|r| r.is_finished())
        {
            // And again once it's done, whatever they saw meanwhile.
            self.folder_rescan_shown = true;
            self.treemap.invalidate();
            self.breakdown.invalidate();
        }
        let title = match &self.root {
            Some(r) => format!("{} — Disk Treemap", wsl::display(&r.path())),
            None => "Disk Treemap".to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        #[cfg(windows)]
        self.tend_windows(&ctx, _frame);

        let mut actions = Vec::new();
        let mut cmds = Vec::new();
        self.shortcuts(&ctx, &mut cmds);

        let fill = style::see_through(ui.visuals().panel_fill);
        egui::Panel::top("menu")
            .frame(egui::Frame::side_top_panel(ui.style()).fill(fill))
            .show(ui, |ui| self.menu_bar(ui, &mut cmds));

        self.toolbar(ui, &mut actions, &mut cmds);
        self.status_bar(ui, &mut cmds);
        #[cfg(windows)]
        {
            self.body_rect = ui.available_rect_before_wrap();
        }
        match (self.root.clone(), self.focus.clone()) {
            (Some(root), Some(focus)) => {
                // The docked panels beside the treemap, which gets what is left.
                let finished = !self.scanning();
                let blur =
                    Some(self.settings.panel_blur).filter(|r| *r > 0.0 && self.renderer.is_some());
                let gpu_fade = (self.see_through() && self.renderer.is_some())
                    .then_some(self.settings.window_opacity);
                self.docked_panels(ui, &root, &focus, &mut actions);
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    self.treemap.show(
                        ui,
                        &focus,
                        finished,
                        self.selection.as_ref(),
                        blur,
                        gpu_fade,
                        &mut actions,
                    );
                });
                // The frosted floating panels need the app to move their windows (Windows only),
                // or the blur would lag behind a window being dragged.
                let backdrop = blur
                    .filter(|_| cfg!(windows))
                    .map(|r| self.treemap.backdrop(&ctx, r));
                self.floating_panels(&ctx, Some((&root, &focus)), backdrop.as_ref(), &mut actions);
            }
            _ => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::central_panel(ui.style()).fill(fill))
                    .show(ui, |ui| self.empty_state(ui, &mut cmds));
                self.floating_panels(&ctx, None, None, &mut actions);
            }
        }
        #[cfg(windows)]
        self.follow_dock_drag(&ctx);
        cmds.append(&mut self.viewport_cmds);

        // Save moved or resized panel windows a second after they change.
        if let Some(t) = self.float_save_due {
            let wait = Duration::from_secs(1).saturating_sub(t.elapsed());
            if wait.is_zero() {
                self.float_save_due = None;
                self.settings.save();
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        self.errors_window(&ctx, &mut actions);
        self.settings_window(&ctx);

        for a in actions {
            self.apply(a, &ctx);
        }
        for c in cmds {
            self.run(c, &ctx);
        }
    }
}
