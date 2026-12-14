//! A scan the app shows: read here by `dtm-core`, or in a WSL distro by its server (see
//! `wsl`). Either way its tree is an ordinary `DirNode` tree, so the rest of the app doesn't
//! care which.

use crate::wsl::RemoteScan;
use dtm_core::{DirNode, ScanHandle, ScanOptions, ScanProgress, Scanner};
use std::path::PathBuf;
use std::sync::Arc;

pub enum Scan {
    Local(ScanHandle),
    Wsl(RemoteScan),
}

impl Scan {
    /// The scanned folder; for a folder's rescan, that folder.
    pub fn root(&self) -> &Arc<DirNode> {
        match self {
            Scan::Local(h) => h.root(),
            Scan::Wsl(r) => r.root(),
        }
    }

    pub fn is_finished(&self) -> bool {
        match self {
            Scan::Local(h) => h.is_finished(),
            Scan::Wsl(r) => r.is_finished(),
        }
    }

    pub fn cancel(&self) {
        match self {
            Scan::Local(h) => h.cancel(),
            Scan::Wsl(r) => r.cancel(),
        }
    }

    pub fn progress(&self) -> ScanProgress {
        match self {
            Scan::Local(h) => h.progress(),
            Scan::Wsl(r) => r.progress(),
        }
    }

    /// Folders that couldn't be read, with why.
    pub fn errors(&self) -> Vec<(PathBuf, String)> {
        match self {
            Scan::Local(h) => h.errors(),
            Scan::Wsl(r) => r.errors(),
        }
    }

    /// Why it ended early, beyond being cancelled (a WSL connection lost, say).
    pub fn failure(&self) -> Option<String> {
        match self {
            Scan::Local(_) => None,
            Scan::Wsl(r) => r.failure(),
        }
    }

    /// Read `dir`, a folder of this finished scan, again: the handle follows that rescan.
    pub fn rescan(&self, dir: &Arc<DirNode>, threads: usize) -> Result<Scan, String> {
        match self {
            Scan::Local(_) => {
                let options = ScanOptions {
                    threads,
                    ..Default::default()
                };
                Scanner::rescan(dir, options)
                    .map(Scan::Local)
                    .map_err(|e| e.to_string())
            }
            Scan::Wsl(r) => r.rescan(dir).map(Scan::Wsl),
        }
    }
}
