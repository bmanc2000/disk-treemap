# Disk Treemap — Build Plan

Status key: ✅ done · 🔄 in progress · ⏳ pending · ⚠️ blocked or changed · ⏸️ paused

Design: see [ARCHITECTURE.md](ARCHITECTURE.md).

**2.0 (in progress):** scanning WSL distros from the Windows app through a server in the
distro. Its plan, decisions and status are in [design/wsl-server.md](design/wsl-server.md).

## Status summary

| # | Phase | Status |
|---|-------|--------|
| 1 | Documents (plan and architecture) | ✅ |
| 2 | Workspace scaffold | ✅ |
| 3 | `dtm-core`: threaded scanner and model | ✅ |
| 4 | `dtm-layout`: squarified treemap | ✅ |
| 5 | Spike: does Explorer preview folders? | ⏸️ paused at your request (handler loads from Program Files but paints blank) |
| 6 | `disk-treemap` desktop app | ✅ (polish pass done) |
| 7 | `dtm-preview` full preview handler | ⏸️ paused |
| 8 | Registration scripts, README, release build | ⏳ |

## Phase details

### 1. Documents ✅
- [x] `docs/ARCHITECTURE.md`
- [x] `docs/PLAN.md` (this file, updated as work goes on)

### 2. Workspace scaffold ✅
- [x] Root `Cargo.toml` workspace, release profile
- [x] Crates: `dtm-core`, `dtm-layout`, `disk-treemap`, `dtm-preview`
- [x] `cargo build` passes

### 3. `dtm-core` ✅
- [x] `DirNode` / `FileEntry` live model, with sizes added to ancestors as each folder finishes
- [x] `Scanner::start(path, ScanOptions { threads })` with a rayon pool of the chosen size
- [x] Skip symlinks and junctions; record unreadable folders; cancellation
- [x] `ScanProgress` counters
- [x] File categories and size formatting
- [x] Tests: totals match a temp tree, cancellation, the thread count is respected, errors
- [x] Benchmark example: scan a real folder with 1, 4, 16 and 32 threads

### 4. `dtm-layout` ✅
- [x] `squarify(sizes, rect)`
- [x] `nested::layout`: folder frames with label strips, tiny items merged, `hit_test` (added; depends on `dtm-core`)
- [x] Tests: areas match the sizes, rectangles stay inside the bounds, nothing overlaps, zero sizes

### 5. Spike: folder preview 🔄
- [x] COM preview handler DLL (`dtm-preview`): IPreviewHandler, IPreviewHandlerVisuals, IInitializeWithItem/File, IObjectWithSite, IOleWindow; GDI renderer with header, treemap, largest items and link. COM activation verified directly (CoCreateInstance works).
- [x] Registered per user (`scripts/install.ps1`) for Directory, Drive and Folder, plus a `.dtmtest` control extension. `AssocQueryString` resolves the CLSID for all of them.
- [ ] ⚠️ Explorer has not called the handler yet, not even for the `.dtmtest` control file. `.txt` (PowerToys Monaco) previews fine. Ruled out: the ShowPreviewHandlers setting, shell-extension block or approval lists, `DisableLowILProcessIsolation` (removed, to match PowerToys), and AppContainer read access to the install folder (granted). Explorer restart: no change (ruled out caching).
- [x] Root cause found: out-of-process activation (`CoCreateInstance` with `CLSCTX_LOCAL_SERVER`, which is how Explorer reaches prevhost) fails with `REGDB_E_CLASSNOTREG` (0x80040154) for this CLSID, but succeeds for PowerToys' handler. The two registrations are identical except the DLL path: `%LOCALAPPDATA%` (user-writable) vs `Program Files`. Most likely Windows won't run a per-user surrogate DLL from a user-writable folder.
- [ ] Next: install to `%ProgramFiles%\DiskTreemap` (needs an elevated shell; `install.ps1` now defaults to it) and repeat the control-file and folder tests.
- [ ] Decision: preview handler, or the fallback context-menu verb

### 6. Desktop app ✅
- [x] eframe window, toolbar, status bar
- [x] Threads control (1 to 4 × cores, default = logical cores), saved in settings
- [x] Tree panel: expand one level at a time, sorted by size, % bars
- [x] Treemap: nested squarified layout, colour by category, hover, click, double-click zoom
- [x] Details cards, breadcrumb, Up
- [x] Live updates during a scan; cancel and restart when the thread count changes
- [x] Command line `[PATH] [--threads N]`; context menu (Open in Explorer, Copy path)
- [x] Polish pass: menu bar (File / View / Settings) with plain-text items and shortcuts; drive picker in the toolbar, File > Scan drive and the start screen (label, free space, usage bar)
- [x] "N unreadable" in the status bar opens a list: path and reason, grouped by reason, filter, Copy list, click to show in the tree, right-click for Explorer or Copy path. Unreadable folders are marked "(no access)" in the tree.
- [x] Settings window (threads with "Use default", theme: Follow Windows / Light / Dark)
- [x] Treemap density: names only on the top two levels below the focused folder; deeper folders have no label strip or padding; tile borders replaced by one-pixel separators a shade darker than the tile (visible between same-coloured tiles, near-invisible between different colours); labelled groups keep a hairline outline
- [ ] Later: keyboard navigation in the tree, app icon, delete/recycle from the context menu

