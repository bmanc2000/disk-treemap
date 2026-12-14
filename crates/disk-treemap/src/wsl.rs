//! Scanning WSL distros through `disk-treemap-server`, which runs inside the distro (see
//! docs/design/wsl-server.md). The app starts it with `wsl.exe` (installing it first, if this
//! version isn't there yet) and talks to it over stdin/stdout, one connection per distro.
//!
//! A scan's tree is rooted at the folder's `\\wsl.localhost\<distro>\...` path, so every path the
//! app derives from it is one Windows can open.

mod client;

pub use client::RemoteScan;

use client::Conn;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The prefixes Windows reaches WSL distros by.
const UNC_PREFIXES: &[&str] = &[
    r"\\wsl.localhost\",
    r"\\wsl$\",
    r"\\?\UNC\wsl.localhost\",
    r"\\?\UNC\wsl$\",
];

/// `\\wsl.localhost\<distro>\a\b` (or `\\wsl$\...`) → (`<distro>`, `/a/b`).
pub fn parse_unc(path: &Path) -> Option<(String, String)> {
    let s = path.to_string_lossy().replace('/', "\\");
    let rest = UNC_PREFIXES.iter().find_map(|p| {
        s.get(..p.len())
            .filter(|head| head.eq_ignore_ascii_case(p))
            .map(|_| &s[p.len()..])
    })?;
    let (distro, tail) = rest.split_once('\\').unwrap_or((rest, ""));
    if distro.is_empty() {
        return None;
    }
    let tail = tail.trim_matches('\\').replace('\\', "/");
    Some((distro.to_string(), format!("/{tail}")))
}

/// (`<distro>`, `/a/b`) → `\\wsl.localhost\<distro>\a\b`.
pub fn unc(distro: &str, linux_path: &str) -> PathBuf {
    let tail = linux_path.trim_matches('/').replace('/', "\\");
    PathBuf::from(format!(r"\\wsl.localhost\{distro}\{tail}"))
}

/// A path as people read it: `u24: /home/me` for a WSL path, the path itself otherwise.
pub fn display(path: &Path) -> String {
    match parse_unc(path) {
        Some((distro, linux)) => format!("{distro}: {linux}"),
        None => path.display().to_string(),
    }
}

/// A `wsl.exe` command that shows no console window and writes UTF-8.
fn wsl_command() -> Command {
    let mut cmd = Command::new("wsl.exe");
    cmd.env("WSL_UTF8", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// An installed WSL distro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distro {
    pub name: String,
    pub running: bool,
    pub default: bool,
    /// 1 or 2.
    pub version: u8,
}

/// `wsl.exe -l -v` output (UTF-8) → distros. Docker Desktop's own distros are left out.
fn parse_list(text: &str) -> Vec<Distro> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let line = line.trim_matches(|c: char| c.is_whitespace() || c == '\0');
            let (default, line) = match line.strip_prefix('*') {
                Some(rest) => (true, rest.trim_start()),
                None => (false, line),
            };
            let mut f = line.split_whitespace();
            let (name, state, version) = (f.next()?, f.next()?, f.next()?);
            if name.starts_with("docker-desktop")
                || state == "Uninstalling"
                || state == "Installing"
            {
                return None;
            }
            Some(Distro {
                name: name.to_string(),
                running: state == "Running",
                default,
                version: version.parse().ok()?,
            })
        })
        .collect()
}

/// The app's way into WSL: the distro list, and one connection per distro.
pub struct Wsl {
    ctx: eframe::egui::Context,
    conns: Mutex<HashMap<String, Arc<Conn>>>,
    distros: Arc<Mutex<(Vec<Distro>, Option<Instant>)>>,
    listing: Arc<AtomicBool>,
}

