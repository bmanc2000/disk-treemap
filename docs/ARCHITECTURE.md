# Disk Treemap — Architecture

Disk Treemap shows where disk space goes, as a treemap of folders and files. It ships as two
Windows programs that share one engine:

1. **`disk-treemap.exe`**: a desktop app with a folder tree, a zoomable treemap, and controls
   for the scan.
2. **`dtm_preview.dll`**: an Explorer *preview handler*. When a folder is selected in Explorer
   with the preview pane open, it draws a small treemap of that folder.

## Workspace layout

```
disk-treemap/
├─ Cargo.toml                 workspace root
├─ crates/
│  ├─ dtm-core/               scanning engine and data model (no UI)
│  │  ├─ model.rs             DirNode / FileEntry: tree that updates while it is scanned
│  │  ├─ scanner.rs           threaded recursive scan, progress, cancellation
│  │  ├─ mounts.rs            Linux mount list (/proc/mounts), for the WSL server
│  │  ├─ category.rs          file extension → category (video, images, code, …)
│  │  └─ format.rs            human-readable sizes and counts
│  ├─ dtm-layout/             squarified treemap layout (pure maths, no I/O)
│  ├─ dtm-proto/              WSL protocol: messages, framing, Mirror (rebuilds a streamed scan)
│  ├─ dtm-server/             disk-treemap-server, runs in a WSL distro (see design/wsl-server.md)
│  ├─ disk-treemap/           desktop app (eframe / egui)
│  └─ dtm-preview/            preview handler COM DLL (windows crate, Direct2D)
├─ scripts/
│  ├─ register-preview.ps1    registers the DLL with Explorer (per user, no admin)
│  └─ unregister-preview.ps1
└─ docs/
   ├─ ARCHITECTURE.md         this file
   ├─ PLAN.md                 build plan with live status
   └─ design/wsl-server.md    2.0: scanning WSL distros through a server in the distro
```

How the crates depend on each other:

```
            dtm-layout ──┐
                         ├──► disk-treemap (exe)
dtm-core ────────────────┤
                         └──► dtm-preview (cdylib)
```

`dtm-proto` and `dtm-server` (2.0, in progress) build on `dtm-core` too: the server scans with
it inside a WSL distro, and `dtm-proto::Mirror` rebuilds the streamed tree as `DirNode`s on the
Windows side.

`dtm-core` and `dtm-layout` don't depend on each other. The app and the DLL feed
`dtm-layout` with sizes taken from `dtm-core` nodes.

## Data model (`dtm-core::model`)

The tree has to be readable *while* it is being built, so the UI can draw a treemap that fills
in as the scan runs. Each directory is an `Arc<DirNode>`:

```rust
pub struct DirNode {
    pub name: Box<str>,
    parent: Weak<DirNode>,
    size: AtomicU64,          // total bytes in this subtree
    file_count: AtomicU64,    // total files in this subtree
    dir_count: AtomicU64,     // total subfolders in this subtree
    state: AtomicU8,          // Pending | Scanning | Done | Error
    children: RwLock<Vec<Arc<DirNode>>>,
    files: RwLock<Vec<FileEntry>>,   // files directly in this folder
}
pub struct FileEntry { pub name: Box<str>, pub size: u64 }
```

* When a worker finishes listing a folder, it adds that folder's file bytes and counts to the
  folder itself **and to every ancestor**: an atomic `fetch_add` up the parent chain, which is
  roughly 10–30 steps. So every node's `size()` is always the correct total of everything
  scanned so far, with no locks on the read path and no final pass to add sizes up.
* `children` and `files` are written once per folder, by the worker that lists it, so the
  locks are almost never contended. The UI takes short read locks when it builds a layout.
