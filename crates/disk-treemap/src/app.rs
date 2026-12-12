//! Application state, menu bar, toolbar, details, status bar and dialogs.

use crate::drives::{Drive, Drives};
use crate::settings::Settings;
use crate::treemap::TreemapView;
use crate::{style, tree, Args};
use dtm_core::{format, Category, DirNode, ScanHandle, ScanOptions, Scanner};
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
}

/// Menu, toolbar and keyboard commands.
enum Cmd {
    OpenFolder,
    Scan(PathBuf),
    Rescan,
    Cancel,
    Up,
    Top,
    ShowErrors,
    ShowSettings,
    Exit,
}

pub struct App {
    settings: Settings,
    scan: Option<ScanHandle>,
    root: Option<Arc<DirNode>>,
    focus: Option<Arc<DirNode>>,
    selection: Option<Selection>,
    expanded: HashSet<usize>,
    treemap: TreemapView,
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
        if let Some(t) = args.threads {
            settings.threads = t.clamp(1, dtm_core::max_threads());
        }
        let mut app = Self {
            settings,
            scan: None,
            root: None,
            focus: None,
            selection: None,
            expanded: HashSet::new(),
            treemap: TreemapView::default(),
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

    fn start_scan(&mut self, path: PathBuf) {
        if let Some(old) = self.scan.take() {
            old.cancel();
        }
        match Scanner::start(
            &path,
            ScanOptions {
                threads: self.settings.threads,
                time_limit: None,
            },
        ) {
            Ok(h) => {
                let root = h.root().clone();
                // Keep the focus on the same folder when rescanning, if it still exists.
                let old_focus = self.focus.as_ref().map(|f| f.path());
                self.expanded.clear();
                self.expanded.insert(key(&root));
                self.root = Some(root.clone());
                self.focus = Some(root.clone());
                self.selection = Some(Selection::dir(root));
                self.scan = Some(h);
                self.error = None;
                self.error_list.clear();
                self.error_list_count = None;
                self.treemap.invalidate();
                self.pending_focus = old_focus.filter(|p| p.starts_with(&path) && p != &path);
                self.settings.last_path = Some(path.display().to_string());
                self.settings.save();
            }
            Err(e) => {
                self.error = Some(format!(
                    "Can't scan {}: {}",
                    path.display(),
                    reason(&e.to_string())
                ))
            }
        }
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

    fn scanning(&self) -> bool {
        self.scan
            .as_ref()
            .map(|s| !s.is_finished())
            .unwrap_or(false)
    }

    fn error_count(&self) -> u64 {
        self.scan.as_ref().map(|s| s.progress().errors).unwrap_or(0)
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
                if let Some(s) = &self.scan {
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
        });
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        let has_root = self.root.is_some();
        let scanning = self.scanning();
        let can_go_up = self.focus_parent().is_some();
        let errors = self.error_count();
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
                    for d in self.drives.get().to_vec() {
                        if drive_row(ui, &d, 330.0).clicked() {
                            cmds.push(Cmd::Scan(d.root.clone()));
                            ui.close();
                        }
                    }
                });
                if let Some(last) = self.settings.last_path.clone().filter(|_| !has_root) {
                    if ui.button(format!("Scan {last} again")).clicked() {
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

    fn toolbar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, cmds: &mut Vec<Cmd>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
            // Drive picker.
            let current = self
                .root
                .as_ref()
                .and_then(|r| {
                    r.path()
                        .components()
                        .next()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                })
                .unwrap_or_else(|| "Drive".into());
            egui::ComboBox::from_id_salt("drive")
                .selected_text(current)
                .width(70.0)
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
            if ui
                .button("Open folder…")
                .on_hover_text("Choose a folder to scan (Ctrl+O)")
                .clicked()
            {
                cmds.push(Cmd::OpenFolder);
            }
            if ui
                .add_enabled(self.root.is_some(), egui::Button::new("Rescan"))
                .on_hover_text("Scan again (F5)")
                .clicked()
            {
                cmds.push(Cmd::Rescan);
            }
            let can_up = self.focus_parent().is_some();
            if ui
                .add_enabled(can_up, egui::Button::new("Up"))
                .on_hover_text("Up one level (Alt+Up or Backspace)")
                .clicked()
            {
                cmds.push(Cmd::Up);
            }
            ui.separator();

            // Right side first so the breadcrumb gets the remaining width.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.threads_control(ui);
                ui.label("Threads");
                if self.scanning() {
                    ui.separator();
                    if ui
                        .button("Stop")
                        .on_hover_text("Stop the scan; what's been read so far stays")
                        .clicked()
                    {
                        cmds.push(Cmd::Cancel);
                    }
                    ui.spinner();
                }
                ui.separator();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    self.breadcrumb(ui, actions)
                });
            });
        });
    }

    fn breadcrumb(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(focus) = &self.focus else { return };
        egui::ScrollArea::horizontal()
            .id_salt("crumbs")
            .stick_to_right(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    ui.spacing_mut().button_padding = egui::vec2(4.0, 2.0);
                    let chain = focus.ancestry();
                    let n = chain.len();
                    for (i, node) in chain.into_iter().enumerate() {
                        let label = node.name.trim_end_matches('\\').to_string();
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

    fn status_bar(&self, ui: &mut egui::Ui, hover: Option<&str>, cmds: &mut Vec<Cmd>) {
        ui.horizontal(|ui| {
            let left = hover
                .map(str::to_owned)
                .or_else(|| self.selection.as_ref().map(|s| s.path().display().to_string()))
                .unwrap_or_else(|| "Ready".into());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let (Some(scan), Some(root)) = (&self.scan, &self.root) {
                    let p = scan.progress();
                    let counts = format!(
                        "{} files · {} folders · {}",
                        format::count(root.file_count()),
                        format::count(root.dir_count()),
                        format::bytes(root.size())
                    );
                    let state = if !p.finished {
                        format!("Scanning… {:.1} s, {} threads", p.elapsed.as_secs_f32(), p.threads)
                    } else if p.cancelled {
                        format!("Stopped after {:.1} s", p.elapsed.as_secs_f32())
                    } else {
                        format!("Scanned in {:.1} s with {} threads", p.elapsed.as_secs_f32(), p.threads)
                    };
                    if p.errors > 0 {
                        let text = RichText::new(format!("⚠ {} unreadable", format::count(p.errors)))
                            .color(ui.visuals().warn_fg_color)
                            .underline();
                        let r = ui
                            .add(egui::Button::new(text).frame(false))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Some folders couldn't be read, so their size isn't counted.\nClick to see which ones.");
                        if r.clicked() {
                            cmds.push(Cmd::ShowErrors);
                        }
                        ui.separator();
                    }
                    ui.label(counts);
                    ui.separator();
                    ui.weak(state);
                    ui.separator();
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(left).truncate());
                });
            });
        });
    }

    fn details(&self, ui: &mut egui::Ui) {
        let Some(sel) = &self.selection else { return };
        let (name, size, parent_size, files, folders, kind) = match &sel.file {
            Some((name, size)) => (
                name.to_string(),
                *size,
                sel.dir.size(),
                None,
                None,
                Category::from_name(name).label().to_string(),
            ),
            None => (
                sel.dir.name.to_string(),
                sel.dir.size(),
                sel.dir.parent().map(|p| p.size()).unwrap_or(sel.dir.size()),
                Some(sel.dir.file_count()),
                Some(sel.dir.dir_count()),
                match sel.dir.state() {
                    dtm_core::DirState::Error => "Folder · couldn't be read".to_string(),
                    _ => "Folder".to_string(),
                },
            ),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).strong().size(16.0));
            ui.weak(kind);
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            card(ui, "Size", &format::bytes(size));
            card(ui, "Of parent", &format::percent(size, parent_size));
            if let Some(f) = files {
                card(ui, "Files", &format::count(f));
            }
            if let Some(d) = folders {
                card(ui, "Folders", &format::count(d));
            }
        });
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
        reasons.sort_by(|a, b| b.1.cmp(&a.1));

        let mut open = true;
        let list = &self.error_list;
        let filter = &mut self.error_filter;
        egui::Window::new("Unreadable items")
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
                ui.add_space(10.0);
                ui.weak("Settings are saved in %APPDATA%\\DiskTreemap\\settings.json.");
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
                for d in self.drives.get().to_vec() {
                    if drive_row(ui, &d, width).clicked() {
                        cmds.push(Cmd::Scan(d.root.clone()));
                    }
                }
            });
            ui.add_space(12.0);
            if ui.add(egui::Button::new(RichText::new("Open folder…").size(14.0)).min_size(egui::vec2(140.0, 28.0))).clicked() {
                cmds.push(Cmd::OpenFolder);
            }
            if let Some(last) = self.settings.last_path.clone() {
                ui.add_space(8.0);
                if ui.link(format!("Scan {last} again")).clicked() {
                    cmds.push(Cmd::Scan(PathBuf::from(last)));
                }
            }
            if let Some(e) = &self.error {
                ui.add_space(12.0);
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        });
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

