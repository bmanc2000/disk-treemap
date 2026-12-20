//! Multi-threaded recursive directory scanner.
//!
//! Every directory becomes a task in a `rayon::scope` running on a dedicated pool sized to
//! `ScanOptions::threads`. Work stealing balances deep and shallow subtrees.

use crate::model::{DirNode, DirState, FileEntry};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Options for a scan.
#[derive(Clone)]
pub struct ScanOptions {
    /// Number of worker threads. Clamped to at least 1.
    pub threads: usize,
    /// Stop scanning after this long (useful for the Explorer preview). `None` = no limit.
    pub time_limit: Option<Duration>,
    /// Told about each folder as the scan reads it (the WSL server streams the tree from it).
    pub observer: Option<Arc<dyn ScanObserver>>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            threads: default_threads(),
            time_limit: None,
            observer: None,
        }
    }
}

impl std::fmt::Debug for ScanOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScanOptions")
            .field("threads", &self.threads)
            .field("time_limit", &self.time_limit)
            .field("observer", &self.observer.is_some())
            .finish()
    }
}

/// Hears about each folder as a scan reads it. Called on the scan's worker threads, so keep it
/// quick (hand the work to another thread). A folder is always reported before any of its
/// subfolders, so an observer that forwards these in order can rebuild the tree elsewhere.
pub trait ScanObserver: Send + Sync {
    /// `dir` has been listed: its files and subfolders (still pending) are published.
    fn listed(&self, _dir: &Arc<DirNode>) {}
    /// `dir` couldn't be read; it is now in [`DirState::Error`].
    fn failed(&self, _dir: &Arc<DirNode>, _error: &std::io::Error) {}
}

/// Default number of scan threads: the number of logical CPUs.
pub fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

/// Upper bound offered in the UI: 4 × logical CPUs (scanning is I/O bound).
pub fn max_threads() -> usize {
    (default_threads() * 4).clamp(4, 256)
}

/// Snapshot of scan progress.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScanProgress {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub errors: u64,
    pub elapsed: Duration,
    pub finished: bool,
    pub cancelled: bool,
    pub timed_out: bool,
    pub threads: usize,
}

#[derive(Default)]
struct Counters {
    files: AtomicU64,
    dirs: AtomicU64,
    bytes: AtomicU64,
    errors: AtomicU64,
    finished: AtomicBool,
    timed_out: AtomicBool,
}

struct Shared {
    cancel: AtomicBool,
    counters: Counters,
    deadline: Option<Instant>,
    errors: Mutex<Vec<(PathBuf, String)>>,
    observer: Option<Arc<dyn ScanObserver>>,
    /// Unix: the device the scan started on. Folders on other devices (other mounts, /proc,
    /// /sys, WSL's /mnt/c) are left out, like `du -x`.
    #[cfg(unix)]
    root_dev: Option<u64>,
}

impl Shared {
    /// Whether a subfolder found during the scan should be scanned too.
    #[cfg(unix)]
    fn same_filesystem(&self, entry: &std::fs::DirEntry) -> bool {
        use std::os::unix::fs::MetadataExt;
        match self.root_dev {
            Some(dev) => entry.metadata().map(|m| m.dev() == dev).unwrap_or(false),
            None => true,
        }
    }

    #[cfg(not(unix))]
    fn same_filesystem(&self, _entry: &std::fs::DirEntry) -> bool {
        true
    }
}

impl Shared {
    fn stop_requested(&self) -> bool {
        if self.cancel.load(Ordering::Relaxed) {
            return true;
        }
        if let Some(d) = self.deadline {
            if Instant::now() >= d {
                self.counters.timed_out.store(true, Ordering::Relaxed);
                self.cancel.store(true, Ordering::Relaxed);
                return true;
            }
        }
        false
    }
}

/// A running (or finished) scan. Dropping it cancels the scan.
pub struct ScanHandle {
    root: Arc<DirNode>,
    shared: Arc<Shared>,
    started: Instant,
    finished_at: Arc<Mutex<Option<Instant>>>,
    threads: usize,
    join: Option<JoinHandle<()>>,
}

impl ScanHandle {
    /// Live root of the tree being built.
    pub fn root(&self) -> &Arc<DirNode> {
        &self.root
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    pub fn is_finished(&self) -> bool {
        self.shared.counters.finished.load(Ordering::Acquire)
    }

    /// Request cancellation. Returns immediately.
    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
    }

    /// Block until the scan is finished (or cancelled).
    pub fn wait(mut self) -> Arc<DirNode> {
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        self.root.clone()
    }

