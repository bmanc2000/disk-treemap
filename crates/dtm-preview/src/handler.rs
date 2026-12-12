//! The COM object Explorer talks to.

use crate::{log, view};
use std::path::PathBuf;
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Ole::{
    IObjectWithSite, IObjectWithSite_Impl, IOleWindow, IOleWindow_Impl,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithFile_Impl};
use windows::Win32::UI::Shell::{
    IInitializeWithItem, IInitializeWithItem_Impl, IPreviewHandler, IPreviewHandlerVisuals,
    IPreviewHandlerVisuals_Impl, IPreviewHandler_Impl, IShellItem, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::MSG;
use windows_core::{implement, IUnknown, Interface, Ref, BOOL, GUID, PCWSTR};

/// Wrapper to keep apartment-bound COM pointers inside a `Send + Sync` object. The preview
/// handler is only ever called on prevhost's single STA thread.
struct StaOnly<T>(T);
unsafe impl<T> Send for StaOnly<T> {}
unsafe impl<T> Sync for StaOnly<T> {}

#[derive(Default)]
struct Inner {
    path: Option<PathBuf>,
    parent: isize,
    rect: RECT,
    view: Option<view::ViewWindow>,
    site: Option<StaOnly<IUnknown>>,
    colors: view::Colors,
}

#[implement(
    IPreviewHandler,
    IPreviewHandlerVisuals,
    IInitializeWithItem,
    IInitializeWithFile,
    IObjectWithSite,
    IOleWindow
)]
pub struct PreviewHandler {
    inner: Mutex<Inner>,
}

impl PreviewHandler {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl IInitializeWithItem_Impl for PreviewHandler_Impl {
    fn Initialize(&self, psi: Ref<IShellItem>, _mode: u32) -> windows_core::Result<()> {
        let item = psi.ok()?;
        let path = unsafe {
            let p = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        };
        log::line(&format!("InitializeWithItem {path}"));
        self.lock().path = Some(PathBuf::from(path));
        Ok(())
    }
}

impl IInitializeWithFile_Impl for PreviewHandler_Impl {
    fn Initialize(&self, path: &PCWSTR, _mode: u32) -> windows_core::Result<()> {
        let path = unsafe { path.to_string().unwrap_or_default() };
        log::line(&format!("InitializeWithFile {path}"));
        self.lock().path = Some(PathBuf::from(path));
        Ok(())
    }
}

impl IPreviewHandler_Impl for PreviewHandler_Impl {
    fn SetWindow(&self, hwnd: HWND, prc: *const RECT) -> windows_core::Result<()> {
        let mut inner = self.lock();
        inner.parent = hwnd.0 as isize;
        if !prc.is_null() {
            inner.rect = unsafe { *prc };
        }
        if let Some(v) = &inner.view {
            v.reparent(hwnd, inner.rect);
        }
        Ok(())
    }

    fn SetRect(&self, prc: *const RECT) -> windows_core::Result<()> {
        if prc.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let mut inner = self.lock();
        inner.rect = unsafe { *prc };
        if let Some(v) = &inner.view {
            v.set_rect(inner.rect);
        }
        Ok(())
    }

    fn DoPreview(&self) -> windows_core::Result<()> {
        let mut inner = self.lock();
        if inner.view.is_some() {
            return Ok(());
        }
        let Some(path) = inner.path.clone() else {
            return Err(E_FAIL.into());
        };
        log::line(&format!("DoPreview {}", path.display()));
        let parent = HWND(inner.parent as *mut _);
        let v = view::ViewWindow::create(parent, inner.rect, path, inner.colors)?;
        inner.view = Some(v);
        Ok(())
    }

    fn Unload(&self) -> windows_core::Result<()> {
        let mut inner = self.lock();
        inner.view = None; // Drop destroys the window and cancels the scan.
        inner.path = None;
        Ok(())
    }

    fn SetFocus(&self) -> windows_core::Result<()> {
        if let Some(v) = &self.lock().view {
            unsafe {
                let _ = SetFocus(Some(v.hwnd()));
            }
        }
        Ok(())
    }

    fn QueryFocus(&self) -> windows_core::Result<HWND> {
        let h = unsafe { GetFocus() };
        if h.0.is_null() {
            Err(windows_core::Error::from_thread())
        } else {
            Ok(h)
        }
    }

    fn TranslateAccelerator(&self, _msg: *const MSG) -> windows_core::Result<()> {
        Err(S_FALSE.into())
    }
}

impl IPreviewHandlerVisuals_Impl for PreviewHandler_Impl {
    fn SetBackgroundColor(&self, color: COLORREF) -> windows_core::Result<()> {
        self.lock().colors.background = Some(color.0);
        Ok(())
    }
    fn SetFont(
        &self,
        _plf: *const windows::Win32::Graphics::Gdi::LOGFONTW,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetTextColor(&self, color: COLORREF) -> windows_core::Result<()> {
        self.lock().colors.text = Some(color.0);
        Ok(())
    }
}

impl IObjectWithSite_Impl for PreviewHandler_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> windows_core::Result<()> {
        self.lock().site = site.cloned().map(StaOnly);
        Ok(())
    }

    fn GetSite(
        &self,
        riid: *const GUID,
        ppv: *mut *mut core::ffi::c_void,
    ) -> windows_core::Result<()> {
        match &self.lock().site {
            Some(s) => unsafe { s.0.query(riid, ppv).ok() },
            None => {
                if !ppv.is_null() {
                    unsafe { *ppv = std::ptr::null_mut() };
                }
                Err(E_FAIL.into())
            }
        }
    }
}

impl IOleWindow_Impl for PreviewHandler_Impl {
    fn GetWindow(&self) -> windows_core::Result<HWND> {
        match &self.lock().view {
            Some(v) => Ok(v.hwnd()),
            None => Err(E_FAIL.into()),
        }
    }

    fn ContextSensitiveHelp(&self, _enter: BOOL) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}
