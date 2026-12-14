//! Streams a running scan: the scanner's observer hands each folder to a streamer thread, which
//! numbers the folders and sends them as `Listed` events, with progress, then `Done`.

use dtm_core::{DirNode, ScanHandle, ScanObserver};
use dtm_proto::{DirId, Event, FileInfo, Progress};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often a running scan reports its progress.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// The folder ids of one scan's tree, shared by the scan and its rescans.
#[derive(Default)]
pub struct Ids {
    /// A folder's address → its id.
    map: HashMap<usize, DirId>,
    /// Indexed by id. Holding every folder keeps addresses from being reused after a rescan
    /// drops some.
    nodes: Vec<Arc<DirNode>>,
}

impl Ids {
    pub fn with_root(root: &Arc<DirNode>) -> Self {
        let mut ids = Self::default();
        ids.add(root);
        ids
    }

    fn add(&mut self, node: &Arc<DirNode>) -> DirId {
        let id = self.nodes.len() as DirId;
        self.map.insert(Arc::as_ptr(node) as usize, id);
        self.nodes.push(node.clone());
        id
    }

    pub fn node(&self, id: DirId) -> Option<&Arc<DirNode>> {
        self.nodes.get(usize::try_from(id).ok()?)
    }

    fn id(&self, node: &Arc<DirNode>) -> Option<DirId> {
        self.map.get(&(Arc::as_ptr(node) as usize)).copied()
    }
}

/// What the observer passes to the streamer.
pub enum Found {
    Listed(Arc<DirNode>),
    Failed(Arc<DirNode>, String),
}

/// The scan's observer: passes folders on to the streamer, as quickly as it can.
pub struct Forward(pub Sender<Found>);

impl ScanObserver for Forward {
    fn listed(&self, dir: &Arc<DirNode>) {
        let _ = self.0.send(Found::Listed(dir.clone()));
    }

    fn failed(&self, dir: &Arc<DirNode>, error: &std::io::Error) {
        let _ = self.0.send(Found::Failed(dir.clone(), error.to_string()));
    }
}

/// One running scan or rescan, from the session's side.
pub struct Op {
    pub handle: Arc<ScanHandle>,
    /// Set once `Done` has been sent.
    pub done: Arc<AtomicBool>,
}

/// Stream scan `scan` (a rescan of `dir`, or the whole scan when `dir` is the root) until it
/// ends, then send `Done`. Runs on its own thread.
pub fn run(
    scan: u32,
    dir: DirId,
    handle: Arc<ScanHandle>,
    found: Receiver<Found>,
    ids: Arc<Mutex<Ids>>,
    out: Sender<Event>,
    done: Arc<AtomicBool>,
) {
    let mut last_progress = Instant::now();
    loop {
        // Read the flag first: once it's set, everything the observer sent is already queued.
        let finished = handle.is_finished();
        match found.recv_timeout(PROGRESS_EVERY) {
            Ok(f) => send(scan, f, &ids, &out),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if finished {
            while let Ok(f) = found.try_recv() {
                send(scan, f, &ids, &out);
            }
            break;
        }
        if last_progress.elapsed() >= PROGRESS_EVERY {
            last_progress = Instant::now();
            let progress = progress(&handle);
            let _ = out.send(Event::Progress { scan, progress });
        }
    }
    let p = handle.progress();
    let _ = out.send(Event::Done {
        scan,
        dir,
        progress: progress(&handle),
        cancelled: p.cancelled,
    });
    done.store(true, Ordering::Release);
}

fn send(scan: u32, found: Found, ids: &Mutex<Ids>, out: &Sender<Event>) {
    let mut ids = ids.lock().unwrap_or_else(|e| e.into_inner());
    let event = match found {
        Found::Listed(node) => {
            let Some(dir) = ids.id(&node) else { return };
            let first_child = ids.nodes.len() as DirId;
            let subdirs = node
                .children()
                .iter()
                .map(|kid| {
                    ids.add(kid);
                    kid.name.to_string()
                })
                .collect();
            let files = node
                .files()
                .iter()
                .map(|f| FileInfo {
                    name: f.name.to_string(),
                    size: f.size,
                })
                .collect();
            Event::Listed {
                scan,
                dir,
                files,
                subdirs,
                first_child,
            }
        }
        Found::Failed(node, error) => {
            let Some(dir) = ids.id(&node) else { return };
            Event::Failed { scan, dir, error }
        }
    };
    let _ = out.send(event);
}

fn progress(handle: &ScanHandle) -> Progress {
    let p = handle.progress();
    Progress {
        files: p.files,
        dirs: p.dirs,
        bytes: p.bytes,
        errors: p.errors,
        elapsed_ms: p.elapsed.as_millis() as u64,
    }
}
