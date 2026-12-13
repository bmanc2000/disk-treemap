//! Windows composites a window's own (GDI) surface under what the app presents, and fills it
//! white when the window is first shown. Presenting through DirectComposition (see
//! `main::wgpu_setup`), that shows wherever the app's pixels are translucent, so a see-through
//! window would show white instead of the desktop. Painting the surface black with GDI leaves its
//! alpha at zero, and winit's transparent windows honour that alpha: the desktop shows through.

use std::collections::HashMap;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    FillRect, GetDC, GetStockObject, ReleaseDC, BLACK_BRUSH, HBRUSH,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetWindowThreadProcessId, IsWindowVisible,
};

/// The class winit registers its windows under.
const WINIT_CLASS: &str = "Window Class";

/// Make the surface under each of this process's visible app windows transparent, unless it was
/// already done at the window's current size: `done` maps window handles to the client size they
/// were cleared at. (Windows keeps the old contents when a window is resized.) Returns how many
/// app windows are visible.
pub fn clear_windows(done: &mut HashMap<isize, (i32, i32)>) -> usize {
    let mut ours: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during this call, while `ours` is alive.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut ours as *mut Vec<HWND> as isize));
    }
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
