//! One client's requests: scans it asked for, by its ids, and their trees.

use crate::stream::{self, Forward, Ids, Op};
use dtm_core::{DirNode, ScanOptions, Scanner};
use dtm_proto::{DirId, Event, MountInfo, Request, ServerInfo, PROTOCOL_VERSION, ROOT};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

/// A scan's tree, and what is running on it.
struct Tree {
    ids: Arc<Mutex<Ids>>,
    op: Option<Op>,
}

impl Tree {
    fn busy(&self) -> bool {
        self.op
            .as_ref()
            .is_some_and(|op| !op.done.load(Ordering::Acquire))
    }
}

pub struct Session {
    out: Sender<Event>,
    trees: HashMap<u32, Tree>,
}

impl Session {
    /// Starts by sending `Hello`.
    pub fn new(out: Sender<Event>) -> Self {
        let _ = out.send(Event::Hello(server_info()));
        Self {
            out,
            trees: HashMap::new(),
        }
    }

    /// Handle one request. `false` means the session should end.
    pub fn handle(&mut self, req: Request) -> bool {
        match req {
            Request::Hello { proto, .. } if proto != PROTOCOL_VERSION => {
                self.error(
                    None,
                    format!(
                        "this server speaks protocol {PROTOCOL_VERSION}, the app {proto}: \
                         the app installs the matching server"
                    ),
                );
                return false;
            }
            Request::Hello { .. } => {}
            Request::ListMounts => {
                let _ = self.out.send(Event::Mounts(mounts()));
            }
            Request::Scan {
                scan,
                path,
                threads,
            } => self.scan(scan, path, threads),
            Request::Rescan { scan, dir } => self.rescan(scan, dir),
            Request::Cancel { scan } => {
                if let Some(op) = self.trees.get(&scan).and_then(|t| t.op.as_ref()) {
                    op.handle.cancel();
                }
            }
            Request::Close { scan } => {
                if let Some(op) = self.trees.remove(&scan).and_then(|t| t.op) {
                    op.handle.cancel();
                }
            }
        }
        true
    }

    pub fn error(&self, scan: Option<u32>, message: String) {
        let _ = self.out.send(Event::Error { scan, message });
    }

    /// Cancel every scan: the client has gone.
    pub fn shut_down(&mut self) {
        for tree in self.trees.values() {
            if let Some(op) = &tree.op {
                op.handle.cancel();
            }
        }
    }

    fn scan(&mut self, scan: u32, path: String, threads: u32) {
        if self.trees.get(&scan).is_some_and(Tree::busy) {
            return self.error(Some(scan), format!("scan {scan} is already running"));
        }
        let path = match check_path(&path) {
            Ok(p) => p,
            Err(e) => return self.error(Some(scan), e),
        };
        let (tx, found) = mpsc::channel();
        let options = options(threads, tx);
        let handle = match Scanner::start(&path, options) {
            Ok(h) => Arc::new(h),
            Err(e) => return self.error(Some(scan), format!("{}: {e}", path.display())),
        };
        let ids = Arc::new(Mutex::new(Ids::with_root(handle.root())));
        let path = handle.root().path().display().to_string();
        self.start(scan, ROOT, path, handle, found, ids);
    }

    fn rescan(&mut self, scan: u32, dir: DirId) {
        let Some(tree) = self.trees.get(&scan) else {
            return self.error(Some(scan), format!("no scan {scan}"));
        };
        if tree.busy() {
            return self.error(Some(scan), format!("scan {scan} is still running"));
        }
        let ids = tree.ids.clone();
        let node: Option<Arc<DirNode>> = ids.lock().ok().and_then(|i| i.node(dir).cloned());
        let Some(node) = node else {
            return self.error(Some(scan), format!("scan {scan} has no folder {dir}"));
        };
        let (tx, found) = mpsc::channel();
        let threads = tree.op.as_ref().map_or(0, |op| op.handle.threads() as u32);
        let handle = match Scanner::rescan(&node, options(threads, tx)) {
            Ok(h) => Arc::new(h),
            Err(e) => {
                let path = node.path().display().to_string();
                return self.error(Some(scan), format!("{path}: {e}"));
            }
        };
        let path = node.path().display().to_string();
        self.start(scan, dir, path, handle, found, ids);
    }

    /// Announce the scan or rescan and stream it on its own thread.
    fn start(
        &mut self,
        scan: u32,
        dir: DirId,
        path: String,
        handle: Arc<dtm_core::ScanHandle>,
        found: mpsc::Receiver<stream::Found>,
        ids: Arc<Mutex<Ids>>,
    ) {
        let _ = self.out.send(Event::Started { scan, dir, path });
        let done = Arc::new(AtomicBool::new(false));
        let (h, i, o, d) = (handle.clone(), ids.clone(), self.out.clone(), done.clone());
        let spawned = std::thread::Builder::new()
            .name(format!("dtm-stream-{scan}"))
            .spawn(move || stream::run(scan, dir, h, found, i, o, d));
        if let Err(e) = spawned {
            handle.cancel();
            return self.error(Some(scan), format!("couldn't start streaming: {e}"));
        }
        let op = Some(Op { handle, done });
        self.trees.insert(scan, Tree { ids, op });
    }
}

fn options(threads: u32, found: Sender<stream::Found>) -> ScanOptions {
    let mut options = ScanOptions {
        observer: Some(Arc::new(Forward(found))),
        ..Default::default()
    };
    if threads > 0 {
        options.threads = threads as usize;
    }
    options
}

/// The folder to scan, with links resolved, refused if it's on a Windows drive: the Windows
/// app scans those itself, far faster than through WSL.
fn check_path(path: &str) -> Result<PathBuf, String> {
    #[cfg(not(unix))]
    let resolved = PathBuf::from(path);
    #[cfg(unix)]
    let resolved = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    #[cfg(unix)]
    {
        use dtm_core::mounts::{self, MountKind};
        if let Ok(text) = std::fs::read_to_string("/proc/mounts") {
            let all = mounts::parse(&text);
            let on = mounts::holding(&all, &resolved.to_string_lossy());
            if on.is_some_and(|m| m.kind == MountKind::WindowsDrive) {
                return Err(format!(
                    "{path} is on a Windows drive: scan it from Disk Treemap directly"
                ));
            }
        }
    }
    Ok(resolved)
}

fn mounts() -> Vec<MountInfo> {
    #[cfg(unix)]
    {
        use dtm_core::mounts::{self, MountKind};
        mounts::list()
            .into_iter()
            .filter(|m| m.kind != MountKind::WindowsDrive)
            .map(|m| MountInfo {
                label: m.kind.label().to_string(),
                point: m.point,
                fstype: m.fstype,
                space: m.space,
            })
            .collect()
    }
    #[cfg(not(unix))]
    Vec::new()
}

fn server_info() -> ServerInfo {
    let env = |k| std::env::var(k).unwrap_or_default();
    ServerInfo {
        proto: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_string(),
        distro: env("WSL_DISTRO_NAME"),
        user: [env("USER"), env("LOGNAME"), env("USERNAME")]
            .into_iter()
            .find(|u| !u.is_empty())
            .unwrap_or_default(),
        #[cfg(unix)]
        // SAFETY: getuid has no preconditions and can't fail.
        uid: unsafe { libc::getuid() },
        #[cfg(not(unix))]
        uid: 0,
        arch: std::env::consts::ARCH.to_string(),
    }
}