* `parent` is a `Weak` reference, so the tree has no reference cycles and frees cleanly.
* **Building a tree from elsewhere.** `DirNode::new_root`, `new_child`, `publish`, `set_state`
  and `reset` are public: they're the calls the scanner makes, so a tree built from another
  source (the 2.0 WSL client, from the server's stream) keeps its totals the same way.

Sizes are **logical** file sizes (`metadata.len()`), the same as Explorer's "Size". The size on
disk (after compression or sparse files) may be added later as an option.

## Threaded scanning (`dtm-core::scanner`)

```
           ┌──────────────── rayon ThreadPool (N threads) ────────────────┐
 root ───► │ scan_dir(C:\a) ─ spawn ─► scan_dir(C:\a\x) ─ spawn ─► …      │
           │        └──────── spawn ─► scan_dir(C:\a\y)                   │
           │  each worker: read_dir → files: add sizes up the parents     │
           │                        → subdirs: create child + spawn task  │
           └──────────────────────────────────────────────────────────────┘
                      │ AtomicU64 counters          ▲ AtomicBool cancel
                      ▼                             │
                ScanProgress (files, dirs, bytes, errors, elapsed)
```

* **Threads**: a `rayon::ThreadPool` built with exactly the number of threads the user picked
  (`ScanOptions::threads`). Each folder becomes a task spawned into a `rayon::scope`, and the
  pool's work stealing balances deep and shallow branches with no extra code. Tasks live on the
  heap, so deep folder trees can't overflow the stack.
* **Default thread count** is `std::thread::available_parallelism()`, the number of logical
  cores. Scanning mostly waits on the file system, so the app allows 1 to 4 × that number.
* **Listing a folder** uses `std::fs::read_dir`. On Windows this wraps
  `FindFirstFileExW`/`FindNextFileW`, which already return each file's size and attributes, so
  no file is opened.
* **Links**: entries where `file_type().is_symlink()` is true are skipped. On Windows that
  covers symlinks *and* junctions (both are "name surrogate" reparse points), which stops
  double counting and loops such as `AppData\Local\Application Data`. OneDrive placeholders
  are reparse points too, but not name surrogates, so they are still counted. Hard links are
  counted once per link.
* **Errors**: a folder that can't be read (access denied, removed during the scan) is marked
  `Error`, counted in `ScanProgress::errors`, and skipped. The scan carries on.
* **Cancellation**: `ScanHandle::cancel()` sets a flag that every task checks before it starts.
  Dropping the handle cancels the scan too.
* **Progress**: lock-free counters, which the UI reads every frame.
* **Observer**: `ScanOptions::observer`, a `ScanObserver`, hears `listed(dir)` as each folder is
  published and `failed(dir, error)` when one can't be read. It's called on the worker threads,
  and always for a folder before any of its subfolders, so forwarding the calls in order is
  enough to rebuild the tree elsewhere. The WSL server streams scans this way.
* **Unix**: a scan stays on the filesystem it started on (like `du -x`), so `/` doesn't take in
  `/proc`, `/sys` or WSL's Windows drives.

`Scanner::start(path, options) -> ScanHandle` returns straight away. The handle gives access to
`root()`, a live `Arc<DirNode>`, plus `progress()`, `is_finished()` and `cancel()`. The scan runs
on its own coordinator thread, which owns the pool, so neither the UI thread nor Explorer's
thread ever blocks.

## Treemap layout (`dtm-layout`)

This crate implements the **squarified** algorithm (Bruls, Huizing and van Wijk, 2000):

```rust
pub fn squarify(sizes: &[f64], rect: Rect) -> Vec<Rect>   // sizes sorted largest first
```

It is pure and has no knowledge of files. The app nests it: it lays out a folder's children
inside the folder's rectangle, leaving a 14 px header strip for the folder's name, then repeats
for each child folder. It stops when a rectangle is smaller than about 3 × 3 px or a depth limit
is reached. Files in one folder that are each too small to see are merged into a single grey
*"N small files"* block.

## Desktop app (`disk-treemap`, eframe/egui)

```
┌ Toolbar: Open · Rescan · Up · breadcrumb · Threads [N] · progress ───────┐
├ Tree panel (left) ──────────┬ Details cards (size · % · files · folders) ┤
│ expand one level at a time  ├──────────────────────────────────────────── ┤
│ sorted by size, % bar       │ Treemap (custom painting)                   │
│ select ⇄ treemap focus      │ hover shows path · click selects            │
│                             │ double-click zooms in                       │
└ Status bar: hovered path / totals / time and thread count ───────────────┘
```

* **State**: `App { scan: Option<Scan>, focus: Arc<DirNode>, selection, … }`. A `Scan` is a
  local `ScanHandle` or a `wsl::RemoteScan`; both give an ordinary `DirNode` tree.
  The tree panel, the treemap, the breadcrumb and the details cards all read the same
  `focus`/`selection`, so selecting in one place updates the others.
* **Rendering**: egui is immediate mode. While a scan is running, the layout is rebuilt at most
  4 times a second; once the scan is done, it is rebuilt only when the focus or the window size
  changes. Rectangles are painted with `Painter::rect_filled`, which comfortably handles tens
  of thousands of rectangles. Colours come from `dtm-core::category`.
* **Settings** (the thread count, the last folder) are saved to
  `%APPDATA%\DiskTreemap\settings.json`. A new thread count is used for the next scan, and if a
  scan is running it restarts with the new count.
* **Command line**: `disk-treemap.exe [PATH] [--threads N]`. The preview pane's "Open in Disk
  Treemap" link starts the app this way.
* **Context menu**: Open in Explorer, Copy path.
* **WSL distros** (`wsl`, 2.0): the drive picker lists them (`wsl.exe -l -v`, in the
  background). A `\\wsl.localhost\<distro>\…` or `\\wsl$\…` path, however it arrives (picker,
  folder dialog, command line), is scanned by `disk-treemap-server` in the distro: the app
  installs it there if this build isn't (`~/.local/share/disk-treemap/server/<version>-<hash>`,
  piped in through `wsl.exe`), starts it with `wsl.exe --exec … connect` (which reaches the distro's resident server, or
  starts it; it exits after 5 idle minutes), keeps one connection per distro,
  and rebuilds the stream with `dtm_proto::Mirror`. The tree's root is the folder's
  `\\wsl.localhost` path, so every path the app derives (Show in folder, Copy path) is one
  Windows can open. Connecting runs on a thread; the status bar shows each step, and the shown
  scan stays until the new one starts. The server binaries ship next to the app in
  `wsl\<arch>\` (`task wsl-server` builds one for development). See
  [design/wsl-server.md](design/wsl-server.md).

## Explorer preview handler (`dtm-preview`)

This is an in-process COM server (a `cdylib`) built with the `windows` / `windows-core` crates.
Explorer loads it into `prevhost.exe`, a separate host process, so a crash in the handler can't
take Explorer down.

| Interface             | Purpose                                                         |
|-----------------------|-----------------------------------------------------------------|
| `IClassFactory`       | creates the handler                                             |
| `IInitializeWithItem` | receives the selected folder as an `IShellItem`, which gives its path. Folders have no stream, so `IInitializeWithStream` is not used. |
| `IInitializeWithFile` | fallback that receives the path directly                        |
| `IPreviewHandler`     | `SetWindow`, `SetRect`, `DoPreview`, `Unload`, `SetFocus`, …    |
| `IOleWindow`          | `GetWindow`                                                     |
| `IObjectWithSite`     | gives access to the frame                                       |

**Flow**: `DoPreview` creates a child window and starts a scan with `dtm-core`, using
`threads = 4` by default (set in the same settings file). It returns at once. A timer about
every 150 ms checks progress and invalidates the window. `WM_PAINT` draws with **Direct2D and
DirectWrite**:

* the header: folder name and total size
* the treemap: `dtm-layout`, two levels deep
* counts, and the four largest items
* an "Open in Disk Treemap" link

The scan stops after a time limit (8 s by default). A partial result is labelled *partial*.
`Unload` cancels the scan.

**Registration** is per user under `HKCU`, so no admin rights are needed:

```
HKCU\Software\Classes\CLSID\{CLSID}\InprocServer32 = <path>\dtm_preview.dll  (ThreadingModel=Apartment)
HKCU\Software\Classes\CLSID\{CLSID}  AppID = {6d2b5079-2f0b-48dd-ab7f-97cec514d30b}   (prevhost, 64-bit)
HKCU\Software\Classes\Directory\shellex\{8895b1c6-b41f-4c1c-a562-0d564250836f} = {CLSID}
HKCU\Software\Microsoft\Windows\CurrentVersion\PreviewHandlers  {CLSID} = "Disk Treemap Preview"
```

`{8895b1c6-…}` is the shell's well-known key for preview handlers. Whether Explorer looks up a
preview handler for `Directory` (folder) items is the project's main risk, so phase 4 of the
plan tests it before the handler is finished. If folder previews aren't supported, the fallback
is a `Directory\shell\DiskTreemap` context-menu verb ("Show treemap") that opens the app in a
compact window that looks like the preview.

## Key decisions

| Decision | Choice | Why |
|---|---|---|
| Language | Rust (stable, MSVC) | requirement |
| Threading | rayon pool with a user-set size, scoped tasks | work stealing suits trees of very different depths; the size is set exactly from the UI |
| Live tree | atomics with sizes added up to parents as each folder finishes | the UI can draw a correct partial treemap at any time, with no final pass |
| App UI | egui / eframe | pure Rust, single exe, fast custom painting, follows system light or dark mode |
| Preview UI | Direct2D / DirectWrite through the `windows` crate | it runs inside a window Explorer owns, in `prevhost.exe`, where a full GUI framework isn't practical |
| Layout | squarified | rectangles close to square are easiest to read and click |
