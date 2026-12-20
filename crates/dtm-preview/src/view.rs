//! The preview window: runs a scan and paints a compact treemap with GDI.

use crate::{dll_instance, log, settings};
use dtm_core::{format, Category, DirNode, ScanHandle, ScanOptions, Scanner};
use dtm_layout::{layout, NestedOptions, Rect as LRect, Tile, TileKind};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{w, HSTRING, PCWSTR};

const CLASS_NAME: PCWSTR = w!("DiskTreemapPreviewWnd");
const TIMER_ID: usize = 1;

/// Colours supplied by Explorer through IPreviewHandlerVisuals (COLORREF values).
#[derive(Default, Clone, Copy)]
pub struct Colors {
    pub background: Option<u32>,
    pub text: Option<u32>,
}

/// Owns the preview child window. Dropping it destroys the window, which frees the state
/// and cancels the scan.
pub struct ViewWindow {
    hwnd: isize,
}

impl ViewWindow {
    pub fn create(
        parent: HWND,
        rect: RECT,
        path: PathBuf,
        colors: Colors,
    ) -> windows_core::Result<Self> {
        register_class();
        let state = Box::into_raw(Box::new(State::new(path, colors)));
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS_NAME,
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                Some(parent),
                None,
                Some(dll_instance()),
                Some(state as *const c_void),
            )
        };
        let hwnd = match hwnd {
            Ok(h) => h,
            Err(e) => {
                drop(unsafe { Box::from_raw(state) });
                log::line(&format!("CreateWindowExW failed: {e}"));
                return Err(e);
            }
        };
        unsafe {
            SetTimer(Some(hwnd), TIMER_ID, 150, None);
        }
        Ok(Self {
            hwnd: hwnd.0 as isize,
        })
    }

    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }

    pub fn reparent(&self, parent: HWND, rect: RECT) {
        unsafe {
            let _ = SetParent(self.hwnd(), Some(parent));
        }
        self.set_rect(rect);
    }

    pub fn set_rect(&self, r: RECT) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd(),
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

impl Drop for ViewWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd());
        }
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: dll_instance(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            log::line("RegisterClassExW failed");
        }
    });
}

struct State {
    path: PathBuf,
    title: String,
    scan: Option<ScanHandle>,
    error: Option<String>,
    colors: Colors,
    tiles: Vec<Tile>,
    tiles_rect: (i32, i32, i32, i32),
    last_layout: Option<Instant>,
    final_layout: bool,
    final_painted: bool,
    link: RECT,
    hover_link: bool,
}

