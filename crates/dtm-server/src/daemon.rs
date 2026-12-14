//! The resident server and the bridge to it (Unix only).
//!
//! The socket lives next to the server's binary, so each build has its own, and only its owner
//! can use it (mode 0600). `DISK_TREEMAP_SERVER_SOCKET` overrides where it is (for tests).

use crate::serve_client;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the resident server waits with no clients before it exits.
const IDLE: Duration = Duration::from_secs(5 * 60);

fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("DISK_TREEMAP_SERVER_SOCKET") {
        return p.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.with_file_name("server.sock")
}

fn idle_limit() -> Duration {
    std::env::var("DISK_TREEMAP_SERVER_IDLE")
        .ok()
        .and_then(|s| s.parse().ok())
        .map(Duration::from_secs)
        .unwrap_or(IDLE)
}

/// Connect to the resident server and check it answers with the magic.
fn attach() -> Option<UnixStream> {
    let mut s = UnixStream::connect(socket_path()).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut magic = [0u8; 8];
    s.read_exact(&mut magic).ok()?;
    s.set_read_timeout(None).ok()?;
    (&magic == dtm_proto::MAGIC).then_some(s)
}

/// Start `serve` in its own session, so it outlives this process and the `wsl.exe` that
/// started it.
fn start_server() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe and touches no memory of ours.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().is_ok()
}

/// What the app runs: relay stdin/stdout to the resident server, starting it if need be. This
/// waits until the server answers before relaying, so it never exits before the server has
/// detached (WSL ends a session's processes when the session ends). If no server can be
/// reached, serve the app from this process instead.
pub fn connect() {
    let mut server = attach();
    if server.is_none() && start_server() {
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            server = attach();
        }
    }
    let Some(server) = server else {
        return serve_client(std::io::stdin(), std::io::stdout());
    };
    let mut out = std::io::stdout();
    if out
        .write_all(dtm_proto::MAGIC)
        .and_then(|_| out.flush())
        .is_err()
    {
        return;
    }
    let Ok(mut to_server) = server.try_clone() else {
        return;
    };
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut to_server);
        // The app has gone: tell the server this client is done.
        let _ = to_server.shutdown(std::net::Shutdown::Write);
    });
    // Not io::copy: stdout is line-buffered, and frames rarely end in a newline. Pass each
    // chunk on as it comes.
    let mut from_server = server;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match from_server.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                if out.write_all(&buf[..n]).and_then(|_| out.flush()).is_err() {
                    return;
                }
            }
        }
    }
}

/// The resident server: one session per client, until there have been no clients for a while.
pub fn serve() {
    let path = socket_path();
    if UnixStream::connect(&path).is_ok() {
        return; // one is running already
    }
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));

    let clients = Arc::new(AtomicUsize::new(0));
    let last_seen = Arc::new(Mutex::new(Instant::now()));
    let idle = idle_limit();
    {
        let (clients, last_seen, path) = (clients.clone(), last_seen.clone(), path.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(
                (idle / 4).clamp(Duration::from_millis(250), Duration::from_secs(5)),
            );
            let since = last_seen.lock().map(|t| t.elapsed()).unwrap_or_default();
            if clients.load(Ordering::Acquire) == 0 && since >= idle {
                let _ = std::fs::remove_file(&path);
                std::process::exit(0);
            }
        });
    }

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        clients.fetch_add(1, Ordering::AcqRel);
        let (clients, last_seen) = (clients.clone(), last_seen.clone());
        std::thread::spawn(move || {
            if let Ok(input) = stream.try_clone() {
                serve_client(input, stream);
            }
            if let Ok(mut t) = last_seen.lock() {
                *t = Instant::now();
            }
            clients.fetch_sub(1, Ordering::AcqRel);
        });
    }
}
