//! Lists the drives on this machine, with label and free space, for the drive picker.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;

#[derive(Clone, Debug)]
pub struct Drive {
    /// Root path, for example `C:\`.
    pub root: PathBuf,
    /// Volume label, or a description of the drive type when it has none.
    pub label: String,
    /// (free, total) bytes, when the drive is ready.
    pub space: Option<(u64, u64)>,
}

impl Drive {
    /// "C:" style name.
    pub fn letter(&self) -> String {
        self.root
            .display()
            .to_string()
            .trim_end_matches('\\')
            .to_string()
    }

    /// Fraction of the drive in use, 0..=1.
    pub fn used_fraction(&self) -> Option<f32> {
        self.space
            .filter(|(_, t)| *t > 0)
            .map(|(f, t)| 1.0 - f as f32 / t as f32)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn query() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = wide(&root);
        let p = PCWSTR(w.as_ptr());
        let kind = unsafe { GetDriveTypeW(p) };
        let type_name = match kind {
            DRIVE_REMOVABLE => "Removable drive",
            DRIVE_REMOTE => "Network drive",
            DRIVE_CDROM => "CD/DVD drive",
            _ => "Local disk",
        };
        // Network drives can stall for seconds when disconnected: don't query them.
        let (mut label, mut space) = (String::new(), None);
        if kind != DRIVE_REMOTE {
            let mut name = [0u16; 261];
            if unsafe { GetVolumeInformationW(p, Some(&mut name), None, None, None, None) }.is_ok()
            {
                let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                label = String::from_utf16_lossy(&name[..n]);
            }
            let (mut free, mut total) = (0u64, 0u64);
            if unsafe { GetDiskFreeSpaceExW(p, None, Some(&mut total), Some(&mut free)) }.is_ok() {
                space = Some((free, total));
            }
        }
        if label.is_empty() {
            label = type_name.to_string();
        }
        out.push(Drive {
            root: PathBuf::from(root),
            label,
            space,
        });
    }
    out
}

/// Drive list, refreshed at most every few seconds (it's read every frame a menu is open).
#[derive(Default)]
pub struct Drives {
    list: Vec<Drive>,
    at: Option<Instant>,
}

impl Drives {
    pub fn get(&mut self) -> &[Drive] {
        if self
            .at
            .map(|t| t.elapsed() > Duration::from_secs(5))
            .unwrap_or(true)
        {
            self.list = query();
            self.at = Some(Instant::now());
        }
        &self.list
    }
}