fn card(ui: &mut egui::Ui, label: &str, value: &str) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(label).small().weak());
                ui.label(RichText::new(value).size(15.0));
            });
        });
}

fn open_in_explorer(p: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", p.display()))
        .spawn();
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.scanning() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.resolve_pending_focus();
        let title = match &self.root {
            Some(r) => format!("{} — Disk Treemap", r.path().display()),
            None => "Disk Treemap".to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        let mut actions = Vec::new();
        let mut cmds = Vec::new();
        self.shortcuts(&ctx, &mut cmds);

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui, &mut cmds));
        if self.root.is_some() {
            egui::Panel::top("toolbar").show(ui, |ui| {
                ui.add_space(3.0);
                self.toolbar(ui, &mut actions, &mut cmds);
                ui.add_space(3.0);
            });
        }
        let hover = self.treemap.hover_text().map(str::to_owned);
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(1.0);
            self.status_bar(ui, hover.as_deref(), &mut cmds);
        });

        match (self.root.clone(), self.focus.clone()) {
            (Some(root), Some(focus)) => {
                egui::Panel::left("tree")
                    .resizable(true)
                    .default_size(340.0)
                    .show(ui, |ui| {
                        let reveal = std::mem::take(&mut self.reveal_in_tree);
                        tree::show(
                            ui,
                            &root,
                            &self.expanded,
                            self.selection.as_ref(),
                            reveal,
                            &mut actions,
                        );
                    });
                egui::CentralPanel::default().show(ui, |ui| {
                    if let Some(e) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    self.details(ui);
                    ui.add_space(6.0);
                    let finished = !self.scanning();
                    self.treemap
                        .show(ui, &focus, finished, self.selection.as_ref(), &mut actions);
                });
            }
            _ => {
                egui::CentralPanel::default().show(ui, |ui| self.empty_state(ui, &mut cmds));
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