    pub fn progress(&self) -> ScanProgress {
        let c = &self.shared.counters;
        let finished = c.finished.load(Ordering::Acquire);
        let end = self
            .finished_at
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or_else(Instant::now);
        ScanProgress {
            files: c.files.load(Ordering::Relaxed),
            dirs: c.dirs.load(Ordering::Relaxed),
            bytes: c.bytes.load(Ordering::Relaxed),
            errors: c.errors.load(Ordering::Relaxed),
            elapsed: end.duration_since(self.started),
            finished,
            cancelled: self.shared.cancel.load(Ordering::Relaxed),
            timed_out: c.timed_out.load(Ordering::Relaxed),
            threads: self.threads,
        }
    }

    /// Directories that could not be read, with the error text (capped at [`MAX_ERRORS`] entries).
    pub fn errors(&self) -> Vec<(PathBuf, String)> {
        self.shared
            .errors
            .lock()
            .map(|e| e.clone())
            .unwrap_or_default()
    }
}

impl Drop for ScanHandle {
    fn drop(&mut self) {
        self.cancel();
        // Do not join: let the coordinator thread wind down in the background so the UI
        // never blocks.
    }
}

/// Entry point for scanning.
pub struct Scanner;

impl Scanner {
    /// Start scanning `path` in the background and return immediately.
    pub fn start(path: impl Into<PathBuf>, options: ScanOptions) -> std::io::Result<ScanHandle> {
        let path: PathBuf = path.into();
        let path = normalize(&path)?;
        let root = DirNode::new_root(path.clone());
        Self::spawn(root, path, options)
    }

    /// Scan `dir`, a directory of a finished scan, again, to bring it up to date. Its old
    /// contents and totals are dropped first (from it and every ancestor), then it fills in again
    /// as a scan does, its ancestors' totals growing with it. The handle's root is `dir`. Don't
    /// rescan while the scan it belongs to, or another rescan inside it, is still running.
    pub fn rescan(dir: &Arc<DirNode>, options: ScanOptions) -> std::io::Result<ScanHandle> {
        let path = normalize(&dir.path())?;
        dir.reset();
        Self::spawn(dir.clone(), path, options)
    }

    fn spawn(
        root: Arc<DirNode>,
        path: PathBuf,
        options: ScanOptions,
    ) -> std::io::Result<ScanHandle> {
        let threads = options.threads.max(1);
        let started = Instant::now();
        let shared = Arc::new(Shared {
            cancel: AtomicBool::new(false),
            counters: Counters::default(),
            deadline: options.time_limit.map(|d| started + d),
            errors: Mutex::new(Vec::new()),
            observer: options.observer.clone(),
            #[cfg(unix)]
            root_dev: {
                use std::os::unix::fs::MetadataExt;
                std::fs::metadata(&path).ok().map(|m| m.dev())
            },
        });
        let finished_at = Arc::new(Mutex::new(None));

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("dtm-scan-{i}"))
            .build()
            .map_err(|e| std::io::Error::other(e.to_string()))?;

        let join = {
            let root = root.clone();
            let shared = shared.clone();
            let finished_at = finished_at.clone();
            std::thread::Builder::new()
                .name("dtm-scan-coordinator".into())
                .spawn(move || {
                    pool.scope(|s| scan_dir(s, root, path, &shared));
                    if let Ok(mut g) = finished_at.lock() {
                        *g = Some(Instant::now());
                    }
                    shared.counters.finished.store(true, Ordering::Release);
                })?
        };

        Ok(ScanHandle {
            root,
            shared,
            started,
            finished_at,
            threads,
            join: Some(join),
        })
    }

    /// Scan synchronously and return the finished tree.
    pub fn scan_blocking(
        path: impl Into<PathBuf>,
        options: ScanOptions,
    ) -> std::io::Result<Arc<DirNode>> {
        Ok(Self::start(path, options)?.wait())
    }
}

fn normalize(path: &Path) -> std::io::Result<PathBuf> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a directory",
        ));
    }
    // Make absolute without the `\\?\` prefix that canonicalize adds on Windows.
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn scan_dir<'s>(s: &rayon::Scope<'s>, node: Arc<DirNode>, path: PathBuf, shared: &'s Shared) {
    if shared.stop_requested() {
        node.set_state(DirState::Skipped);
        return;
    }
    let rd = match std::fs::read_dir(&path) {
        Ok(rd) => rd,
        Err(e) => {
            record_error(shared, &node, path, e);
            return;
        }
    };

    let mut files = Vec::new();
    let mut subdirs: Vec<(Arc<DirNode>, PathBuf)> = Vec::new();
    for entry in rd {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                shared.counters.errors.fetch_add(1, Ordering::Relaxed);
                push_error(shared, path.clone(), e);
                continue;
            }
        };
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            // Symlinks and junctions: skip to avoid double counting and cycles.
            continue;
        }
        let name = entry
            .file_name()
            .to_string_lossy()
            .into_owned()
            .into_boxed_str();
        if ft.is_dir() {
            if !shared.same_filesystem(&entry) {
                continue;
            }
            let child = DirNode::new_child(&node, name);
            subdirs.push((child, entry.path()));
        } else {
            // On Windows, DirEntry::metadata uses the data from FindNextFile: no extra syscall.
            let size = entry.metadata().map(|m| disk_size(&entry, &m)).unwrap_or(0);
            files.push(FileEntry { name, size });
        }
    }

    let bytes: u64 = files.iter().map(|f| f.size).sum();
    shared
        .counters
        .files
        .fetch_add(files.len() as u64, Ordering::Relaxed);
    shared.counters.bytes.fetch_add(bytes, Ordering::Relaxed);
    shared
        .counters
        .dirs
        .fetch_add(subdirs.len() as u64, Ordering::Relaxed);

    let children: Vec<Arc<DirNode>> = subdirs.iter().map(|(c, _)| c.clone()).collect();
    node.publish(files, children);
    // Before the subfolders are queued, so the observer always hears of a folder first.
    if let Some(o) = &shared.observer {
        o.listed(&node);
    }

    for (child, child_path) in subdirs {
        s.spawn(move |s| scan_dir(s, child, child_path, shared));
    }
}

