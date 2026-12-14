//! `disk-treemap-server`: runs inside a WSL distro and scans it for the Windows app, which
//! starts it through `wsl.exe` and talks to it over stdin/stdout (see dtm-proto and
//! docs/design/wsl-server.md).
//!
//! Usage: `disk-treemap-server --stdio` (one client on stdin/stdout, exits when it leaves), or
//! `disk-treemap-server --version`.

mod session;
mod stream;

use std::io::{BufReader, BufWriter, Write};
use std::sync::mpsc;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--stdio" => stdio(),
        "--version" | "-V" => println!(
            "disk-treemap-server {} (protocol {})",
            env!("CARGO_PKG_VERSION"),
            dtm_proto::PROTOCOL_VERSION
        ),
        _ => {
            eprintln!(
                "disk-treemap-server {}: scans this system for Disk Treemap on Windows.\n\
                 Usage: disk-treemap-server --stdio | --version",
                env!("CARGO_PKG_VERSION")
            );
            std::process::exit(2);
        }
    }
}

/// Serve one client on stdin/stdout until it closes stdin.
fn stdio() {
    let (tx, rx) = mpsc::channel();
    let writer = std::thread::Builder::new()
        .name("dtm-writer".into())
        .spawn(move || write_events(rx, std::io::stdout().lock()))
        .expect("writer thread");
    let mut session = session::Session::new(tx);
    let mut input = BufReader::new(std::io::stdin().lock());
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

/// Write events as they come, flushing whenever none are waiting: busy streams go out in large
/// writes, a lone event at once.
fn write_events(rx: mpsc::Receiver<dtm_proto::Event>, out: impl Write) {
    let mut w = BufWriter::with_capacity(1 << 16, out);
    let ok = w.write_all(dtm_proto::MAGIC).and_then(|_| w.flush());
    if ok.is_err() {
        std::process::exit(0);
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
            // The client has gone: nothing left to do.
            std::process::exit(0);
        }
    }
}
