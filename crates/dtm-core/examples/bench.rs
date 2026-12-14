//! Scan a folder with several thread counts and print timings.
//!
//! cargo run --release -p dtm-core --example bench -- C:\Users [1,4,16,32]

use dtm_core::{format, ScanOptions, Scanner};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| ".".into());
    let counts: Vec<usize> = args
        .next()
        .map(|s| s.split(',').filter_map(|t| t.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![1, 4, 16, dtm_core::default_threads()]);

    for threads in counts {
        let h = Scanner::start(
            &path,
            ScanOptions {
                threads,
                time_limit: None,
                ..Default::default()
            },
        )
        .expect("scan");
        while !h.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let p = h.progress();
        println!(
            "threads={threads:>3}  {:>8.2}s  {:>12} files  {:>10} dirs  {:>10}  errors={}",
            p.elapsed.as_secs_f64(),
            format::count(p.files),
            format::count(p.dirs),
            format::bytes(h.root().size()),
            p.errors
        );
    }
}
