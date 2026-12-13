# Disk Treemap

A fast Windows disk-usage viewer. It scans a folder or drive on many threads and shows the
result as a folder tree and a nested, squarified treemap that updates live while the scan runs.

An Explorer preview handler for folders (`dtm-preview`) is in progress and paused; see
[docs/PLAN.md](docs/PLAN.md).

## Download

**Windows:** get `disk-treemap-<version>-setup.exe` from the [Releases](../../releases) page and
run it. It installs for you, in `%LOCALAPPDATA%\Programs\DiskTreemap`, without admin rights. It
adds a Start-menu entry and, optionally, "Open in Disk Treemap" on folders' and drives'
right-click menus. Remove it from
**Settings › Apps**. Until releases are code-signed, Windows may say "Windows protected your
PC": choose **More info › Run anyway**. A portable zip is there too.

**Ubuntu 24.04 or newer, including WSL2:** get `disk-treemap_<version>_amd64.deb` from the same
page and install it with `sudo apt install ./disk-treemap_<version>_amd64.deb`. apt brings in the
libraries it needs. Then run `disk-treemap`, or pick it from the menu; under WSLg it is in the
Windows Start menu. Remove it with `sudo apt remove disk-treemap`. What changed
in each release is in [CHANGELOG.md](CHANGELOG.md); how to cut one is in
[docs/RELEASING.md](docs/RELEASING.md).

## Usage

```
disk-treemap.exe [PATH] [--threads N]
```

- Click a tile to select it, double-click to zoom in, use the breadcrumb or **Up** to go back.
- Right-click a folder (in the Explorer or the treemap) and choose **Rescan this folder** to read
  just that folder again and bring its size, and its parents' totals, up to date: handy for
  watching a folder grow. **F5** rescans everything.
- The Explorer (folder tree) is docked on the left of the treemap and the details panel on the
  right; drag the Explorer's edge to resize it. **Ctrl+B** shows or hides the Explorer,
  **Ctrl+I** the details panel and **Ctrl+\\** both, from the **View** menu or the toolbar too.
- Drag a panel by its title bar to float it in a window of its own, which you can put anywhere,
  on another monitor say. Drag it back near its side of the main window: the place it will dock
  lights up, and letting go docks it. The title bar's float/dock button (or a double-click on the
  title) does the same, and its close button hides the panel. **View › Dock all panels** docks them
  all. Where a floating panel is over the main window, its background is the treemap behind it,
  frosted. (On Linux, a floating panel moves with its window's title bar, has no frosting and docks
  with its button.)
- On Windows, **Ctrl+T** (or the see-through button) lets the desktop show through the window; set how much
  in **Settings › Window opacity**. The app draws with Direct3D 12 for this (set
  `WGPU_BACKEND=vulkan` to use Vulkan instead, without see-through).
- The theme (light, dark or follow Windows), the tile colours (Vivid, Classic, Deep or
  Colour-blind safe) and the blur behind the treemap's tooltip are in
  **Settings** (Ctrl+,). Blur needs the GPU renderer; Settings shows which graphics adapter is used.
- The thread count (1 to 4 × logical cores) and the theme are in **Settings** and are saved.
- "N unreadable" in the status bar lists the folders that could not be read.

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
window on the Windows desktop). To install a release, use the `.deb` (see [Download](#download)).
To build it, from a checkout, in the Ubuntu shell:

```bash
bash scripts/setup-ubuntu.sh   # system packages, Rust and Task; run once
. ~/.cargo/env
task build:release
task run:release -- /home      # or any folder
task install                   # ~/.local/bin/disk-treemap, plus a Start-menu entry under WSLg
task deb                       # or build the .deb (target/debian)
```

A checkout on a Windows drive (`/mnt/c/...`) builds into `~/.cache/disk-treemap/target`,
because building over `/mnt` is slow and would share `target/` with Windows.

Differences from Windows:
- The drive picker lists mounted filesystems (`/`, `/mnt/c`, ...).
- A scan stays on the filesystem it started on, like `du -x`, so scanning `/` doesn't wander
  into `/proc`, `/sys` or the Windows drives.
- There is no see-through window and no Explorer preview handler.
- Settings live in `~/.config/DiskTreemap`.

## Install from a build

`task installer` builds the Windows installer into `target\installer` (it needs Inno Setup:
`winget install JRSoftware.InnoSetup`). For development there are also scripts.
`scripts\install.ps1` copies the binaries to `%ProgramFiles%\DiskTreemap` and registers the
"Open in Disk Treemap" context-menu entry and the preview handler. Run it from an elevated
PowerShell, from the repo root or the unzipped portable release:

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