### 7. Preview handler ⏳
- [ ] Background scan with a time limit and the thread count from settings
- [ ] Direct2D/DirectWrite rendering: header, treemap, counts, largest items
- [ ] "Open in Disk Treemap" link
- [ ] Clean `Unload` and resize handling

### 8. Packaging ⏳
- [ ] `scripts/register-preview.ps1` / `unregister-preview.ps1`
- [ ] README with build and install steps
- [ ] `cargo build --release` and a smoke test

## Log
- 2026-12-06: Plan and architecture written.
- 2026-12-06: Workspace scaffolded (eframe 0.38, windows 0.101, rayon 1.12). dtm-core: 9 tests pass, including a check that junctions are not followed.
- 2026-12-06: Benchmark on C:\Users\basud (645k files, 74k dirs): 1 thread 13.6 s (cold cache), 4 threads 1.33 s, 16/32/64 threads about 0.95 s (warm cache). Gains level off around 16 threads on this 32-core machine. The default stays at the logical core count.
- 2026-12-06: dtm-layout: squarify and nested layout, 7 tests pass.
- 2026-12-06: Phase 5 spike: handler built and registered; Explorer not invoking it yet (see phase 5). Moving on to phase 6 while the Explorer restart test is pending.
- 2026-12-06: Phase 6: app runs. Toolbar (Open, Rescan, Up, breadcrumb, Threads control saved to settings, preview settings menu), tree with expand, size and % bars, details cards, treemap with hover, click, double-click zoom and context menu, status bar with errors. Checked on C:\Users\basud: 656k files in 7.3 s with 32 threads. Layout now expands the largest folders first; merged tiny items are colored by their main file type. Left: keyboard navigation, live-update polish during scans, an app icon, and unit tests for the app.
- 2026-12-06: Explorer restarted, handler still not called. Out-of-process activation returns REGDB_E_CLASSNOTREG; PowerToys' identical registration works. Only difference is the DLL location (user-writable LocalAppData). install.ps1 now installs to Program Files (elevated).
- 2026-12-07: Preview work paused at the user's request. App polish: menu bar replaces the emoji toolbar and gear menu; drive picker (GetLogicalDrives, volume label, free space; network drives aren't queried so they can't stall the UI); clickable unreadable list; settings window with theme. Scanner now also records per-entry read errors (not just unreadable folders) and keeps up to 5,000 entries (was 1,000). Checked on C:\: 1,048,938 files in 3.3 s (warm cache), 588 unreadable, all "Access is denied".
- 2026-12-07: Treemap density pass. `NestedOptions.label_depth` (default 2): only folders at depth 1..=2 get a label strip and padding; the root has none, so the old bounds-growing trick is gone (app and preview). Padding default 0. Painter: no tile strokes, top/left hairline separators, outline only on labelled groups. New layout test: labels_only_the_top_levels (8 layout tests pass).
- 2026-12-14: 2.0 started: scanning WSL distros through `disk-treemap-server` (design/wsl-server.md). Phase 0 measured `wsl.exe` (65 ms warm start, 700 MB/s, binary-clean) and a native scan 130× faster than through `\\wsl.localhost`. Phase 1: `ScanObserver`, public tree building and `dtm-core::mounts`; a test mirrors a scan through an observer. The Linux GUI's build, `.deb` and scripts are dropped.
- 2026-12-14: 2.0 Phase 2: `dtm-proto` (messages, frames, `Mirror`) and `dtm-server` (`disk-treemap-server --stdio`). End-to-end tests start the real server, scan, rescan and check the rebuilt tree, on Windows and Linux. Through `wsl.exe` from Windows: `/` of u24 (374k files, 53k folders) in 212 ms warm, connecting in 40-60 ms; `/mnt/c` is refused. Mount list drops bind mounts of a device already listed (WSL's `/snap`).
- 2026-12-14: 2.0 Phase 3: the app scans WSL distros. `Scan` wraps local and remote scans; `wsl` lists distros, installs the server (keyed by version and binary hash), connects through `wsl.exe --exec` and mirrors the stream, with the tree rooted at the `\\wsl.localhost` path so existing actions work. Distros in the drive picker; connection steps in the status bar. `task wsl-server` builds a static (musl) server. An opt-in test (`DTM_TEST_DISTRO`) passes against u24: install, scan, rescan, `/mnt/c` refused.
- 2026-12-14: 2.0 Phase 4: resident server. `connect` relays to `serve` over a per-build Unix socket (0600), starting it if needed and waiting for its answer; `serve` serves many clients and exits after 5 idle minutes. Fixed a hang found by the new test: the relay wrote into line-buffered stdout. Cached scans and a systemd unit left out (see the design doc).
- 2026-12-14: 2.0 Phase 5: WSL locations shown as `u24: /home/me` (title, breadcrumb, tree root, Scan again); Copy Linux path; a lost server is reported ("Disconnected from …" with Scan again), folder rescans on it refused clearly, and the next scan reconnects. The WSL test covers the disconnect.
- 2026-12-14: 2.0 Phase 6: the WSL server (x86_64 only, by choice) is built in CI's linux job and the release's `server` job and shipped in the installer and zip as `wsl\\x86_64\\disk-treemap-server`. Release 2.0.0.
