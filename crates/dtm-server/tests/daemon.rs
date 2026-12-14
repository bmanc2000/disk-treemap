//! The resident server, through `connect` (Unix only): two clients share one server, which
//! exits once it has been idle for a while.
#![cfg(unix)]

use dtm_proto::{read_frame, skip_to_magic, write_frame, Event, Mirror, Request};
use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

struct Client {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Client {
    fn connect(socket: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_disk-treemap-server"))
            .arg("connect")
            .env("DISK_TREEMAP_SERVER_SOCKET", socket)
            .env("DISK_TREEMAP_SERVER_IDLE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        skip_to_magic(&mut output, 4096).unwrap();
        let Some(Event::Hello(_)) = read_frame(&mut output).unwrap() else {
            panic!("expected Hello")
        };
        Self { child, output }
    }

    fn send(&mut self, req: Request) {
        let input = self.child.stdin.as_mut().unwrap();
        write_frame(input, &req).unwrap();
        input.flush().unwrap();
    }

    /// Scan `path` and return the rebuilt tree's total size.
    fn scan_size(&mut self, path: &Path) -> u64 {
        self.send(Request::Scan {
            scan: 1,
            path: path.display().to_string(),
            threads: 2,
        });
        let mut mirror: Option<Mirror> = None;
        loop {
            let ev: Event = read_frame(&mut self.output).unwrap().unwrap();
            match &ev {
                Event::Started { path, .. } => mirror = Some(Mirror::new(path.as_str())),
                Event::Done { .. } => return mirror.unwrap().root().size(),
                Event::Error { message, .. } => panic!("{message}"),
                _ => {}
            }
            if let Some(m) = mirror.as_mut() {
                m.apply(&ev).unwrap();
            }
        }
    }

    /// Close stdin and wait for the bridge to exit.
    fn close(mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn clients_share_a_resident_server_that_exits_when_idle() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.bin"), vec![0u8; 1234]).unwrap();
    let sockets = tempfile::tempdir().unwrap();
    let socket = sockets.path().join("server.sock");

    let mut a = Client::connect(&socket);
    assert!(socket.exists(), "the first client started the server");
    let mut b = Client::connect(&socket);
    assert_eq!(a.scan_size(dir.path()), 1234);
    assert_eq!(b.scan_size(dir.path()), 1234);

    // While a client is connected, the server stays, however long it's idle.
    b.close();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(socket.exists(), "still serving a");
    assert_eq!(a.scan_size(dir.path()), 1234);

    // With no clients, it exits after its idle time (1 s here) and removes its socket.
    a.close();
    let deadline = Instant::now() + Duration::from_secs(10);
    while socket.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!socket.exists(), "the idle server exited");

    // The next client starts a new one.
    let mut c = Client::connect(&socket);
    assert_eq!(c.scan_size(dir.path()), 1234);
    c.close();
}
