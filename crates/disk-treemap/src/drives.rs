//! Lists the drives on this machine, with label and free space, for the drive picker. On Linux,
//! the mounted filesystems that hold files (not /proc, /sys and the like).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
    /// "C:" style name; on Linux, the mount point.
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

#[cfg(windows)]
mod platform {
    use super::Drive;
    use std::path::PathBuf;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub fn query() -> Vec<Drive> {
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
                if unsafe { GetVolumeInformationW(p, Some(&mut name), None, None, None, None) }
                    .is_ok()
                {
                    let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                    label = String::from_utf16_lossy(&name[..n]);
                }
                let (mut free, mut total) = (0u64, 0u64);
                if unsafe { GetDiskFreeSpaceExW(p, None, Some(&mut total), Some(&mut free)) }
                    .is_ok()
                {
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
}

#[cfg(unix)]
mod platform {
    use super::Drive;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    /// Filesystems that hold files, as opposed to /proc, /sys, tmpfs, squashfs snaps and so on.
    const DISK_TYPES: &[&str] = &[
        "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "f2fs", "jfs", "reiserfs", "vfat", "exfat",
        "ntfs", "ntfs3", "fuseblk", "9p", "drvfs", "virtiofs", "nfs", "nfs4", "cifs", "smb3",
    ];
    /// Network filesystems can stall when the server is away: their free space isn't asked.
    const NETWORK_TYPES: &[&str] = &["nfs", "nfs4", "cifs", "smb3"];
    /// WSL's own plumbing, which isn't the user's files.
    const HIDDEN: &[&str] = &[
        "/mnt/wsl",
        "/mnt/wslg",
        "/usr/lib/wsl",
        "/init",
        "/boot/efi",
    ];

    pub fn query() -> Vec<Drive> {
        let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
            return vec![drive(Path::new("/"), "Root", true)];
        };
        let mut out: Vec<Drive> = Vec::new();
        for line in mounts.lines() {
            let mut f = line.split_whitespace();
            let (Some(_dev), Some(point), Some(fstype)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            let point = unescape(point);
            if !DISK_TYPES.contains(&fstype)
                || HIDDEN
                    .iter()
                    .any(|h| point == *h || point.starts_with(&format!("{h}/")))
                || out.iter().any(|d| d.root == Path::new(&point))
            {
                continue;
            }
            let network = NETWORK_TYPES.contains(&fstype);
            let label = match fstype {
                // WSL mounts Windows drives at /mnt/<letter>.
                "9p" | "drvfs" if point.starts_with("/mnt/") => "Windows drive",
                _ if network => "Network drive",
                _ if point == "/" => "Root",
                _ => "Local disk",
            };
            out.push(drive(Path::new(&point), label, !network));
        }
        out.sort_by(|a, b| {
            (a.root != Path::new("/"), &a.root).cmp(&(b.root != Path::new("/"), &b.root))
        });
        out
    }

    fn drive(root: &Path, label: &str, ask_space: bool) -> Drive {
        Drive {
            root: root.to_path_buf(),
            label: label.to_string(),
            space: if ask_space { space(root) } else { None },
        }
    }

    /// (free, total) bytes of the filesystem holding `p`.
    fn space(p: &Path) -> Option<(u64, u64)> {
        let c = CString::new(p.as_os_str().as_bytes()).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid C string and `st` a valid out-parameter.
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        let unit = st.f_frsize as u64;
        Some((st.f_bavail as u64 * unit, st.f_blocks as u64 * unit))
    }

    /// /proc/mounts writes spaces and the like as octal escapes (`\040`).
    fn unescape(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            let octal = |c: &u8| (b'0'..=b'7').contains(c);
            if b[i] == b'\\'
                && i + 3 < b.len()
                && b[i + 1] <= b'3'
                && b[i + 1..i + 4].iter().all(octal)
            {
                out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
                i += 4;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        PathBuf::from(std::ffi::OsStr::from_bytes(&out))
            .display()
            .to_string()
    }
}

/// The drive (or mount) that holds `path`: the one with the longest root that contains it.
pub fn holding<'d>(drives: &'d [Drive], path: &Path) -> Option<&'d Drive> {
    drives
        .iter()
        .filter(|d| path.starts_with(&d.root))
        .max_by_key(|d| d.root.as_os_str().len())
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
            self.list = platform::query();
            self.at = Some(Instant::now());
        }
        &self.list
    }
}