impl Wsl {
    pub fn new(ctx: eframe::egui::Context) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            conns: Mutex::new(HashMap::new()),
            distros: Arc::new(Mutex::new((Vec::new(), None))),
            listing: Arc::new(AtomicBool::new(false)),
        })
    }

    /// The distros, as last listed. Lists them again in the background when that was more than a
    /// few seconds ago (it's read every frame a menu is open), and repaints when that's done.
    pub fn distros(&self) -> Vec<Distro> {
        let guard = self.distros.lock().unwrap_or_else(|e| e.into_inner());
        let stale = guard.1.is_none_or(|t| t.elapsed() > Duration::from_secs(5));
        let list = guard.0.clone();
        drop(guard);
        if stale && !self.listing.swap(true, Ordering::AcqRel) {
            let (distros, listing, ctx) =
                (self.distros.clone(), self.listing.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let found = wsl_command()
                    .args(["-l", "-v"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| parse_list(&String::from_utf8_lossy(&o.stdout)))
                    .unwrap_or_default();
                let mut guard = distros.lock().unwrap_or_else(|e| e.into_inner());
                let changed = guard.0 != found;
                *guard = (found, Some(Instant::now()));
                drop(guard);
                listing.store(false, Ordering::Release);
                if changed {
                    ctx.request_repaint();
                }
            });
        }
        list
    }

    /// (free, total) bytes of a connected distro's root filesystem.
    pub fn space(&self, distro: &str) -> Option<(u64, u64)> {
        let conns = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        conns.get(distro).and_then(|c| c.root_space())
    }

    /// Start scanning `linux_path` in `distro`. Connecting (which may start the distro and
    /// install the server) happens in the background: poll the result.
    pub fn scan(self: &Arc<Self>, distro: String, linux_path: String, threads: usize) -> Pending {
        let status = Arc::new(Mutex::new(format!("Connecting to {distro}…")));
        let (tx, rx) = mpsc::channel();
        let (wsl, st, d) = (self.clone(), status.clone(), distro.clone());
        std::thread::spawn(move || {
            let say = |s: String| {
                *st.lock().unwrap_or_else(|e| e.into_inner()) = s;
                wsl.ctx.request_repaint();
            };
            let result = wsl
                .conn(&d, &say)
                .and_then(|conn| conn.scan(&linux_path, threads, &say));
            let _ = tx.send(result);
            wsl.ctx.request_repaint();
        });
        Pending { status, result: rx }
    }

    /// The live connection to `distro`, or a new one.
    fn conn(&self, distro: &str, say: &dyn Fn(String)) -> Result<Arc<Conn>, String> {
        let live = {
            let conns = self.conns.lock().unwrap_or_else(|e| e.into_inner());
            conns.get(distro).filter(|c| c.alive()).cloned()
        };
        if let Some(c) = live {
            return Ok(c);
        }
        // Not under the lock: connecting can take seconds (starting the distro), and the UI
        // reads `conns` every frame. Two scans started at once may both connect; the second
        // connection replaces the first in the map, and both work.
        let conn = Conn::open(distro, self.ctx.clone(), say)?;
        let mut conns = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        conns.insert(distro.to_string(), conn.clone());
        Ok(conn)
    }
}

/// A WSL scan being set up.
pub struct Pending {
    status: Arc<Mutex<String>>,
    result: Receiver<Result<RemoteScan, String>>,
}

