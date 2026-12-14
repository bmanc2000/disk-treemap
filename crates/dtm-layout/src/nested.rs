//! Nested treemap of a `dtm_core::DirNode` subtree: folders contain their children.

use crate::{squarify, Rect};
use dtm_core::{Category, DirNode};
use std::collections::BinaryHeap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum TileKind {
    /// A folder frame. Its children are drawn on top of it.
    Dir(Arc<DirNode>),
    /// A single file.
    File(Category),
    /// Several items too small to draw individually. `category` is the file type holding most
    /// of their bytes (`None` when folders dominate).
    Small {
        count: usize,
        category: Option<Category>,
    },
}

#[derive(Debug, Clone)]
pub struct Tile {
    pub rect: Rect,
    pub depth: u16,
    pub name: Box<str>,
    pub size: u64,
    pub kind: TileKind,
    /// Index of the parent folder tile in the output, `None` for the root.
    pub parent: Option<usize>,
    /// For folder tiles: height of the label strip (0 if there is no room for a label).
    pub header: f64,
}

impl Tile {
    pub fn dir(&self) -> Option<&Arc<DirNode>> {
        match &self.kind {
            TileKind::Dir(d) => Some(d),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NestedOptions {
    /// Height of a folder's label strip.
    pub header: f64,
    /// Gap between a labelled folder frame and its children.
    pub padding: f64,
    /// Folders down to this depth below the root get a label strip (and padding). Deeper
    /// folders are drawn edge to edge with no label. The root itself never has a label.
    pub label_depth: u16,
    /// Items whose tile would be smaller than this (width or height, px) are merged.
    pub min_side: f64,
    /// Maximum folder depth below the root to expand.
    pub max_depth: u16,
    /// Hard cap on the number of tiles.
    pub max_tiles: usize,
}

impl Default for NestedOptions {
    fn default() -> Self {
        Self {
            header: 15.0,
            padding: 0.0,
            label_depth: 2,
            min_side: 3.0,
            max_depth: 24,
            max_tiles: 60_000,
        }
    }
}

enum Item {
    Dir(Arc<DirNode>),
    File(Box<str>, u64),
}

impl Item {
    fn size(&self) -> u64 {
        match self {
            Item::Dir(d) => d.size(),
            Item::File(_, s) => *s,
        }
    }
}

/// Lay out `root` and its descendants inside `bounds`.
///
/// Folders are expanded largest on-screen area first, so when `max_tiles` is reached it is the
/// smallest folders that are left as plain frames, never big visible ones. Tiles are returned
/// parent-first, so painting in order draws children over their folder frames, and the last
/// tile containing a point is the deepest one.
pub fn layout(root: &Arc<DirNode>, bounds: Rect, opts: &NestedOptions) -> Vec<Tile> {
    let mut out = vec![dir_tile(root, bounds, 0, None, opts)];
    let mut queue = BinaryHeap::from([ByArea(bounds.area(), 0)]);
    while let Some(ByArea(_, index)) = queue.pop() {
        if out.len() >= opts.max_tiles {
            break;
        }
        expand(index, opts, &mut out, &mut queue);
    }
    out
}

/// Heap entry: (on-screen area, tile index), ordered by area.
struct ByArea(f64, usize);
impl PartialEq for ByArea {
    fn eq(&self, o: &Self) -> bool {
        self.0.total_cmp(&o.0).is_eq()
    }
}
impl Eq for ByArea {}
impl PartialOrd for ByArea {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for ByArea {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0).then(o.1.cmp(&self.1))
    }
}

fn dir_tile(
    dir: &Arc<DirNode>,
    rect: Rect,
    depth: u16,
    parent: Option<usize>,
    opts: &NestedOptions,
) -> Tile {
    let has_header =
        depth >= 1 && depth <= opts.label_depth && rect.h >= opts.header * 2.0 && rect.w >= 30.0;
    Tile {
        rect,
        depth,
        name: dir.name.clone(),
        size: dir.size(),
        kind: TileKind::Dir(dir.clone()),
        parent,
        header: if has_header { opts.header } else { 0.0 },
    }
}

fn expand(index: usize, opts: &NestedOptions, out: &mut Vec<Tile>, queue: &mut BinaryHeap<ByArea>) {
    let (dir, rect, depth, header) = {
        let t = &out[index];
        let Some(d) = t.dir() else { return };
        (d.clone(), t.rect, t.depth, t.header)
    };
    if depth >= opts.max_depth {
        return;
    }
    let labelled = header > 0.0;
    let pad = if labelled && rect.w > opts.padding * 6.0 && rect.h > opts.padding * 6.0 {
        opts.padding
    } else {
        0.0
    };
    let inner = rect.inset(pad, header.max(pad), pad, pad);
    if inner.w < opts.min_side || inner.h < opts.min_side {
        return;
    }

    let mut items: Vec<Item> = dir
        .children()
        .iter()
        .filter(|c| c.size() > 0)
        .map(|c| Item::Dir(c.clone()))
        .collect();
    items.extend(
        dir.files()
            .iter()
            .filter(|f| f.size > 0)
            .map(|f| Item::File(f.name.clone(), f.size)),
    );
    if items.is_empty() {
        return;
    }
    items.sort_by_key(|i| std::cmp::Reverse(i.size()));

    // Merge the tail of items that would be too small to see.
    let total: u64 = items.iter().map(Item::size).sum();
    let min_area = opts.min_side * opts.min_side * 4.0;
    let keep = items
        .iter()
        .position(|it| (it.size() as f64 / total as f64 * inner.area()) < min_area)
        .unwrap_or(items.len());
    let small: Vec<Item> = items.split_off(keep);
    let small_size: u64 = small.iter().map(Item::size).sum();
    let small_category = dominant_category(&small);

    let mut sizes: Vec<f64> = items.iter().map(|i| i.size() as f64).collect();
    if small_size > 0 {
        sizes.push(small_size as f64);
    }
    let rects = squarify(&sizes, inner);

    for (item, r) in items.iter().zip(&rects) {
        if r.w < 1.0 || r.h < 1.0 {
            continue;
        }
        match item {
            Item::Dir(d) => {
                out.push(dir_tile(d, *r, depth + 1, Some(index), opts));
                queue.push(ByArea(r.area(), out.len() - 1));
            }
            Item::File(name, size) => out.push(Tile {
                rect: *r,
                depth: depth + 1,
                name: name.clone(),
                size: *size,
                kind: TileKind::File(Category::from_name(name)),
                parent: Some(index),
                header: 0.0,
            }),
        }
    }
    if small_size > 0 {
        out.push(Tile {
            rect: rects[rects.len() - 1],
            depth: depth + 1,
            name: format!("{} small items", small.len()).into_boxed_str(),
            size: small_size,
            kind: TileKind::Small {
                count: small.len(),
                category: small_category,
            },
            parent: Some(index),
            header: 0.0,
        });
    }
}

/// File category holding the most bytes among `items`; `None` if folders hold more.
fn dominant_category(items: &[Item]) -> Option<Category> {
    let mut by_cat: Vec<(Category, u64)> = Vec::new();
    let mut dir_bytes = 0u64;
    for it in items {
        match it {
            Item::Dir(d) => dir_bytes += d.size(),
            Item::File(name, size) => {
                let c = Category::from_name(name);
                match by_cat.iter_mut().find(|(k, _)| *k == c) {
                    Some((_, s)) => *s += size,
                    None => by_cat.push((c, *size)),
                }
            }
        }
    }
    let (cat, bytes) = by_cat.into_iter().max_by_key(|(_, s)| *s)?;
    (bytes >= dir_bytes).then_some(cat)
}
/// Index of the deepest tile containing the point.
pub fn hit_test(tiles: &[Tile], x: f64, y: f64) -> Option<usize> {
    tiles.iter().rposition(|t| t.rect.contains(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dtm_core::{ScanOptions, Scanner};

    #[test]
    fn lays_out_a_scanned_tree() {
        let dir = tempfile::tempdir().unwrap();
        for (p, n) in [
            ("a/1.mp4", 5000usize),
            ("a/2.rs", 3000),
            ("b/3.zip", 2000),
            ("4.txt", 1000),
        ] {
            let path = dir.path().join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, vec![0u8; n]).unwrap();
        }
        let root = Scanner::scan_blocking(
            dir.path(),
            ScanOptions {
                threads: 2,
                time_limit: None,
                ..Default::default()
            },
        )
        .unwrap();
        let tiles = layout(
            &root,
            Rect::new(0.0, 0.0, 800.0, 600.0),
            &NestedOptions::default(),
        );
        assert!(matches!(tiles[0].kind, TileKind::Dir(_)));
        let files: Vec<_> = tiles
            .iter()
            .filter(|t| matches!(t.kind, TileKind::File(_)))
            .collect();
        assert_eq!(files.len(), 4);
        let mp4 = files.iter().find(|t| &*t.name == "1.mp4").unwrap();
        assert!(matches!(mp4.kind, TileKind::File(Category::Video)));
        let (cx, cy) = (mp4.rect.x + mp4.rect.w / 2.0, mp4.rect.y + mp4.rect.h / 2.0);
        let hit = hit_test(&tiles, cx, cy).unwrap();
        assert_eq!(&*tiles[hit].name, "1.mp4");
        // Parent of the mp4 is folder "a".
        assert_eq!(&*tiles[mp4.parent.unwrap()].name, "a");
    }

    #[test]
    fn labels_only_the_top_levels() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("a/b/c/d");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("f.bin"), vec![0u8; 100_000]).unwrap();
        let root = Scanner::scan_blocking(dir.path(), ScanOptions::default()).unwrap();
        let tiles = layout(
            &root,
            Rect::new(0.0, 0.0, 800.0, 600.0),
            &NestedOptions::default(),
        );
        let header = |name: &str| tiles.iter().find(|t| &*t.name == name).unwrap().header;
        assert_eq!(tiles[0].header, 0.0, "root has no label");
        assert!(header("a") > 0.0 && header("b") > 0.0);
        assert_eq!(header("c"), 0.0);
        assert_eq!(header("d"), 0.0);
        // Unlabelled folders have no padding: the file fills folder d exactly.
        let d = tiles.iter().find(|t| &*t.name == "d").unwrap().rect;
        let f = tiles.iter().find(|t| &*t.name == "f.bin").unwrap().rect;
        assert!((d.area() - f.area()).abs() < 1e-6);
    }

    #[test]
    fn merges_tiny_items() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("big.bin"), vec![0u8; 1_000_000]).unwrap();
        for i in 0..50 {
            std::fs::write(dir.path().join(format!("t{i}.txt")), b"x").unwrap();
        }
        let root = Scanner::scan_blocking(dir.path(), ScanOptions::default()).unwrap();
        let tiles = layout(
            &root,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            &NestedOptions::default(),
        );
        assert!(tiles
            .iter()
            .any(|t| matches!(t.kind, TileKind::Small { count: 50, .. })));
    }
}
