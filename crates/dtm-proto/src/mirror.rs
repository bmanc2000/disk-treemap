//! Rebuilds a streamed scan as a `DirNode` tree, with the scanner's own calls, so the app can
//! show a remote scan exactly as it shows a local one.

use crate::{DirId, Event, ROOT};
use dtm_core::{DirNode, DirState, FileEntry};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// One scan's tree, built from its events. Apply them in the order they arrive.
pub struct Mirror {
    root: Arc<DirNode>,
    /// Indexed by [`DirId`]. Folders a rescan replaced stay here, unreachable from the root.
    nodes: Vec<Arc<DirNode>>,
    /// A node's address → its id, for [`Mirror::id_of`].
    ids: HashMap<usize, DirId>,
}

impl Mirror {
    /// An empty tree for a scan of `path` (as given by [`Event::Started`]).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let root = DirNode::new_root(path.into());
        let mut ids = HashMap::new();
        ids.insert(Arc::as_ptr(&root) as usize, ROOT);
        Self {
            nodes: vec![root.clone()],
            root,
            ids,
        }
    }

    pub fn root(&self) -> &Arc<DirNode> {
        &self.root
    }

    pub fn node(&self, id: DirId) -> Option<&Arc<DirNode>> {
        self.nodes.get(usize::try_from(id).ok()?)
    }

    /// The id the server knows `node` by, to ask for a rescan of it.
    pub fn id_of(&self, node: &Arc<DirNode>) -> Option<DirId> {
        self.ids.get(&(Arc::as_ptr(node) as usize)).copied()
    }

    /// Apply one of this scan's events. Events for other scans, and ones that carry no tree
    /// changes, are ignored. An error means the stream doesn't fit the tree (a protocol bug).
    pub fn apply(&mut self, event: &Event) -> Result<(), String> {
        match event {
            Event::Started { dir, .. } if *dir != ROOT => {
                // A rescan: the server has dropped the folder's contents; do the same.
                self.get(*dir)?.reset();
            }
            Event::Listed {
                dir,
                files,
                subdirs,
                first_child,
                ..
            } => {
                let node = self.get(*dir)?.clone();
                if *first_child != self.nodes.len() as DirId {
                    return Err(format!(
                        "folder {dir}: subfolders start at {first_child}, expected {}",
                        self.nodes.len()
                    ));
                }
                let kids: Vec<Arc<DirNode>> = subdirs
                    .iter()
                    .map(|name| {
                        let kid = DirNode::new_child(&node, name.as_str().into());
                        self.ids
                            .insert(Arc::as_ptr(&kid) as usize, self.nodes.len() as DirId);
                        self.nodes.push(kid.clone());
                        kid
                    })
                    .collect();
                let files = files
                    .iter()
                    .map(|f| FileEntry {
                        name: f.name.as_str().into(),
                        size: f.size,
                    })
                    .collect();
                node.publish(files, kids);
            }
            Event::Failed { dir, .. } => self.get(*dir)?.set_state(DirState::Error),
            _ => {}
        }
        Ok(())
    }

    fn get(&self, id: DirId) -> Result<&Arc<DirNode>, String> {
        self.node(id).ok_or_else(|| format!("unknown folder {id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileInfo;

    fn listed(dir: DirId, files: &[(&str, u64)], subdirs: &[&str], first_child: DirId) -> Event {
        Event::Listed {
            scan: 1,
            dir,
            files: files
                .iter()
                .map(|(n, s)| FileInfo {
                    name: n.to_string(),
                    size: *s,
                })
                .collect(),
            subdirs: subdirs.iter().map(|s| s.to_string()).collect(),
            first_child,
        }
    }

    #[test]
    fn builds_and_rescans() {
        let mut m = Mirror::new("/data");
        m.apply(&listed(0, &[("a", 100)], &["x", "z"], 1)).unwrap();
        m.apply(&listed(1, &[("b", 200)], &["y"], 3)).unwrap();
        m.apply(&listed(3, &[("c", 300), ("d", 400)], &[], 4))
            .unwrap();
        m.apply(&listed(2, &[], &[], 4)).unwrap();
        let root = m.root().clone();
        assert_eq!(
            (root.size(), root.file_count(), root.dir_count()),
            (1000, 4, 3)
        );
        let x = m.node(1).unwrap().clone();
        assert_eq!(m.id_of(&x), Some(1));

        // Rescan x: it loses y and gains a file.
        m.apply(&Event::Started {
            scan: 1,
            dir: 1,
            path: "/data/x".into(),
        })
        .unwrap();
        assert_eq!(root.size(), 100);
        m.apply(&listed(1, &[("b", 200), ("e", 5)], &[], 4))
            .unwrap();
        assert_eq!(
            (root.size(), root.file_count(), root.dir_count()),
            (305, 3, 2)
        );
    }

    #[test]
    fn rejects_a_stream_that_does_not_fit() {
        let mut m = Mirror::new("/");
        assert!(m.apply(&listed(5, &[], &[], 1)).is_err());
        assert!(m.apply(&listed(0, &[], &["x"], 9)).is_err());
    }
}
