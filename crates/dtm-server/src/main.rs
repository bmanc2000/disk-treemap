//! `disk-treemap-server`: runs inside a WSL distro and scans it for the Windows app, which
//! starts it through `wsl.exe` and talks to it over stdin/stdout (see dtm-proto and
//! docs/design/wsl-server.md).
//!
//! - `connect`: what the app runs. Relays stdin/stdout to the resident server, starting one if
//!   none is running; if that fails, serves the app itself, like `--stdio`.
//! - `serve`: the resident server. Listens on a Unix socket next to its binary, serves any number
//!   of clients, and exits once it has had none for a while (5 minutes; set
//!   `DISK_TREEMAP_SERVER_IDLE` in seconds), so the distro can stop.
//! - `--stdio`: serve one client on stdin/stdout, exiting when it leaves.

#[cfg(unix)]
mod daemon;
mod session;
mod stream;

use std::io::{BufReader, BufWriter, Read, Write};
use std::sync::mpsc;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--stdio" => serve_client(std::io::stdin(), std::io::stdout()),
        #[cfg(unix)]
        "connect" => daemon::connect(),
        #[cfg(unix)]
        "serve" => daemon::serve(),
        #[cfg(not(unix))]
        "connect" => serve_client(std::io::stdin(), std::io::stdout()),
        "--version" | "-V" => println!(
            "disk-treemap-server {} (protocol {})",
            env!("CARGO_PKG_VERSION"),
            dtm_proto::PROTOCOL_VERSION
        ),
        _ => {
            eprintln!(
                "disk-treemap-server {}: scans this system for Disk Treemap on Windows.\n\
                 Usage: disk-treemap-server connect | serve | --stdio | --version",
                env!("CARGO_PKG_VERSION")
            );
            std::process::exit(2);
        }
    }
}

/// Serve one client: read its requests from `input` until it ends, writing events to `output`.
pub fn serve_client(input: impl Read, output: impl Write + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    let writer = std::thread::Builder::new()
        .name("dtm-writer".into())
        .spawn(move || write_events(rx, output))
        .expect("writer thread");
    let mut session = session::Session::new(tx);
    let mut input = BufReader::new(input);
    loop {
        match dtm_proto::read_frame(&mut input) {
            Ok(Some(req)) => {
                if !session.handle(req) {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                session.error(None, format!("bad request: {e}"));
                break;
            }
        }
    }
    session.shut_down();
    drop(session);
    let _ = writer.join();
}

/// Write the magic, then events as they come, flushing whenever none are waiting: busy streams
/// go out in large writes, a lone event at once. Stops when the client has gone.
fn write_events(rx: mpsc::Receiver<dtm_proto::Event>, out: impl Write) {
    let mut w = BufWriter::with_capacity(1 << 16, out);
    if w.write_all(dtm_proto::MAGIC)
        .and_then(|_| w.flush())
        .is_err()
    {
        return;
    }
    while let Ok(event) = rx.recv() {
        let mut result = dtm_proto::write_frame(&mut w, &event);
        while result.is_ok() {
            match rx.try_recv() {
                Ok(event) => result = dtm_proto::write_frame(&mut w, &event),
                Err(_) => break,
            }
        }
        if result.and_then(|_| w.flush()).is_err() {
            return;
        }
    }
}
