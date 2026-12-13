# Disk Treemap

A fast Windows disk-usage viewer. It scans a folder or drive on many threads and shows the
result as a folder tree and a nested, squarified treemap that updates live while the scan runs.

An Explorer preview handler for folders (`dtm-preview`) is in progress and paused; see
[docs/PLAN.md](docs/PLAN.md).

## Download

Get `disk-treemap-<version>-windows-x64.zip` from the
[Releases](../../releases) page, unzip it and run `target\release\disk-treemap.exe`. What changed
in each release is in [CHANGELOG.md](CHANGELOG.md); how to cut one is in
[docs/RELEASING.md](docs/RELEASING.md).

## Usage

```
disk-treemap.exe [PATH] [--threads N]
```

- Click a tile to select it, double-click to zoom in, use the breadcrumb or **Up** to go back.
- The treemap fills the window; the Explorer (folder tree), details panel, command bar and status
  sit on top of it. **Ctrl+B** shows or hides the Explorer, **Ctrl+I** the details panel, and
  **Ctrl+\** all panels (also in the **View** menu and on the command bar).
- Drag a panel by its background (or the dotted grip) to move it; **View › Reset panel positions**
  puts them back. Positions are saved.
- Drag a panel past the edge of the window, or click its pop-out button, to give it a window of
  its own that you can place anywhere (on another monitor, say). Close that window to dock the
  panel again; **View › Reset panel positions** docks all of them.
- **Ctrl+D** (or the dock button on the command bar) docks the panels along the window's edges
  instead, beside the treemap rather than over it: the command bar at the top, the Explorer on
  the left, details on the right and the status at the bottom. Drag the Explorer's edge to resize it.
- **Ctrl+T** (or the see-through button) lets the desktop show through the window; set how much
  in **Settings › Window opacity**. The app draws with Direct3D 12 for this (set
  `WGPU_BACKEND=vulkan` to use Vulkan instead, without see-through).
- The theme (light, dark or follow Windows), the tile colours (Vivid, Classic, Deep or
  Colour-blind safe), the panels' opacity and the blur behind them are in
  **Settings** (Ctrl+,). Blur needs the GPU renderer; Settings shows which graphics adapter is used.
- The thread count (1 to 4 × logical cores) and the theme are in **Settings** and are saved.
- "N unreadable" in the status pill lists the folders that could not be read.

## Build

Requires Rust (stable). The common steps are in `Taskfile.yml` for
[Task](https://taskfile.dev) (`winget install Task.Task` on Windows):

```powershell
task --list          # all of them
task build:release   # or: cargo build --release
task run -- C:\Users # run the app (debug build) on a folder
task check           # format check, clippy and tests, as CI runs them
task clean           # delete target/ to reclaim space (it grows to several GB)
```

Binaries land in `target\release`: `disk-treemap.exe` (the app) and `dtm_preview.dll`
(the preview handler).

## Linux and WSL2

The app also builds and runs on Ubuntu 24.04 and 26.04, including under WSL2 (WSLg shows its
window on the Windows desktop). From a checkout, in the Ubuntu shell:

```bash
bash scripts/setup-ubuntu.sh   # system packages, Rust and Task; run once
. ~/.cargo/env
task build:release
task run:release -- /home      # or any folder
task install                   # ~/.local/bin/disk-treemap, plus a Start-menu entry under WSLg
```

A checkout on a Windows drive (`/mnt/c/...`) builds into `~/.cache/disk-treemap/target`,
because building over `/mnt` is slow and would share `target/` with Windows.

Differences from Windows:
- The drive picker lists mounted filesystems (`/`, `/mnt/c`, ...).
- A scan stays on the filesystem it started on, like `du -x`, so scanning `/` doesn't wander
  into `/proc`, `/sys` or the Windows drives.
- There is no see-through window and no Explorer preview handler.
- Settings live in `~/.config/DiskTreemap`.

## Install (optional)

`scripts\install.ps1` copies the binaries to `%ProgramFiles%\DiskTreemap` and registers the
"Open in Disk Treemap" context-menu entry and the preview handler. Run it from an elevated
PowerShell, from the repo root or the unzipped release folder:

```powershell
.\scripts\install.ps1            # release build
.\scripts\uninstall.ps1          # remove it again
```

## Layout

| Crate | Purpose |
|-------|---------|
| `crates/dtm-core` | Threaded scanner, live size model, file categories |
| `crates/dtm-layout` | Squarified and nested treemap layout, hit testing |
| `crates/disk-treemap` | The desktop app (eframe/egui) |
| `crates/dtm-preview` | Explorer preview handler DLL (work in progress) |

Design notes: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Progress: [docs/PLAN.md](docs/PLAN.md).

## License

MIT, see [LICENSE](LICENSE).
