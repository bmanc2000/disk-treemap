//! Housekeeping for the app's windows on Windows.
//!
//! Floating panels: their windows are owned by the main window, as Qt's floating dock widgets
//! are, so they stay above it, minimize with it and have no taskbar buttons of their own. They
//! have no Windows title bar (the panel's own title bar moves them), so they get the rounded
//! corners and shadow a titled window has. While a panel is dragged, the app reads the cursor and
//! the mouse button from Windows directly, whichever window has the mouse.
//!
//! See-through: Windows composites a window's own (GDI) surface under what the app presents, and fills it
//! white when the window is first shown. Presenting through DirectComposition (see
//! `main::wgpu_setup`), that shows wherever the app's pixels are translucent, so a see-through
//! window would show white instead of the desktop. Painting the surface black with GDI leaves its
//! alpha at zero, and winit's transparent windows honour that alpha: the desktop shows through.

use std::collections::HashMap;
use windows::core::BOOL;
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    FillRect, GetDC, GetStockObject, ReleaseDC, BLACK_BRUSH, HBRUSH,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsWindowVisible, SetWindowLongPtrW, GWLP_HWNDPARENT,
};

/// The class winit registers its windows under.
const WINIT_CLASS: &str = "Window Class";

/// Where the mouse cursor is on the screen, in pixels.
pub fn cursor_px() -> Option<(f32, f32)> {
    let mut p = POINT::default();
    // SAFETY: `p` is a valid out-parameter.
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x as f32, p.y as f32))
}

/// Whether the left mouse button is down now (not as of the last message).
pub fn left_button_down() -> bool {
    // SAFETY: no pointers involved.
    (unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16 & 0x8000) != 0
}

/// This process's visible app windows.
fn app_windows() -> Vec<HWND> {
    let mut ours: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during this call, while `ours` is alive.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut ours as *mut Vec<HWND> as isize));
    }
    ours
}

/// Make `main` the owner of every other visible app window (the floating panels). Returns how
/// many app windows are visible.
pub fn own_panel_windows(main: isize) -> usize {
    let ours = app_windows();
    for h in &ours {
        if h.0 as isize == main {
            continue;
        }
        // SAFETY: `h` is a live top-level window of this process and `main` its main window;
        // for a top-level window GWLP_HWNDPARENT is its owner.
        unsafe {
            if GetWindowLongPtrW(*h, GWLP_HWNDPARENT) != main {
                SetWindowLongPtrW(*h, GWLP_HWNDPARENT, main);
                // Rounded corners, and (with a 1-pixel frame) the shadow of a titled window.
                let round: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    *h,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &round as *const _ as *const _,
                    std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
                );
                let margins = MARGINS {
                    cxLeftWidth: 1,
                    cxRightWidth: 1,
                    cyTopHeight: 1,
                    cyBottomHeight: 1,
                };
                let _ = DwmExtendFrameIntoClientArea(*h, &margins);
            }
        }
    }
    ours.len()
}

/// Make the surface under each of this process's visible app windows transparent, unless it was
/// already done at the window's current size: `done` maps window handles to the client size they
/// were cleared at. (Windows keeps the old contents when a window is resized.) Returns how many
/// app windows are visible.
pub fn clear_windows(done: &mut HashMap<isize, (i32, i32)>) -> usize {
    let ours = app_windows();
    let visible = ours.len();
    for h in ours {
        // SAFETY: `h` is a live window of this process; the DC is released before returning.
        unsafe {
            let mut r = RECT::default();
            if GetClientRect(h, &mut r).is_err() {
                continue;
            }
            let size = (r.right - r.left, r.bottom - r.top);
            if done.get(&(h.0 as isize)) == Some(&size) {
                continue;
            }
            let dc = GetDC(Some(h));
            if dc.is_invalid() {
                continue;
            }
            let filled = FillRect(dc, &r, HBRUSH(GetStockObject(BLACK_BRUSH).0)) != 0;
            ReleaseDC(Some(h), dc);
            // Only once it worked, so a failure is tried again.
            if filled {
                done.insert(h.0 as isize, size);
            }
        }
    }
    visible
}

unsafe extern "system" fn collect(h: HWND, data: LPARAM) -> BOOL {
    let mut pid = 0;
    let mut buf = [0u16; 64];
    // SAFETY: `data` is the `Vec<HWND>` passed to `EnumWindows` above.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == GetCurrentProcessId() && IsWindowVisible(h).as_bool() {
            let n = GetClassNameW(h, &mut buf).max(0) as usize;
            if String::from_utf16_lossy(&buf[..n]) == WINIT_CLASS {
                (*(data.0 as *mut Vec<HWND>)).push(h);
            }
        }
    }
    true.into()
}
