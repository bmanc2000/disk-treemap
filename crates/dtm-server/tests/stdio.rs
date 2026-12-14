//! End to end: start the real server on stdin/stdout, scan a folder through the protocol, and
//! rebuild the tree with `Mirror`, as the Windows app will.

use dtm_proto::{read_frame, skip_to_magic, write_frame, Event, Mirror, Request, ROOT};
use std::fs;
use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_disk-treemap-server"))
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the server");
        let input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        skip_to_magic(&mut output, 4096).expect("magic");
        Self {
            child,
            input: Some(input),
            output,
        }
    }

    fn send(&mut self, req: Request) {
        let input = self.input.as_mut().expect("input open");
        write_frame(input, &req).unwrap();
        input.flush().unwrap();
    }

    fn next(&mut self) -> Event {
        read_frame(&mut self.output).unwrap().expect("an event")
    }

    /// Apply events to `mirror` until the scan's `Done`; returns how many `Listed` came.
    fn follow(&mut self, scan: u32, mirror: &mut Mirror) -> usize {
        let mut listed = 0;
        loop {
            let ev = self.next();
            match &ev {
                Event::Done { scan: s, .. } if *s == scan => return listed,
                Event::Listed { .. } => listed += 1,
                Event::Error { message, .. } => panic!("server error: {message}"),
                _ => {}
            }
            mirror.apply(&ev).unwrap();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write(path: &Path, size: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0u8; size]).unwrap();
}

#[test]
fn scans_and_rescans_through_the_protocol() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(&r.join("a.bin"), 100);
    write(&r.join("x/b.bin"), 200);
    write(&r.join("x/y/c.bin"), 300);
    write(&r.join("x/y/d.bin"), 400);
    fs::create_dir_all(r.join("z")).unwrap();

    let mut server = Server::start();
    let Event::Hello(info) = server.next() else {
        panic!("expected Hello first")
    };
    assert_eq!(info.proto, dtm_proto::PROTOCOL_VERSION);
    server.send(Request::Hello {
        proto: dtm_proto::PROTOCOL_VERSION,
        client_version: "test".into(),
    });

    server.send(Request::Scan {
        scan: 1,
        path: r.display().to_string(),
        threads: 4,
    });
    let Event::Started { scan: 1, dir, path } = server.next() else {
        panic!("expected Started")
    };
    assert_eq!(dir, ROOT);
    let mut mirror = Mirror::new(path);
    assert_eq!(server.follow(1, &mut mirror), 4, "one Listed per folder");
    let root = mirror.root().clone();
    assert_eq!(
        (root.size(), root.file_count(), root.dir_count()),
        (1000, 4, 3)
    );
    let x = root.sorted_children()[0].clone();
    assert_eq!((x.name.as_ref(), x.size()), ("x", 900));

    // Change x on disk and rescan just x.
    fs::remove_dir_all(r.join("x/y")).unwrap();
    write(&r.join("x/e.bin"), 5);
    let x_id = mirror.id_of(&x).unwrap();
    server.send(Request::Rescan { scan: 1, dir: x_id });
    assert_eq!(server.follow(1, &mut mirror), 1);
    assert_eq!(
        (root.size(), root.file_count(), root.dir_count()),
        (305, 3, 2)
    );

    // Requests about unknown scans or paths fail cleanly, and the server carries on.
    server.send(Request::Rescan { scan: 9, dir: 0 });
    assert!(matches!(server.next(), Event::Error { scan: Some(9), .. }));
    server.send(Request::Scan {
        scan: 2,
        path: r.join("missing").display().to_string(),
        threads: 1,
    });
    assert!(matches!(server.next(), Event::Error { scan: Some(2), .. }));

    server.send(Request::ListMounts);
    let Event::Mounts(mounts) = server.next() else {
        panic!("expected Mounts")
    };
    assert!(mounts.iter().all(|m| !m.point.starts_with("/mnt/c")));
}

#[test]
fn ends_when_the_client_closes_its_input() {
    let mut server = Server::start();
    assert!(matches!(server.next(), Event::Hello(_)));
    server.input = None;
    assert!(server.child.wait().unwrap().success());
}
