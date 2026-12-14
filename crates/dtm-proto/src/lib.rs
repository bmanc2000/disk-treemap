//! The protocol between the Windows app and `disk-treemap-server` in a WSL distro.
//!
//! The server writes [`MAGIC`], then both sides exchange frames: a little-endian `u32` length,
//! then that many bytes of a `postcard`-encoded message. The client sends [`Request`]s, the server
//! [`Event`]s. A scan streams as one [`Event::Listed`] per folder, parents before their
//! subfolders; [`Mirror`] turns that stream back into a `DirNode` tree.
//!
//! See docs/design/wsl-server.md.

mod mirror;

pub use mirror::Mirror;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read, Write};

/// Bumped on any incompatible change. Both sides say theirs in `Hello`; on a mismatch the client
/// installs the server that matches it.
pub const PROTOCOL_VERSION: u32 = 1;

/// Written by the server before the first frame. The client skips anything before it, so stray
/// output (a login message, say) can't be mistaken for a frame.
pub const MAGIC: &[u8; 8] = b"\0DTMSRV\x01";

/// The largest frame either side accepts: a folder of millions of files still fits.
pub const MAX_FRAME: usize = 512 << 20;

/// Folder ids, per scan: the root is 0, and the subfolders of each listed folder get the next
/// ids in order (see [`Event::Listed`]).
pub type DirId = u64;

/// The root folder's id in every scan.
pub const ROOT: DirId = 0;

/// Client → server.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// The client's protocol version, sent first.
    Hello { proto: u32, client_version: String },
    /// Answered with [`Event::Mounts`].
    ListMounts,
    /// Scan `path` with `threads` threads (0: one per CPU). `scan` is the client's id for it.
    Scan {
        scan: u32,
        path: String,
        threads: u32,
    },
    /// Scan folder `dir` of finished scan `scan` again.
    Rescan { scan: u32, dir: DirId },
    /// Stop scan `scan` (or its rescan) early.
    Cancel { scan: u32 },
    /// Forget scan `scan`, cancelling it if it's running.
    Close { scan: u32 },
}

/// Server → client.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Sent first.
    Hello(ServerInfo),
    /// The distro's disks, Windows drives left out.
    Mounts(Vec<MountInfo>),
    /// A scan (`dir` is [`ROOT`]) or a rescan of `dir` started; for a rescan, the client drops
    /// `dir`'s contents, as the server has. `path` is the full path of the scanned folder.
    Started { scan: u32, dir: DirId, path: String },
    /// Folder `dir` was read. Its subfolders, in this order, get the ids `first_child`,
    /// `first_child + 1`, ...
    Listed {
        scan: u32,
        dir: DirId,
        files: Vec<FileInfo>,
        subdirs: Vec<String>,
        first_child: DirId,
    },
    /// Folder `dir` couldn't be read.
    Failed {
        scan: u32,
        dir: DirId,
        error: String,
    },
    /// Sent while a scan runs, about ten times a second.
    Progress { scan: u32, progress: Progress },
    /// The scan or rescan of `dir` ended; nothing more comes for it.
    Done {
        scan: u32,
        dir: DirId,
        progress: Progress,
        cancelled: bool,
    },
    /// A request failed (`scan` says which scan, when it's about one).
    Error { scan: Option<u32>, message: String },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    pub proto: u32,
    pub version: String,
    /// `WSL_DISTRO_NAME`, empty outside WSL.
    pub distro: String,
    pub user: String,
    pub uid: u32,
    /// `x86_64` or `aarch64`.
    pub arch: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MountInfo {
    pub point: String,
    pub fstype: String,
    /// "Root", "Local disk" or "Network drive".
    pub label: String,
    /// (free, total) bytes, when known.
    pub space: Option<(u64, u64)>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub errors: u64,
    pub elapsed_ms: u64,
}

/// Write one frame.
pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()> {
    let bytes = postcard::to_stdvec(msg).map_err(io::Error::other)?;
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::other("message too large"));
    }
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(&bytes)
}

/// Read one frame; `None` at a clean end of the stream.
pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<Option<T>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    postcard::from_bytes(&buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Read up to and including [`MAGIC`], giving up after `limit` bytes.
pub fn skip_to_magic<R: BufRead>(r: &mut R, limit: usize) -> io::Result<()> {
    let mut seen = 0usize;
    let mut matched = 0usize;
    let mut byte = [0u8; 1];
    while seen < limit {
        if r.read(&mut byte)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the server ended before it started",
            ));
        }
        seen += 1;
        matched = if byte[0] == MAGIC[matched] {
            matched + 1
        } else if byte[0] == MAGIC[0] {
            1
        } else {
            0
        };
        if matched == MAGIC.len() {
            return Ok(());
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "not a Disk Treemap server",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        let ev = Event::Listed {
            scan: 3,
            dir: 7,
            files: vec![FileInfo {
                name: "a b.txt".into(),
                size: 1 << 40,
            }],
            subdirs: vec!["x".into(), "ü".into()],
            first_child: 12,
        };
        write_frame(&mut buf, &ev).unwrap();
        write_frame(&mut buf, &Request::ListMounts).unwrap();
        let mut r = &buf[..];
        assert_eq!(read_frame::<_, Event>(&mut r).unwrap(), Some(ev));
        assert_eq!(
            read_frame::<_, Request>(&mut r).unwrap(),
            Some(Request::ListMounts)
        );
        assert_eq!(read_frame::<_, Request>(&mut r).unwrap(), None);
    }

    #[test]
    fn skips_noise_before_the_magic() {
        let mut data = b"Welcome!\n\0DTM".to_vec();
        data.extend_from_slice(MAGIC);
        write_frame(&mut data, &Request::ListMounts).unwrap();
        let mut r = io::BufReader::new(&data[..]);
        skip_to_magic(&mut r, 1024).unwrap();
        assert_eq!(
            read_frame::<_, Request>(&mut r).unwrap(),
            Some(Request::ListMounts)
        );
        let mut r = io::BufReader::new(&b"no magic here"[..]);
        assert!(skip_to_magic(&mut r, 1024).is_err());
    }
}
