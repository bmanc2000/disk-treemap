//! Live directory tree that the scanner fills in while the UI reads it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, Weak};

/// A file directly inside a directory.
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: Box<str>,
    pub size: u64,
}

/// Scan state of a single directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DirState {
    /// Created, waiting for a worker.
    Pending = 0,
    /// Entries have been read and published.
    Done = 1,
    /// The directory could not be read.
    Error = 2,
    /// The scan was cancelled before this directory was read.
    Skipped = 3,
}

/// A directory in the scanned tree.
///
/// `size`, `file_count` and `dir_count` are subtree totals. They are maintained with atomic
/// adds that are propagated to every ancestor, so reading them never needs a lock and always
/// reflects everything scanned so far.
#[derive(Debug)]
pub struct DirNode {
    pub name: Box<str>,
    parent: Weak<DirNode>,
    /// Only set on the root: the full path of the scanned directory.
    root_path: Option<PathBuf>,
    size: AtomicU64,
    file_count: AtomicU64,
    dir_count: AtomicU64,
    state: AtomicU8,
    children: RwLock<Vec<Arc<DirNode>>>,
    files: RwLock<Vec<FileEntry>>,
}

impl DirNode {
    /// A new root for the tree of `path`. With [`new_child`](Self::new_child),
    /// [`publish`](Self::publish) and [`set_state`](Self::set_state), this is how a tree is built
    /// from another source than the scanner (the WSL client mirrors a remote scan this way).
    pub fn new_root(path: PathBuf) -> Arc<Self> {
        let name = path.display().to_string().into_boxed_str();
        Arc::new(Self::blank(name, Weak::new(), Some(path)))
    }

    /// A new, pending subfolder of `parent`. It isn't one of `parent`'s children until
    /// `parent` is [published](Self::publish) with it.
    pub fn new_child(parent: &Arc<DirNode>, name: Box<str>) -> Arc<Self> {
        Arc::new(Self::blank(name, Arc::downgrade(parent), None))
    }

    fn blank(name: Box<str>, parent: Weak<DirNode>, root_path: Option<PathBuf>) -> Self {
        Self {
            name,
            parent,
            root_path,
            size: AtomicU64::new(0),
            file_count: AtomicU64::new(0),
            dir_count: AtomicU64::new(0),
            state: AtomicU8::new(DirState::Pending as u8),
            children: RwLock::new(Vec::new()),
            files: RwLock::new(Vec::new()),
        }
    }

    /// Total bytes of all files in this subtree scanned so far.
    pub fn size(&self) -> u64 {
        self.size.load(Ordering::Relaxed)
    }

    /// Total number of files in this subtree scanned so far.
    pub fn file_count(&self) -> u64 {
        self.file_count.load(Ordering::Relaxed)
    }

    /// Total number of subdirectories in this subtree discovered so far.
    pub fn dir_count(&self) -> u64 {
        self.dir_count.load(Ordering::Relaxed)
    }

    pub fn state(&self) -> DirState {
        match self.state.load(Ordering::Acquire) {
            0 => DirState::Pending,
            1 => DirState::Done,
            2 => DirState::Error,
            _ => DirState::Skipped,
        }
    }

    /// Set the scan state: [`DirState::Error`] or [`DirState::Skipped`] for a folder that
    /// wasn't listed. [`publish`](Self::publish) sets [`DirState::Done`].
    pub fn set_state(&self, s: DirState) {
        self.state.store(s as u8, Ordering::Release);
    }

    pub fn parent(&self) -> Option<Arc<DirNode>> {
        self.parent.upgrade()
    }

    /// Child directories (unsorted). Hold the guard only briefly.
    pub fn children(&self) -> RwLockReadGuard<'_, Vec<Arc<DirNode>>> {
        self.children.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Files directly in this directory (unsorted). Hold the guard only briefly.
    pub fn files(&self) -> RwLockReadGuard<'_, Vec<FileEntry>> {
        self.files.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Child directories sorted by size, largest first.
    pub fn sorted_children(&self) -> Vec<Arc<DirNode>> {
        let mut v = self.children().clone();
        v.sort_by(|a, b| b.size().cmp(&a.size()).then_with(|| a.name.cmp(&b.name)));
        v
    }

    /// Files sorted by size, largest first.
    pub fn sorted_files(&self) -> Vec<FileEntry> {
        let mut v = self.files().clone();
        v.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        v
    }

    /// Full path of this directory, rebuilt from the root.
    pub fn path(&self) -> PathBuf {
        let mut names: Vec<Box<str>> = Vec::new();
        let mut root_path = self.root_path.clone();
        let mut cur = self.parent.upgrade();
        if root_path.is_none() {
            names.push(self.name.clone());
        }
        while let Some(node) = cur {
            if let Some(p) = &node.root_path {
                root_path = Some(p.clone());
                break;
            }
            names.push(node.name.clone());
            cur = node.parent.upgrade();
        }
        let mut path = root_path.unwrap_or_default();
        for n in names.iter().rev() {
            path.push(&**n);
        }
        path
    }

    /// Chain from the root down to this node (inclusive).
    pub fn ancestry(self: &Arc<Self>) -> Vec<Arc<DirNode>> {
        let mut chain = vec![self.clone()];
        let mut cur = self.parent();
        while let Some(n) = cur {
            cur = n.parent();
            chain.push(n);
        }
        chain.reverse();
        chain
    }

    pub fn is_root(&self) -> bool {
        self.root_path.is_some()
    }

    /// Forget this directory's contents, to scan it again: its totals come off it and every
    /// ancestor, its files and subdirectories are dropped, and it's pending again.
    pub fn reset(self: &Arc<Self>) {
        let bytes = self.size();
        let nfiles = self.file_count();
        let ndirs = self.dir_count();
        self.files
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.children
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.set_state(DirState::Pending);
        let mut cur: Option<Arc<DirNode>> = Some(self.clone());
        while let Some(node) = cur {
            node.size.fetch_sub(bytes, Ordering::Relaxed);
            node.file_count.fetch_sub(nfiles, Ordering::Relaxed);
            node.dir_count.fetch_sub(ndirs, Ordering::Relaxed);
            cur = node.parent.upgrade();
        }
    }

    /// Publish the result of listing this directory and add the totals to all ancestors. Call it
    /// once per folder (after a [`reset`](Self::reset), again); `children` are made with
    /// [`new_child`](Self::new_child) on this folder.
    pub fn publish(self: &Arc<Self>, files: Vec<FileEntry>, children: Vec<Arc<DirNode>>) {
        let bytes: u64 = files.iter().map(|f| f.size).sum();
        let nfiles = files.len() as u64;
        let ndirs = children.len() as u64;
        *self.files.write().unwrap_or_else(|e| e.into_inner()) = files;
        *self.children.write().unwrap_or_else(|e| e.into_inner()) = children;
        self.set_state(DirState::Done);

        let mut cur: Option<Arc<DirNode>> = Some(self.clone());
        while let Some(node) = cur {
            node.size.fetch_add(bytes, Ordering::Relaxed);
            node.file_count.fetch_add(nfiles, Ordering::Relaxed);
            node.dir_count.fetch_add(ndirs, Ordering::Relaxed);
            cur = node.parent.upgrade();
        }
    }
}