/// The size to count for a file. Its length, except on Windows for a file that isn't all on
/// disk: a cloud placeholder (OneDrive "online-only"), a sparse file or an NTFS-compressed file
/// counts the space it takes, as Explorer's "Size on disk" does. The attributes come with the
/// folder listing, so other files cost nothing extra. A file that would be fetched from the
/// cloud or offline storage just by opening it counts as 0 and is never opened; the others are
/// asked with an attribute-only query, which doesn't download them.
#[cfg(windows)]
fn disk_size(entry: &std::fs::DirEntry, meta: &std::fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Foundation::{GetLastError, SetLastError, NO_ERROR};
    use windows_sys::Win32::Storage::FileSystem::{
        GetCompressedFileSizeW, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
        FILE_ATTRIBUTE_SPARSE_FILE, INVALID_FILE_SIZE,
    };
    const NOT_LOCAL: u32 = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    const NOT_ALL_ON_DISK: u32 = FILE_ATTRIBUTE_COMPRESSED
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_SPARSE_FILE;

    let attributes = meta.file_attributes();
    if attributes & NOT_LOCAL != 0 {
        return 0;
    }
    let len = meta.len();
    if attributes & NOT_ALL_ON_DISK == 0 {
        return len;
    }
    let path = wide_path(&entry.path());
    let mut high = 0u32;
    // SAFETY: `path` is NUL-terminated and `high` is a valid out pointer.
    let low = unsafe {
        SetLastError(NO_ERROR);
        GetCompressedFileSizeW(path.as_ptr(), &mut high)
    };
    // INVALID_FILE_SIZE is also a valid low word, so check the error too.
    if low == INVALID_FILE_SIZE && unsafe { GetLastError() } != NO_ERROR {
        return len;
    }
    (u64::from(high) << 32) | u64::from(low)
}

/// `path` as a NUL-terminated wide string a raw Win32 call accepts at any length. std adds the
/// `\\?\` prefix to long paths behind the scenes; a direct call has to do it itself. Short paths
/// are left as they are, since a verbatim path isn't normalised (`..` would no longer work).
#[cfg(windows)]
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    const MAX_PATH: usize = 260;
    let w: Vec<u16> = path.as_os_str().encode_wide().collect();
    let starts = |p: &str| w.starts_with(&p.encode_utf16().collect::<Vec<_>>());
    let mut out = Vec::with_capacity(w.len() + 9);
    if w.len() < MAX_PATH || starts(r"\\?\") || starts(r"\\.\") {
        out.extend_from_slice(&w);
    } else if starts(r"\\") {
        out.extend(r"\\?\UNC\".encode_utf16());
        out.extend_from_slice(&w[2..]);
    } else {
        out.extend(r"\\?\".encode_utf16());
        out.extend_from_slice(&w);
    }
    out.push(0);
    out
}

#[cfg(not(windows))]
fn disk_size(_entry: &std::fs::DirEntry, meta: &std::fs::Metadata) -> u64 {
    meta.len()
}

fn record_error(shared: &Shared, node: &Arc<DirNode>, path: PathBuf, e: std::io::Error) {
    node.set_state(DirState::Error);
    shared.counters.errors.fetch_add(1, Ordering::Relaxed);
    if let Some(o) = &shared.observer {
        o.failed(node, &e);
    }
    push_error(shared, path, e);
}

/// Most error entries kept in memory; the counter keeps counting past this.
pub const MAX_ERRORS: usize = 5000;

fn push_error(shared: &Shared, path: PathBuf, e: std::io::Error) {
    if let Ok(mut v) = shared.errors.lock() {
        if v.len() < MAX_ERRORS {
            v.push((path, e.to_string()));
        }
    }
}
