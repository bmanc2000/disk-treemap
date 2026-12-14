//! Disk Treemap core: live directory model and multi-threaded scanner.

pub mod category;
pub mod format;
pub mod model;
pub mod mounts;
pub mod scanner;

pub use category::Category;
pub use model::{DirNode, DirState, FileEntry};
pub use scanner::{
    default_threads, max_threads, ScanHandle, ScanObserver, ScanOptions, ScanProgress, Scanner,
    MAX_ERRORS,
};