impl Pending {
    /// What it's doing: "Starting u24…", "Installing the server…".
    pub fn status(&self) -> String {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The scan, once it has started, or why it couldn't.
    pub fn poll(&self) -> Option<Result<RemoteScan, String>> {
        match self.result.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("the connection attempt failed".into()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_paths() {
        let p = |s: &str| parse_unc(Path::new(s));
        assert_eq!(
            p(r"\\wsl.localhost\Ubuntu\home\me"),
            Some(("Ubuntu".into(), "/home/me".into()))
        );
        assert_eq!(p(r"\\WSL$\u24\"), Some(("u24".into(), "/".into())));
        assert_eq!(p(r"\\wsl.localhost\u24"), Some(("u24".into(), "/".into())));
        assert_eq!(
            p("//wsl.localhost/u24/usr/lib/"),
            Some(("u24".into(), "/usr/lib".into()))
        );
        assert_eq!(
            p(r"\\?\UNC\wsl.localhost\u24\x"),
            Some(("u24".into(), "/x".into()))
        );
        assert_eq!(p(r"C:\Users"), None);
        assert_eq!(
            display(Path::new(r"\\wsl.localhost\u24\home\me")),
            "u24: /home/me"
        );
        assert_eq!(display(Path::new(r"\\wsl.localhost\u24\")), "u24: /");
        assert_eq!(display(Path::new(r"C:\Users")), r"C:\Users");
        assert_eq!(p(r"\\server\share"), None);
        assert_eq!(
            unc("u24", "/home/me"),
            PathBuf::from(r"\\wsl.localhost\u24\home\me")
        );
        assert_eq!(unc("u24", "/"), PathBuf::from(r"\\wsl.localhost\u24\"));
    }

    #[test]
    fn lists_distros() {
        let text = "  NAME              STATE           VERSION\n\
                    * u24-old           Stopped         2\n  \
                    u24               Running         2\n  \
                    legacy            Stopped         1\n  \
                    docker-desktop    Running         2\n  \
                    gone              Uninstalling    2\n";
        let d = parse_list(text);
        let names: Vec<_> = d
            .iter()
            .map(|d| (d.name.as_str(), d.running, d.default, d.version))
            .collect();
        assert_eq!(
            names,
            [
                ("u24-old", false, true, 2),
                ("u24", true, false, 2),
                ("legacy", false, false, 1)
            ]
        );
    }

    /// End to end through a real distro: connect (installing the server), scan, rescan, and
    /// refuse a Windows drive. Needs WSL and a staged server (`task wsl-server`):
    /// `$env:DTM_TEST_DISTRO='u24'; cargo test -p disk-treemap -- --ignored`
    #[test]
    #[ignore]
    fn scans_a_distro() {
        use std::time::Duration;
        let distro = std::env::var("DTM_TEST_DISTRO").expect("set DTM_TEST_DISTRO");
        if std::env::var_os("DISK_TREEMAP_WSL_DIR").is_none() {
            let staged = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/wsl");
            std::env::set_var("DISK_TREEMAP_WSL_DIR", staged);
        }
        let sh = |script: &str| {
            let out = wsl_command()
                .args(["-d", &distro, "--exec", "/bin/sh", "-c", script])
                .output()
                .unwrap();
            assert!(out.status.success(), "{script}: {out:?}");
        };
        let dir = format!("/tmp/dtm-test-{}", std::process::id());
        sh(&format!(
            "set -e; mkdir -p {dir}/x/y {dir}/z; cd {dir}; head -c 100 /dev/zero > a; \
             head -c 200 /dev/zero > x/b; head -c 300 /dev/zero > x/y/c; head -c 400 /dev/zero > x/y/d"
        ));

        let wsl = Wsl::new(eframe::egui::Context::default());
        let wait = |pending: &Pending| loop {
            if let Some(r) = pending.poll() {
                return r;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let finish = |scan: &RemoteScan| {
            while !scan.is_finished() {
                std::thread::sleep(Duration::from_millis(20));
            }
        };

        let scan = wait(&wsl.scan(distro.clone(), dir.clone(), 2)).expect("scan starts");
        finish(&scan);
        let root = scan.root().clone();
        assert_eq!(root.path(), unc(&distro, &dir));
        assert_eq!(
            (root.size(), root.file_count(), root.dir_count()),
            (1000, 4, 3)
        );
        assert!(
            wsl.space(&distro).is_some(),
            "the distro's free space is known"
        );

        sh(&format!("rm -r {dir}/x/y; head -c 5 /dev/zero > {dir}/x/e"));
        let x = root.sorted_children()[0].clone();
        assert_eq!(x.name.as_ref(), "x");
        let rescan = scan.rescan(&x).expect("rescan starts");
        finish(&rescan);
        assert_eq!(rescan.failure(), None);
        assert_eq!(
            (root.size(), root.file_count(), root.dir_count()),
            (305, 3, 2)
        );

        let refused = wait(&wsl.scan(distro.clone(), "/mnt/c".into(), 1));
        assert!(refused.is_err_and(|e| e.contains("Windows drive")));

        // The server goes away (as when the distro shuts down): the scan says so, a folder
        // rescan is refused, and a new scan reconnects, starting a new server.
        assert_eq!(scan.failure(), None);
        sh("pkill -f 'disk-treemap-server[ ]serve' || true");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while scan.failure().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(scan.failure(), Some(format!("Disconnected from {distro}")));
        assert!(scan
            .rescan(&x)
            .is_err_and(|e| e.contains("scan the whole folder")));
        let again = wait(&wsl.scan(distro.clone(), dir.clone(), 2)).expect("reconnects");
        finish(&again);
        assert_eq!(again.root().size(), 305);
        assert_eq!(again.failure(), None);

        drop((scan, again));
        sh(&format!("rm -r {dir}"));
    }
}