impl State {
    fn new(path: PathBuf, colors: Colors) -> Self {
        let s = settings::load();
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let (scan, error) = match Scanner::start(
            &path,
            ScanOptions {
                threads: s.threads,
                time_limit: Some(s.time_limit),
                ..Default::default()
            },
        ) {
            Ok(h) => (Some(h), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Self {
            path,
            title,
            scan,
            error,
            colors,
            tiles: Vec::new(),
            tiles_rect: (0, 0, 0, 0),
            last_layout: None,
            final_layout: false,
            final_painted: false,
            link: RECT::default(),
            hover_link: false,
        }
    }

    fn root(&self) -> Option<&Arc<DirNode>> {
        self.scan.as_ref().map(|s| s.root())
    }

    fn finished(&self) -> bool {
        self.scan.as_ref().map(|s| s.is_finished()).unwrap_or(true)
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(s) = &self.scan {
            s.cancel();
        }
    }
}

unsafe fn state<'a>(hwnd: HWND) -> Option<&'a mut State> {
    unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
        p.as_mut()
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCREATE => {
                let cs = &*(lp.0 as *const CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_NCDESTROY => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if !p.is_null() {
                    drop(Box::from_raw(p));
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                if let Some(s) = state(hwnd) {
                    paint(hwnd, s);
                } else {
                    let mut ps = PAINTSTRUCT::default();
                    BeginPaint(hwnd, &mut ps);
                    let _ = EndPaint(hwnd, &ps);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if let Some(s) = state(hwnd) {
                    if s.final_painted {
                        let _ = KillTimer(Some(hwnd), TIMER_ID);
                    } else {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if let Some(s) = state(hwnd) {
                    let pt = POINT {
                        x: (lp.0 & 0xFFFF) as i16 as i32,
                        y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
                    };
                    let over = PtInRect(&s.link, pt).as_bool();
                    if over != s.hover_link {
                        s.hover_link = over;
                        let _ = InvalidateRect(Some(hwnd), Some(&s.link), false);
                    }
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if state(hwnd).map(|s| s.hover_link).unwrap_or(false) {
                    if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(Some(c));
                    }
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_LBUTTONUP => {
                let target = state(hwnd).and_then(|s| s.hover_link.then(|| s.path.clone()));
                if let Some(path) = target {
                    open_in_app(&path);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn open_in_app(path: &std::path::Path) {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(Some(HMODULE(dll_instance().0)), &mut buf) } as usize;
    let dll = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
    let exe = dll.with_file_name("disk-treemap.exe");
    let mut arg = path.display().to_string();
    if arg.ends_with('\\') {
        arg.push('\\'); // keep `"C:\"` from escaping the closing quote
    }
    log::line(&format!("open app {} {arg}", exe.display()));
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(exe.as_os_str()),
            &HSTRING::from(format!("\"{arg}\"")),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------------------------

fn rgb(c: [u8; 3]) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
}

fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xFF) as f32;
    let mix = |s: u32| ((ch(a, s) * t + ch(b, s) * (1.0 - t)).round() as u32) << s;
    mix(0) | mix(8) | mix(16)
}

fn luminance(c: u32) -> f32 {
    let r = (c & 0xFF) as f32;
    let g = ((c >> 8) & 0xFF) as f32;
    let b = ((c >> 16) & 0xFF) as f32;
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
}

struct Pal {
    bg: u32,
    fg: u32,
    muted: u32,
    border: u32,
    accent: u32,
    small: u32,
    dark: bool,
}

struct Fonts {
    title: HFONT,
    body: HFONT,
    small: HFONT,
}

impl Fonts {
    fn new(scale: f32) -> Self {
        let mk = |px: f32, weight: i32| unsafe {
            CreateFontW(
                -(px * scale).round() as i32,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            )
        };
        Self {
            title: mk(16.0, 600),
            body: mk(12.0, 400),
            small: mk(11.0, 400),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.title.into());
            let _ = DeleteObject(self.body.into());
            let _ = DeleteObject(self.small.into());
        }
    }
}

fn fill(dc: HDC, r: RECT, color: u32) {
    unsafe {
        let b = CreateSolidBrush(COLORREF(color));
        FillRect(dc, &r, b);
        let _ = DeleteObject(b.into());
    }
}

fn frame(dc: HDC, r: RECT, color: u32) {
    unsafe {
        let b = CreateSolidBrush(COLORREF(color));
        FrameRect(dc, &r, b);
        let _ = DeleteObject(b.into());
    }
}

fn text(dc: HDC, s: &str, mut r: RECT, color: u32, font: HFONT, flags: DRAW_TEXT_FORMAT) {
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    if wide.is_empty() {
        return;
    }
    unsafe {
        let old = SelectObject(dc, font.into());
        SetTextColor(dc, COLORREF(color));
        DrawTextW(
            dc,
            &mut wide,
            &mut r,
            flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER,
        );
        SelectObject(dc, old);
    }
}

fn text_width(dc: HDC, s: &str, font: HFONT) -> i32 {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe {
        let old = SelectObject(dc, font.into());
        let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
        SelectObject(dc, old);
    }
    size.cx
}

fn to_rect(r: &LRect) -> RECT {
    RECT {
        left: r.x.round() as i32,
        top: r.y.round() as i32,
        right: (r.x + r.w).round() as i32,
        bottom: (r.y + r.h).round() as i32,
    }
}

fn paint(hwnd: HWND, s: &mut State) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right.max(1), rc.bottom.max(1));
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mem, bmp.into());
        SetBkMode(mem, TRANSPARENT);

        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let finished_before = s.finished();
        draw(mem, w, h, scale, s);
        if finished_before && s.final_layout {
            s.final_painted = true;
        }

        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

fn palette(colors: &Colors) -> Pal {
    let bg = colors
        .background
        .unwrap_or_else(|| unsafe { GetSysColor(COLOR_WINDOW) });
    let fg = colors
        .text
        .unwrap_or_else(|| unsafe { GetSysColor(COLOR_WINDOWTEXT) });
    let dark = luminance(bg) < 0.5;
    Pal {
        bg,
        fg,
        muted: blend(fg, bg, 0.6),
        border: blend(fg, bg, 0.22),
        accent: if dark {
            rgb([0x60, 0xA5, 0xFA])
        } else {
            rgb([0x00, 0x5F, 0xB8])
        },
        small: blend(fg, bg, 0.14),
        dark,
    }
}

fn draw(dc: HDC, w: i32, h: i32, scale: f32, s: &mut State) {
    let px = |v: f32| (v * scale).round() as i32;
    let pal = palette(&s.colors);
    let fonts = Fonts::new(scale);
    fill(
        dc,
        RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        },
        pal.bg,
    );

    let m = px(12.0);
    let mut y = m;

    // Header: folder name and total size.
    let size_text = s
        .root()
        .map(|r| format::bytes(r.size()))
        .unwrap_or_default();
    let sw = text_width(dc, &size_text, fonts.body);
    text(
        dc,
        &size_text,
        RECT {
            left: w - m - sw,
            top: y,
            right: w - m,
            bottom: y + px(22.0),
        },
        pal.muted,
        fonts.body,
        DT_RIGHT,
    );
    text(
        dc,
        &s.title,
        RECT {
            left: m,
            top: y,
            right: w - m - sw - px(8.0),
            bottom: y + px(22.0),
        },
        pal.fg,
        fonts.title,
        DT_LEFT,
    );
    y += px(24.0);

    // Status line.
    let status = match (&s.error, &s.scan) {
        (Some(e), _) => format!("Can't read this folder: {e}"),
        (None, Some(scan)) => {
            let p = scan.progress();
            let root = scan.root();
            if !p.finished {
                format!(
                    "Scanning… {} files · {:.1} s",
                    format::count(root.file_count()),
                    p.elapsed.as_secs_f32()
                )
            } else if p.timed_out {
                format!(
                    "Partial: stopped after {:.0} s · {} files",
                    p.elapsed.as_secs_f32(),
                    format::count(root.file_count())
                )
            } else {
                format!(
                    "{} files · {} folders · {:.1} s",
                    format::count(root.file_count()),
                    format::count(root.dir_count()),
                    p.elapsed.as_secs_f32()
                )
            }
        }
        _ => String::new(),
    };
    text(
        dc,
        &status,
        RECT {
            left: m,
            top: y,
            right: w - m,
            bottom: y + px(18.0),
        },
        pal.muted,
        fonts.small,
        DT_LEFT,
    );
    y += px(24.0);

    let Some(root) = s.root().cloned() else {
        return;
    };

    // Treemap.
    let link_h = px(20.0);
    let list_min = px(110.0);
    let tw = (w - 2 * m).max(0);
    let th = ((h - y - list_min - link_h - m * 2) as f32)
        .max(80.0 * scale)
        .min(tw as f32 * 0.9) as i32;
    let tm = RECT {
        left: m,
        top: y,
        right: m + tw,
        bottom: y + th,
    };
    relayout_if_needed(s, &root, tm, scale);
    draw_tiles(dc, &s.tiles, &pal, &fonts, scale);
    frame(dc, tm, pal.border);
    y += th + px(12.0);

    // Largest items.
    let link_top = h - m - link_h;
    if y + px(18.0) < link_top {
        text(
            dc,
            "Largest items",
            RECT {
                left: m,
                top: y,
                right: w - m,
                bottom: y + px(18.0),
            },
            pal.muted,
            fonts.small,
            DT_LEFT,
        );
        y += px(20.0);
        let row_h = px(18.0);
        let max_rows = ((link_top - y - px(6.0)) / row_h).clamp(0, 8) as usize;
        for (name, size, color) in largest(&root, max_rows) {
            let sw = text_width(dc, &format::bytes(size), fonts.body);
            let sq = px(9.0);
            fill(
                dc,
                RECT {
                    left: m,
                    top: y + (row_h - sq) / 2,
                    right: m + sq,
                    bottom: y + (row_h + sq) / 2,
                },
                color.unwrap_or(pal.small),
            );
            text(
                dc,
                &name,
                RECT {
                    left: m + sq + px(6.0),
                    top: y,
                    right: w - m - sw - px(8.0),
                    bottom: y + row_h,
                },
                pal.fg,
                fonts.body,
                DT_LEFT,
            );
            text(
                dc,
                &format::bytes(size),
                RECT {
                    left: w - m - sw,
                    top: y,
                    right: w - m,
                    bottom: y + row_h,
                },
                pal.muted,
                fonts.body,
                DT_RIGHT,
            );
            y += row_h;
        }
    }

    // Link.
    let label = "Open in Disk Treemap  ↗";
    let lw = text_width(dc, label, fonts.body);
    s.link = RECT {
        left: m,
        top: link_top,
        right: m + lw,
        bottom: link_top + link_h,
    };
    text(dc, label, s.link, pal.accent, fonts.body, DT_LEFT);
    if s.hover_link {
        fill(
            dc,
            RECT {
                left: m,
                top: s.link.bottom - px(3.0),
                right: m + lw,
                bottom: s.link.bottom - px(2.0),
            },
            pal.accent,
        );
    }
    let _ = pal.dark;
}

fn relayout_if_needed(s: &mut State, root: &Arc<DirNode>, tm: RECT, scale: f32) {
    let key = (tm.left, tm.top, tm.right, tm.bottom);
    let finished = s.finished();
    let stale = s
        .last_layout
        .map(|t| t.elapsed() > Duration::from_millis(250))
        .unwrap_or(true);
    let need = key != s.tiles_rect || (!finished && stale) || (finished && !s.final_layout);
    if !need {
        return;
    }
    let opts = NestedOptions {
        header: (14.0 * scale) as f64,
        padding: (2.0 * scale) as f64,
        label_depth: 2,
        min_side: (3.0 * scale) as f64,
        max_depth: 3,
        max_tiles: 4000,
    };
    // The root has no label strip, so it fills the area exactly.
    let b = LRect::new(
        tm.left as f64,
        tm.top as f64,
        (tm.right - tm.left) as f64,
        (tm.bottom - tm.top) as f64,
    );
    s.tiles = layout(root, b, &opts);
    s.tiles_rect = key;
    s.last_layout = Some(Instant::now());
    s.final_layout = finished;
}

fn draw_tiles(dc: HDC, tiles: &[Tile], pal: &Pal, fonts: &Fonts, scale: f32) {
    let px = |v: f32| (v * scale).round() as i32;
    for t in tiles.iter().skip(1) {
        let r = to_rect(&t.rect);
        if r.right - r.left < 1 || r.bottom - r.top < 1 {
            continue;
        }
        match &t.kind {
            TileKind::Dir(_) => {
                let shade = (0.05 + 0.035 * t.depth.min(4) as f32).min(0.2);
                fill(dc, r, blend(pal.fg, pal.bg, shade));
                frame(dc, r, pal.border);
                if t.header > 0.0 {
                    let label = format!("{}  {}", t.name, format::bytes(t.size));
                    let hr = RECT {
                        left: r.left + px(3.0),
                        top: r.top,
                        right: r.right - px(2.0),
                        bottom: r.top + t.header as i32,
                    };
                    text(dc, &label, hr, pal.fg, fonts.small, DT_LEFT);
                }
            }
            TileKind::File(cat) => {
                let (bgc, fgc) = cat.colors();
                fill(dc, r, rgb(bgc));
                frame(dc, r, pal.bg);
                if r.right - r.left > px(36.0) && r.bottom - r.top > px(15.0) {
                    let tr = RECT {
                        left: r.left + px(3.0),
                        top: r.top + px(1.0),
                        right: r.right - px(2.0),
                        bottom: r.top + px(15.0),
                    };
                    text(dc, &t.name, tr, rgb(fgc), fonts.small, DT_LEFT);
                }
            }
            TileKind::Small { category, .. } => {
                let c = match category {
                    Some(c) => blend(rgb(c.colors().0), pal.bg, 0.65),
                    None => pal.small,
                };
                fill(dc, r, c);
                frame(dc, r, pal.bg);
            }
        }
    }
}

/// Largest direct children (folders and files), biggest first.
fn largest(root: &Arc<DirNode>, n: usize) -> Vec<(String, u64, Option<u32>)> {
    let mut items: Vec<(String, u64, Option<u32>)> = root
        .children()
        .iter()
        .map(|d| (format!("{}\\", d.name), d.size(), None))
        .collect();
    items.extend(root.files().iter().map(|f| {
        (
            f.name.to_string(),
            f.size,
            Some(rgb(Category::from_name(&f.name).colors().0)),
        )
    }));
    items.sort_by_key(|x| std::cmp::Reverse(x.1));
    items.truncate(n);
    items
}
