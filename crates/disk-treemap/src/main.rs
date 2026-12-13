//! Disk Treemap desktop app.
//!
//! Usage: disk-treemap.exe [PATH] [--threads N]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod blur;
mod breakdown;
mod drives;
mod icons;
mod settings;
mod style;
mod tree;
mod treemap;

use std::path::PathBuf;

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

fn main() -> eframe::Result {
    let args = parse_args();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([640.0, 400.0])
            .with_title("Disk Treemap")
            // So it can let the desktop show through (View › See-through window). While that is
            // off, everything is painted opaque.
            .with_transparent(true),
        ..Default::default()
    };
    eframe::run_native(
        "Disk Treemap",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, args)))),
    )
}
