//! Linux mounted filesystems that hold files (not /proc, /sys, tmpfs, snaps and the like), from
//! `/proc/mounts`. Used by the WSL server to offer a distro's disks; parsing works on any
//! platform, reading the live list and free space needs Unix.

/// What a mount is, for labels and for what to leave out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountKind {
    /// The root filesystem, `/`.
    Root,
    /// Another local disk.
    Local,
    /// A network filesystem (NFS, SMB). Its free space isn't asked: that can stall.
    Network,
    /// A Windows drive that WSL mounts under `/mnt` (`drvfs`/`9p`). The WSL server leaves these
    /// out: the Windows app scans them natively, much faster.
    WindowsDrive,
}

impl MountKind {
    pub fn label(self) -> &'static str {
        match self {
            MountKind::Root => "Root",
            MountKind::Local => "Local disk",
            MountKind::Network => "Network drive",
            MountKind::WindowsDrive => "Windows drive",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    /// Mount point, for example `/` or `/mnt/data`.
    pub point: String,
    /// What is mounted: a block device such as `/dev/sdd`, or a source such as `C:\`.
    pub device: String,
    pub fstype: String,
    pub kind: MountKind,
    /// (free, total) bytes, when known.
    pub space: Option<(u64, u64)>,
}

/// Filesystems that hold files.
const DISK_TYPES: &[&str] = &[
    "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "f2fs", "jfs", "reiserfs", "vfat", "exfat",
    "ntfs", "ntfs3", "fuseblk", "9p", "drvfs", "virtiofs", "nfs", "nfs4", "cifs", "smb3",
];
const NETWORK_TYPES: &[&str] = &["nfs", "nfs4", "cifs", "smb3"];
/// WSL's own plumbing, which isn't the user's files.
const HIDDEN: &[&str] = &[
    "/mnt/wsl",
    "/mnt/wslg",
    "/usr/lib/wsl",
    "/init",
    "/boot/efi",
];

/// The mounts in `/proc/mounts` text that hold files, root first, then by mount point. Each
/// mount point appears once, and each block device once, at its shortest mount point: a bind
/// mount (WSL's `/snap`, say) is the same filesystem, which a scan of the other already covers.
/// `space` is left empty.
pub fn parse(proc_mounts: &str) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    for line in proc_mounts.lines() {
        let mut f = line.split_whitespace();
        let (Some(device), Some(point), Some(fstype)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let point = unescape(point);
        if !DISK_TYPES.contains(&fstype)
            || HIDDEN
                .iter()
                .any(|h| point == *h || point.starts_with(&format!("{h}/")))
            || out.iter().any(|m| m.point == point)
        {
            continue;
        }
        let kind = match fstype {
            "9p" | "drvfs" if point.starts_with("/mnt/") => MountKind::WindowsDrive,
            _ if NETWORK_TYPES.contains(&fstype) => MountKind::Network,
            _ if point == "/" => MountKind::Root,
            _ => MountKind::Local,
        };
        out.push(Mount {
            point,
            device: unescape(device),
            fstype: fstype.to_string(),
            kind,
            space: None,
        });
    }
    out.sort_by_key(|m| m.point.len());
    let mut devices: Vec<&str> = Vec::new();
    let mut keep = vec![true; out.len()];
    for (i, m) in out.iter().enumerate() {
        if m.device.starts_with("/dev/") {
            keep[i] = !devices.contains(&m.device.as_str());
            devices.push(&m.device);
        }
    }
    let mut keep = keep.into_iter();
    out.retain(|_| keep.next().unwrap_or(true));
    out.sort_by(|a, b| (a.point != "/", &a.point).cmp(&(b.point != "/", &b.point)));
    out
}

/// The mount that holds `path` (an absolute path): the one with the longest mount point that
/// contains it, whole path components only (`/mnt/c` holds `/mnt/c/x`, not `/mnt/cd`).
pub fn holding<'m>(mounts: &'m [Mount], path: &str) -> Option<&'m Mount> {
    mounts
        .iter()
        .filter(|m| {
            let p = m.point.trim_end_matches('/');
            path == m.point
                || path
                    .strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|m| m.point.len())
}

/// `/proc/mounts` writes spaces and the like as octal escapes (`\040`).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let octal = |c: &u8| (b'0'..=b'7').contains(c);
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1] <= b'3' && b[i + 1..i + 4].iter().all(octal)
        {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The live list of mounts that hold files, with free space (not asked of network mounts).
#[cfg(unix)]
pub fn list() -> Vec<Mount> {
    let Ok(text) = std::fs::read_to_string("/proc/mounts") else {
        return vec![Mount {
            point: "/".into(),
            device: String::new(),
            fstype: String::new(),
            kind: MountKind::Root,
            space: space(std::path::Path::new("/")),
        }];
    };
    let mut mounts = parse(&text);
    for m in &mut mounts {
        if m.kind != MountKind::Network {
            m.space = space(std::path::Path::new(&m.point));
        }
    }
    mounts
}

/// (free, total) bytes of the filesystem holding `path`.
#[cfg(unix)]
pub fn space(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `st` a valid out-parameter.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let unit = st.f_frsize as u64;
    Some((st.f_bavail as u64 * unit, st.f_blocks as u64 * unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WSL: &str = "\
none /mnt/wsl tmpfs rw,relatime 0 0
/dev/sdd / ext4 rw,relatime,discard,errors=remount-ro,data=ordered 0 0
sysfs /sys sysfs rw,nosuid,nodev,noexec,relatime 0 0
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
drivers /usr/lib/wsl/drivers 9p ro,nosuid,nodev,noatime 0 0
C:\\134 /mnt/c 9p rw,noatime,dirsync,aname=drvfs 0 0
/dev/sde /mnt/my\\040data ext4 rw,relatime 0 0
/dev/sdd /mnt/wslg/distro ext4 ro,relatime 0 0
server:/x /net/x nfs4 rw 0 0
/dev/sdd /snap ext4 rw,relatime 0 0
/dev/sdd / ext4 rw,relatime 0 0
";

    #[test]
    fn parses_wsl_mounts() {
        let m = parse(WSL);
        let got: Vec<(&str, MountKind)> = m.iter().map(|m| (m.point.as_str(), m.kind)).collect();
        assert_eq!(
            got,
            [
                ("/", MountKind::Root),
                ("/mnt/c", MountKind::WindowsDrive),
                ("/mnt/my data", MountKind::Local),
                ("/net/x", MountKind::Network),
            ]
        );
    }

    #[test]
    fn finds_the_mount_holding_a_path() {
        let m = parse(WSL);
        let on = |p| holding(&m, p).map(|m| m.point.as_str());
        assert_eq!(on("/"), Some("/"));
        assert_eq!(on("/home/me"), Some("/"));
        assert_eq!(on("/mnt/c"), Some("/mnt/c"));
        assert_eq!(on("/mnt/c/Users"), Some("/mnt/c"));
        assert_eq!(on("/mnt/cd"), Some("/"));
        assert_eq!(on("/mnt/my data/x"), Some("/mnt/my data"));
    }

    #[test]
    fn unescapes_octal() {
        assert_eq!(unescape(r"/a\040b\011c"), "/a b\tc");
        assert_eq!(unescape(r"/trailing\04"), r"/trailing\04");
        assert_eq!(unescape(r"\"), r"\");
    }
}
