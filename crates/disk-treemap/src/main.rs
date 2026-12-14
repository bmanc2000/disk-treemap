//! Disk Treemap desktop app.
//!
//! Usage: disk-treemap.exe [PATH] [--threads N]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
#[cfg(windows)]
mod backing;
mod blur;
mod breakdown;
mod drives;
mod icons;
mod scan;
mod settings;
mod style;
mod tree;
mod treemap;
mod wsl;

use eframe::egui_wgpu;
#[cfg(windows)]
use eframe::egui_wgpu::wgpu;
use std::path::PathBuf;

/// The app's icon, for every window: assets/icon.png (see scripts/make-icon.ps1).
pub fn app_icon() -> std::sync::Arc<eframe::egui::IconData> {
    static ICON: std::sync::OnceLock<std::sync::Arc<eframe::egui::IconData>> =
        std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let png = include_bytes!("../../../assets/icon.png");
        std::sync::Arc::new(eframe::icon_data::from_png_bytes(png).unwrap_or_default())
    })
    .clone()
}

#[derive(Debug, Default)]
pub struct Args {
    pub path: Option<PathBuf>,
    pub threads: Option<usize>,
}

fn parse_args() -> Args {
    let mut args = Args::default();
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        let s = a.to_string_lossy();
        if s == "--threads" || s == "-t" {
            args.threads = it.next().and_then(|v| v.to_string_lossy().parse().ok());
        } else if let Some(v) = s.strip_prefix("--threads=") {
            args.threads = v.parse().ok();
        } else if args.path.is_none() {
            // Explorer can pass `"C:\"` as `C:"` after quote processing; tidy that up.
            let cleaned = s.trim_end_matches('"').to_string();
            args.path = Some(PathBuf::from(cleaned));
        }
    }
    args
}

/// On Windows, use Direct3D 12, presenting through DirectComposition: that is what lets a
/// see-through window blend with the desktop pixel by pixel (Vulkan on Windows composites the
/// window over an opaque surface). See also `backing`. `WGPU_BACKEND` and
/// `WGPU_DX12_PRESENTATION_SYSTEM` still override this. Elsewhere, wgpu's defaults.
#[cfg(windows)]
fn wgpu_setup() -> egui_wgpu::WgpuSetupCreateNew {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    let desc = &mut setup.instance_descriptor;
    let env = |k| std::env::var_os(k).is_some();
    if !env("WGPU_BACKEND") {
        desc.backends = wgpu::Backends::DX12;
    }
    if !env("WGPU_DX12_PRESENTATION_SYSTEM") {
        desc.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    }
    setup
}

#[cfg(not(windows))]
fn wgpu_setup() -> egui_wgpu::WgpuSetupCreateNew {
    egui_wgpu::WgpuSetupCreateNew::without_display_handle()
}

/// Whether to open the windows through X11 rather than Wayland: by default only under WSL,
/// where WSLg's Wayland compositor mishandles the sub-surfaces winit draws its window frame
/// with (the title bar comes loose from the window, and a resize can make WSLg drop the
/// connection, which ends the app). Through XWayland, WSLg draws the frame itself.
/// `DISK_TREEMAP_DISPLAY=wayland` or `=x11` overrides this.
#[cfg(target_os = "linux")]
fn use_x11() -> bool {
    let var = |k| std::env::var_os(k).filter(|v| !v.is_empty());
    match var("DISK_TREEMAP_DISPLAY").map(|v| v.to_string_lossy().to_ascii_lowercase()) {
        Some(v) if v == "wayland" => return false,
        Some(v) if v == "x11" => return var("DISPLAY").is_some(),
        _ => {}
    }
    let wsl = var("WSL_DISTRO_NAME").is_some()
        || std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|s| s.to_ascii_lowercase().contains("microsoft"));
    wsl && var("DISPLAY").is_some()
}

#[cfg(target_os = "linux")]
fn event_loop_hook() -> Option<eframe::EventLoopBuilderHook> {
    use winit::platform::x11::EventLoopBuilderExtX11;
    use_x11().then(|| {
        Box::new(
            |builder: &mut eframe::EventLoopBuilder<eframe::UserEvent>| {
                builder.with_x11();
            },
        ) as eframe::EventLoopBuilderHook
    })
}

#[cfg(not(target_os = "linux"))]
fn event_loop_hook() -> Option<eframe::EventLoopBuilderHook> {
    None
}

fn main() -> eframe::Result {
    let args = parse_args();
    let options = eframe::NativeOptions {
        event_loop_builder: event_loop_hook(),
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([640.0, 400.0])
            .with_title("Disk Treemap")
            .with_icon(app_icon())
            // So it can let the desktop show through (View › See-through window). While that is
            // off, everything is painted opaque.
            .with_transparent(cfg!(windows)),
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(wgpu_setup()),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "Disk Treemap",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, args)))),
    )
}
