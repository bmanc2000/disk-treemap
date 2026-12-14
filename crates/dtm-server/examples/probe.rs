//! Try a server from the client side: start it with a command, list its mounts, scan a path and
//! print what came back, with timings.
//!
//! cargo run -p dtm-server --example probe -- /home wsl.exe -d Ubuntu --exec ~/bin/disk-treemap-server --stdio

use dtm_proto::{read_frame, skip_to_magic, write_frame, Event, Mirror, Request};
use std::io::{BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: probe <path to scan> <command that starts the server...>");
        std::process::exit(2);
    }
    let t = Instant::now();
    let mut child = Command::new(&args[1])
        .args(&args[2..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the server");
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut send = |req: Request| {
        write_frame(&mut input, &req).unwrap();
        input.flush().unwrap();
    };
    skip_to_magic(&mut output, 1 << 16).expect("server start");
    let mut next = || read_frame::<_, Event>(&mut output).unwrap().expect("event");
    let Event::Hello(info) = next() else {
        panic!("no Hello")
    };
    println!("connected in {:?}: {info:?}", t.elapsed());
    send(Request::Hello {
        proto: dtm_proto::PROTOCOL_VERSION,
        client_version: "probe".into(),
    });

    send(Request::ListMounts);
    if let Event::Mounts(mounts) = next() {
        for m in mounts {
            println!(
                "  mount {} ({}, {}) {:?}",
                m.point, m.fstype, m.label, m.space
            );
        }
    }

    let t = Instant::now();
    send(Request::Scan {
        scan: 1,
        path: args[0].clone(),
        threads: 0,
    });
    let mut mirror = None;
    let (mut frames, mut listed) = (0usize, 0usize);
    loop {
        let ev = next();
        frames += 1;
        match &ev {
            Event::Started { path, .. } => mirror = Some(Mirror::new(path.as_str())),
            Event::Listed { .. } => listed += 1,
            Event::Error { message, .. } => {
                println!("error: {message}");
                break;
            }
            Event::Done {
                progress,
                cancelled,
                ..
            } => {
                let root = mirror.as_ref().unwrap().root();
                println!(
                    "scanned {} in {:?} (server: {} ms, cancelled: {cancelled}): {} files, {} folders, {:.2} GB; {frames} frames, {listed} folders listed, {} unreadable",
                    args[0],
                    t.elapsed(),
                    progress.elapsed_ms,
                    root.file_count(),
                    root.dir_count(),
                    root.size() as f64 / 1e9,
                    progress.errors,
                );
                break;
            }
            _ => {}
        }
        if let Some(m) = mirror.as_mut() {
            m.apply(&ev).unwrap();
        }
    }
    drop(send);
    drop(input);
    let _ = child.wait();
}
