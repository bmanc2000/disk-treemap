use dtm_core::{DirState, ScanOptions, Scanner};
use std::fs;
use std::path::Path;
use std::time::Duration;

fn write(path: &Path, size: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0u8; size]).unwrap();
}

/// Builds:
/// root/a.bin (100)
/// root/x/b.bin (200)
/// root/x/y/c.bin (300)
/// root/x/y/d.bin (400)
/// root/z/ (empty)
fn sample_tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(&r.join("a.bin"), 100);
    write(&r.join("x/b.bin"), 200);
    write(&r.join("x/y/c.bin"), 300);
    write(&r.join("x/y/d.bin"), 400);
    fs::create_dir_all(r.join("z")).unwrap();
    dir
}

#[test]
fn totals_are_aggregated_up_the_tree() {
    let dir = sample_tree();
    for threads in [1, 2, 8] {
        let root = Scanner::scan_blocking(
            dir.path(),
            ScanOptions {
                threads,
                time_limit: None,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(root.size(), 1000, "threads={threads}");
        assert_eq!(root.file_count(), 4);
        assert_eq!(root.dir_count(), 3);
        assert_eq!(root.state(), DirState::Done);

        let kids = root.sorted_children();
        assert_eq!(kids[0].name.as_ref(), "x");
        assert_eq!(kids[0].size(), 900);
        assert_eq!(kids[1].name.as_ref(), "z");
        assert_eq!(kids[1].size(), 0);

        let y = &kids[0].sorted_children()[0];
        assert_eq!(y.size(), 700);
        assert_eq!(y.sorted_files()[0].size, 400);
        assert_eq!(y.path(), dir.path().join("x").join("y"));
        assert_eq!(y.ancestry().len(), 3);
    }
}

#[test]
fn uses_requested_number_of_threads() {
    let dir = sample_tree();
    let h = Scanner::start(
        dir.path(),
        ScanOptions {
            threads: 3,
            time_limit: None,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(h.threads(), 3);
    assert_eq!(h.progress().threads, 3);
    let root = h.wait();
    assert_eq!(root.size(), 1000);
}

#[test]
fn many_dirs_parallel_matches_single_thread() {
    let dir = tempfile::tempdir().unwrap();
    let mut expected = 0u64;
    for i in 0..40 {
        for j in 0..10 {
            let size = i * 10 + j + 1;
            write(&dir.path().join(format!("d{i}/e{j}/f.bin")), size);
            expected += size as u64;
        }
    }
    let a = Scanner::scan_blocking(
        dir.path(),
        ScanOptions {
            threads: 1,
            time_limit: None,
            ..Default::default()
        },
    )
    .unwrap();
    let b = Scanner::scan_blocking(
        dir.path(),
        ScanOptions {
            threads: 16,
            time_limit: None,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(a.size(), expected);
    assert_eq!(b.size(), expected);
    assert_eq!(b.file_count(), 400);
    assert_eq!(b.dir_count(), 440);
}

#[test]
fn rejects_files_and_missing_paths() {
    let dir = sample_tree();
    assert!(Scanner::start(dir.path().join("a.bin"), ScanOptions::default()).is_err());
    assert!(Scanner::start(dir.path().join("nope"), ScanOptions::default()).is_err());
}

#[test]
fn cancel_stops_the_scan() {
    let dir = sample_tree();
    let h = Scanner::start(
        dir.path(),
        ScanOptions {
            threads: 2,
            time_limit: None,
            ..Default::default()
        },
    )
    .unwrap();
    h.cancel();
    let p = h.progress();
    assert!(p.cancelled);
    let root = h.wait();
    assert!(root.size() <= 1000);
}

#[test]
fn zero_time_limit_times_out() {
    let dir = sample_tree();
    let h = Scanner::start(
        dir.path(),
        ScanOptions {
            threads: 2,
            time_limit: Some(Duration::ZERO),
            ..Default::default()
        },
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let p = h.progress();
    assert!(p.finished);
    assert!(p.timed_out);
}

#[cfg(windows)]
#[test]
fn junctions_are_not_followed() {
    let dir = sample_tree();
    let link = dir.path().join("loop");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(dir.path())
        .output()
        .unwrap();
    if !status.status.success() {
        eprintln!("mklink not available, skipping");
        return;
    }
    let root = Scanner::scan_blocking(dir.path(), ScanOptions::default()).unwrap();
    assert_eq!(root.size(), 1000);
    assert_eq!(root.dir_count(), 3);
}

#[test]
fn rescan_brings_a_subtree_up_to_date() {
    let dir = sample_tree();
    let root = Scanner::scan_blocking(dir.path(), ScanOptions::default()).unwrap();
    assert_eq!(root.size(), 1000);
    let x = root.sorted_children()[0].clone();
    assert_eq!(x.name.as_ref(), "x");
    assert_eq!(x.size(), 900);

    // x changes on disk: a file grows, one is added, the subfolder y goes.
    write(&dir.path().join("x/b.bin"), 250);
    write(&dir.path().join("x/new.bin"), 50);
    fs::remove_dir_all(dir.path().join("x/y")).unwrap();

    let x = Scanner::rescan(&x, ScanOptions::default()).unwrap().wait();
    assert_eq!(x.state(), DirState::Done);
    assert_eq!(x.size(), 300);
    assert_eq!(x.file_count(), 2);
    assert_eq!(x.dir_count(), 0);
    // The root's totals follow: its own a.bin (100) and z, plus the new x.
    assert_eq!(root.size(), 400);
    assert_eq!(root.file_count(), 3);
    assert_eq!(root.dir_count(), 2);
    // x is still the same node in the tree, with its path intact.
    assert!(root
        .children()
        .iter()
        .any(|c| std::sync::Arc::ptr_eq(c, &x)));
    assert_eq!(x.path(), dir.path().join("x"));
}

/// What the WSL server and client do, in one process: an observer hears each folder as it's
/// listed and rebuilds the tree with `DirNode`'s public calls. The copy must match the scan.
#[test]
fn an_observer_can_mirror_the_tree() {
    use dtm_core::{DirNode, ScanObserver};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// Keyed by the scanned folder's address: the mirror folder that stands for it.
    struct Mirror {
        nodes: Mutex<HashMap<usize, Arc<DirNode>>>,
        root: Arc<DirNode>,
    }
    impl ScanObserver for Mirror {
        fn listed(&self, dir: &Arc<DirNode>) {
            let mut nodes = self.nodes.lock().unwrap();
            // A folder is always heard of before its subfolders, so its mirror exists already.
            let copy = match dir.parent() {
                None => self.root.clone(),
                Some(_) => nodes[&(Arc::as_ptr(dir) as usize)].clone(),
            };
            let kids: Vec<Arc<DirNode>> = dir
                .children()
                .iter()
                .map(|k| {
                    let m = DirNode::new_child(&copy, k.name.clone());
                    nodes.insert(Arc::as_ptr(k) as usize, m.clone());
                    m
                })
                .collect();
            copy.publish(dir.files().clone(), kids);
        }
    }

    let dir = sample_tree();
    let mirror = Arc::new(Mirror {
        nodes: Mutex::new(HashMap::new()),
        root: DirNode::new_root(dir.path().to_path_buf()),
    });
    let scanned = Scanner::scan_blocking(
        dir.path(),
        ScanOptions {
            threads: 4,
            observer: Some(mirror.clone()),
            ..Default::default()
        },
    )
    .unwrap();

    fn same(a: &Arc<DirNode>, b: &Arc<DirNode>) {
        assert_eq!(a.name, b.name);
        assert_eq!(
            (a.size(), a.file_count(), a.dir_count(), a.state()),
            (b.size(), b.file_count(), b.dir_count(), b.state()),
            "{}",
            a.path().display()
        );
        let (ka, kb) = (a.sorted_children(), b.sorted_children());
        assert_eq!(ka.len(), kb.len());
        for (x, y) in ka.iter().zip(&kb) {
            same(x, y);
        }
    }
    same(&scanned, &mirror.root);
    assert_eq!(mirror.root.size(), 1000);
    assert_eq!(
        mirror.root.sorted_children()[0].sorted_children()[0].path(),
        dir.path().join("x").join("y")
    );
}
