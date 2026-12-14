//! One connection to a distro's server: setting it up (installing the server when this version
//! isn't there), and the scans running on it.

use super::{unc, wsl_command};
use dtm_core::{DirNode, ScanProgress};
use dtm_proto::{
    read_frame, skip_to_magic, write_frame, Event, Mirror, MountInfo, Progress, Request, ROOT,
};
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// Where servers are installed in a distro: one folder per build, named by its key.
const PROBE: &str = r#"uname -m
for d in "$HOME/.local/share/disk-treemap/server"/*; do
  [ -x "$d/disk-treemap-server" ] && echo "${d##*/}"
done
true"#;

/// Install the server read from stdin as build `$1`, then remove other builds.
const INSTALL: &str = r#"set -e
base="$HOME/.local/share/disk-treemap/server"
d="$base/$1"
mkdir -p "$d"
t="$d/.part.$$"
cat > "$t"
chmod 755 "$t"
mv -f "$t" "$d/disk-treemap-server"
for x in "$base"/*; do [ "$x" = "$d" ] || rm -rf -- "$x"; done"#;

/// Reach this build's resident server, starting it if need be (see dtm-server's `connect`).
const RUN: &str = r#"exec "$HOME/.local/share/disk-treemap/server/$1/disk-treemap-server" connect"#;

/// A server build: its key, and the binary.
type ServerBuild = (String, Arc<Vec<u8>>);

/// What a scan request gets back: the scan's root, or why it didn't start.
type Started = Result<Arc<DirNode>, String>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Run `script` with `sh -c` in `distro` (bypassing the user's shell setup), feeding it `input`.
fn run_script(
    distro: &str,
    script: &str,
    args: &[&str],
    input: Option<&[u8]>,
) -> Result<String, String> {
    let mut child = wsl_command()
        .args(["-d", distro, "--exec", "/bin/sh", "-c", script, "sh"])
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Couldn't run wsl.exe: {e}"))?;
    if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(bytes)
            .map_err(|e| format!("Couldn't send the server to {distro}: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let why = String::from_utf8_lossy(&out.stderr);
        let why = [why.trim(), stdout.trim()]
            .into_iter()
            .find(|s| !s.is_empty());
        Err(why
            .unwrap_or("wsl.exe failed")
            .replace("\r\n", " ")
            .replace('\n', " "))
    }
}

/// The server built for `arch` (`x86_64`, `aarch64`) that ships with the app, and its key: the
/// app's version and a hash of the binary, so a different build installs alongside.
fn server_for(arch: &str) -> Result<ServerBuild, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, ServerBuild>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(found) = lock(cache).get(arch) {
        return Ok(found.clone());
    }
    let rel = PathBuf::from("wsl").join(arch).join("disk-treemap-server");
    let mut places = Vec::new();
    if let Some(dir) = std::env::var_os("DISK_TREEMAP_WSL_DIR") {
        places.push(PathBuf::from(dir).join(arch).join("disk-treemap-server"));
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        places.push(dir.join(&rel));
    }
    let bytes = places
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .ok_or_else(|| {
            format!(
                "This copy of Disk Treemap has no server for {arch} distros (it looks for {})",
                rel.display()
            )
        })?;
    // FNV-1a: tells builds apart; nothing depends on it being hard to forge.
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
    });
    let key = format!("{}-{hash:016x}", env!("CARGO_PKG_VERSION"));
    let found = (key, Arc::new(bytes));
    lock(cache).insert(arch.to_string(), found.clone());
    Ok(found)
}

pub struct Conn {
    distro: String,
    ctx: eframe::egui::Context,
    input: Mutex<Option<ChildStdin>>,
    child: Mutex<Child>,
    alive: AtomicBool,
    scans: Mutex<HashMap<u32, Arc<ScanState>>>,
    next_scan: AtomicU32,
    mounts: Mutex<Vec<MountInfo>>,
}

impl Conn {
    /// Start the distro if needed, install the server if this build isn't there, start it and
    /// shake hands. Blocks: call it off the UI thread. `say` reports each step.
    pub fn open(
        distro: &str,
        ctx: eframe::egui::Context,
        say: &dyn Fn(String),
    ) -> Result<Arc<Self>, String> {
        say(format!("Starting {distro}…"));
        let probe = run_script(distro, PROBE, &[], None)
            .map_err(|e| format!("Can't reach {distro}: {e}"))?;
        let mut lines = probe.lines().map(str::trim);
        let arch = lines.next().unwrap_or_default().to_string();
        let installed: Vec<&str> = lines.collect();
        let (key, bytes) = server_for(&arch)?;
        if !installed.contains(&key.as_str()) {
            say(format!("Installing the Disk Treemap server in {distro}…"));
            run_script(distro, INSTALL, &[&key], Some(&bytes))
                .map_err(|e| format!("Couldn't install the server in {distro}: {e}"))?;
        }

        say(format!("Connecting to {distro}…"));
        let mut child = wsl_command()
            .args(["-d", distro, "--exec", "/bin/sh", "-c", RUN, "sh", &key])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Couldn't run wsl.exe: {e}"))?;
        let input = child.stdin.take();
        let mut output = BufReader::new(child.stdout.take().ok_or("no server output")?);
        let mut stderr = child.stderr.take();
        let failed =
            |child: &mut Child, stderr: &mut Option<std::process::ChildStderr>, what: String| {
                let _ = child.kill();
                let mut why = String::new();
                if let Some(s) = stderr.as_mut() {
                    let _ = s.read_to_string(&mut why);
                }
                let _ = child.wait();
                match why.trim() {
                    "" => format!("The server in {distro} didn't start: {what}"),
                    why => format!("The server in {distro} didn't start: {why}"),
                }
            };
        if let Err(e) = skip_to_magic(&mut output, 1 << 16) {
            return Err(failed(&mut child, &mut stderr, e.to_string()));
        }
        let info = match read_frame::<_, Event>(&mut output) {
            Ok(Some(Event::Hello(info))) => info,
            other => {
                return Err(failed(
                    &mut child,
                    &mut stderr,
                    format!("unexpected {other:?}"),
                ))
            }
        };
        if info.proto != dtm_proto::PROTOCOL_VERSION {
            let what = format!(
                "it speaks protocol {}, the app {}",
                info.proto,
                dtm_proto::PROTOCOL_VERSION
            );
            return Err(failed(&mut child, &mut stderr, what));
        }
        // Keep the server's error output from filling its pipe.
        if let Some(mut s) = stderr {
            std::thread::spawn(move || std::io::copy(&mut s, &mut std::io::sink()));
        }

        let conn = Arc::new(Self {
            distro: distro.to_string(),
            ctx,
            input: Mutex::new(input),
            child: Mutex::new(child),
            alive: AtomicBool::new(true),
            scans: Mutex::new(HashMap::new()),
            next_scan: AtomicU32::new(1),
            mounts: Mutex::new(Vec::new()),
        });
        conn.send(&Request::Hello {
            proto: dtm_proto::PROTOCOL_VERSION,
            client_version: env!("CARGO_PKG_VERSION").into(),
        });
        conn.send(&Request::ListMounts);
        let weak = Arc::downgrade(&conn);
        std::thread::Builder::new()
            .name(format!("wsl-{distro}"))
            .spawn(move || read_events(weak, output))
            .map_err(|e| e.to_string())?;
        Ok(conn)
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    /// (free, total) bytes of the distro's root filesystem.
    pub fn root_space(&self) -> Option<(u64, u64)> {
        lock(&self.mounts)
            .iter()
            .find(|m| m.point == "/")
            .and_then(|m| m.space)
    }

    /// Start scanning `linux_path`; returns once the server has started (or refused).
    pub fn scan(
        self: &Arc<Self>,
        linux_path: &str,
        threads: usize,
        say: &dyn Fn(String),
    ) -> Result<RemoteScan, String> {
        say(format!("Scanning {linux_path} in {}…", self.distro));
        let id = self.next_scan.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(ScanState::new(id, threads, tx));
        lock(&self.scans).insert(id, state.clone());
        let sent = self.send(&Request::Scan {
            scan: id,
            path: linux_path.to_string(),
            threads: threads as u32,
        });
        let started = if sent {
            rx.recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|_| Err(format!("{} didn't answer", self.distro)))
        } else {
            Err(format!("Lost the connection to {}", self.distro))
        };
        match started {
            Ok(root) => Ok(RemoteScan {
                conn: self.clone(),
                state,
                root,
                rescan: false,
            }),
            Err(e) => {
                lock(&self.scans).remove(&id);
                Err(e)
            }
        }
    }

    fn send(&self, req: &Request) -> bool {
        let mut input = lock(&self.input);
        let Some(w) = input.as_mut() else {
            return false;
        };
        let ok = write_frame(w, req).and_then(|_| w.flush()).is_ok();
        if !ok {
            *input = None;
        }
        ok
    }

    fn state(&self, scan: u32) -> Option<Arc<ScanState>> {
        lock(&self.scans).get(&scan).cloned()
    }

    fn dispatch(&self, event: Event) {
        match &event {
            Event::Mounts(m) => *lock(&self.mounts) = m.clone(),
            Event::Started { scan, dir, path } => {
                let Some(s) = self.state(*scan) else { return };
                if *dir == ROOT {
                    let mirror = Mirror::new(unc(&self.distro, path));
                    let root = mirror.root().clone();
                    *lock(&s.mirror) = Some(mirror);
                    s.main.start();
                    if let Some(tx) = lock(&s.on_start).take() {
                        let _ = tx.send(Ok(root));
                    }
                } else {
                    s.apply(&event);
                }
            }
            Event::Listed { scan, .. } => {
                if let Some(s) = self.state(*scan) {
                    s.apply(&event);
                }
            }
            Event::Failed { scan, dir, error } => {
                let Some(s) = self.state(*scan) else { return };
                s.apply(&event);
                let path = lock(&s.mirror)
                    .as_ref()
                    .and_then(|m| m.node(*dir).map(|n| n.path()));
                if let Some(path) = path {
                    let mut errors = lock(&s.errors);
                    if errors.len() < dtm_core::MAX_ERRORS {
                        errors.push((path, error.clone()));
                    }
                }
            }
            Event::Progress { scan, progress } => {
                if let Some(s) = self.state(*scan) {
                    s.running_op().update(*progress);
                }
            }
            Event::Done {
                scan,
                dir,
                progress,
                cancelled,
            } => {
                if let Some(s) = self.state(*scan) {
                    let op = if *dir == ROOT { &s.main } else { &s.rescan };
                    op.finish(Some(*progress), *cancelled, None);
                    self.ctx.request_repaint();
                }
            }
            Event::Error {
                scan: Some(scan),
                message,
            } => {
                let Some(s) = self.state(*scan) else { return };
                let waiting = lock(&s.on_start).take();
                if let Some(tx) = waiting {
                    let _ = tx.send(Err(message.clone()));
                } else if s.rescan.running() {
                    s.rescan.finish(None, true, Some(message.clone()));
                    self.ctx.request_repaint();
                }
            }
            Event::Hello(_) | Event::Error { scan: None, .. } => {}
        }
    }

    /// The server has gone (the distro was shut down, say): end every scan on it.
    fn lost(&self) {
        self.alive.store(false, Ordering::Release);
        *lock(&self.input) = None;
        let why = format!("Lost the connection to {}", self.distro);
        for s in lock(&self.scans).values() {
            if let Some(tx) = lock(&s.on_start).take() {
                let _ = tx.send(Err(why.clone()));
            }
            for op in [&s.main, &s.rescan] {
                if op.running() {
                    op.finish(None, true, Some(why.clone()));
                }
            }
        }
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
        self.ctx.request_repaint();
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        // Closing its input ends the server; make sure of it.
        *lock(&self.input) = None;
        let _ = lock(&self.child).kill();
    }
}

fn read_events(conn: Weak<Conn>, mut output: BufReader<std::process::ChildStdout>) {
    loop {
        let event = read_frame::<_, Event>(&mut output);
        let Some(conn) = conn.upgrade() else { return };
        match event {
            Ok(Some(event)) => conn.dispatch(event),
            _ => return conn.lost(),
        }
    }
}

/// A scan or a folder rescan, as the reader sees it.
#[derive(Default)]
struct Op(Mutex<OpState>);

#[derive(Default)]
struct OpState {
    started: Option<Instant>,
    progress: Progress,
    finished: bool,
    cancelled: bool,
    failure: Option<String>,
}

impl Op {
    fn start(&self) {
        *lock(&self.0) = OpState {
            started: Some(Instant::now()),
            ..Default::default()
        };
    }

    fn running(&self) -> bool {
        let s = lock(&self.0);
        s.started.is_some() && !s.finished
    }

    fn update(&self, progress: Progress) {
        lock(&self.0).progress = progress;
    }

    fn finish(&self, progress: Option<Progress>, cancelled: bool, failure: Option<String>) {
        let mut s = lock(&self.0);
        if let Some(p) = progress {
            s.progress = p;
        }
        s.finished = true;
        s.cancelled = cancelled;
        s.failure = failure;
    }
}

struct ScanState {
    id: u32,
    threads: usize,
    mirror: Mutex<Option<Mirror>>,
    /// Told the scan's root when the server starts the scan, or why it won't.
    on_start: Mutex<Option<Sender<Started>>>,
    main: Op,
    rescan: Op,
    errors: Mutex<Vec<(PathBuf, String)>>,
}

impl ScanState {
    fn new(id: u32, threads: usize, on_start: Sender<Started>) -> Self {
        Self {
            id,
            threads,
            mirror: Mutex::new(None),
            on_start: Mutex::new(Some(on_start)),
            main: Op::default(),
            rescan: Op::default(),
            errors: Mutex::new(Vec::new()),
        }
    }

    fn apply(&self, event: &Event) {
        if let Some(m) = lock(&self.mirror).as_mut() {
            if let Err(e) = m.apply(event) {
                // A protocol bug: show what we have rather than nothing.
                eprintln!("WSL scan {}: {e}", self.id);
            }
        }
    }

    /// Only one runs at a time: the server refuses a rescan while the scan runs.
    fn running_op(&self) -> &Op {
        if self.rescan.running() {
            &self.rescan
        } else {
            &self.main
        }
    }
}

/// A scan, or a folder's rescan, in a WSL distro.
pub struct RemoteScan {
    conn: Arc<Conn>,
    state: Arc<ScanState>,
    root: Arc<DirNode>,
    rescan: bool,
}

impl RemoteScan {
    fn op(&self) -> &Op {
        if self.rescan {
            &self.state.rescan
        } else {
            &self.state.main
        }
    }

    pub fn root(&self) -> &Arc<DirNode> {
        &self.root
    }

    pub fn is_finished(&self) -> bool {
        lock(&self.op().0).finished
    }

    pub fn cancel(&self) {
        self.conn.send(&Request::Cancel {
            scan: self.state.id,
        });
    }

    pub fn progress(&self) -> ScanProgress {
        let s = lock(&self.op().0);
        let p = s.progress;
        let elapsed = match (s.finished, s.started) {
            (false, Some(t)) => t.elapsed(),
            _ => Duration::from_millis(p.elapsed_ms),
        };
        ScanProgress {
            files: p.files,
            dirs: p.dirs,
            bytes: p.bytes,
            errors: p.errors,
            elapsed,
            finished: s.finished,
            cancelled: s.cancelled,
            timed_out: false,
            threads: self.state.threads,
        }
    }

    pub fn errors(&self) -> Vec<(PathBuf, String)> {
        lock(&self.state.errors).clone()
    }

    /// Why it ended early; for the scan itself (not a folder's rescan), also that the server
    /// has gone since (the distro shut down, say), so the tree can't be rescanned any more.
    pub fn failure(&self) -> Option<String> {
        let failure = lock(&self.op().0).failure.clone();
        match failure {
            None if !self.rescan && !self.conn.alive() => {
                Some(format!("Disconnected from {}", self.conn.distro))
            }
            f => f,
        }
    }

    /// Read folder `dir` of this finished scan again, in the distro.
    pub fn rescan(&self, dir: &Arc<DirNode>) -> Result<RemoteScan, String> {
        if !self.conn.alive() {
            return Err(format!(
                "disconnected from {}: scan the whole folder again (F5)",
                self.conn.distro
            ));
        }
        let id = lock(&self.state.mirror)
            .as_ref()
            .and_then(|m| m.id_of(dir))
            .ok_or("that folder isn't part of this scan")?;
        self.state.rescan.start();
        if !self.conn.send(&Request::Rescan {
            scan: self.state.id,
            dir: id,
        }) {
            self.state
                .rescan
                .finish(None, true, Some("the connection was lost".into()));
        }
        Ok(RemoteScan {
            conn: self.conn.clone(),
            state: self.state.clone(),
            root: dir.clone(),
            rescan: true,
        })
    }
}

impl Drop for RemoteScan {
    fn drop(&mut self) {
        if !self.rescan {
            // The scan is no longer shown: let the server forget it.
            self.conn.send(&Request::Close {
                scan: self.state.id,
            });
            lock(&self.conn.scans).remove(&self.state.id);
        }
    }
}
