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
PC": choose **More info › Run anyway**. A portable zip is there too. Both can scan your WSL
distros (x86_64): see [WSL distros](#wsl-distros).

What changed in each release is in [CHANGELOG.md](CHANGELOG.md); how to cut one is in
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
  frosted.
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

## WSL distros

Since 2.0, Disk Treemap scans WSL distros from Windows. It reads a distro's files inside the
distro, through a small server, at native speed: a home folder that takes 5 s through
`\\wsl.localhost` takes well under a second.

- Pick a distro under **WSL** in the drive picker, or open any `\\wsl.localhost\<distro>\…` folder
  (folder dialog, command line). Windows drives such as `/mnt/c` are scanned from Windows instead.
- The first time, the app installs the server in the distro, in
  `~/.local/share/disk-treemap/server`. It stays running for 5 minutes after the app closes, then
  exits so the distro can stop.
- WSL items have **Copy Linux path** on their right-click menu.
- Only x86_64 distros are supported.
- Uninstalling the app leaves the server in each distro; delete `~/.local/share/disk-treemap`
  there to remove it.
- In a development build, run `task wsl-server` first: it builds the server in your default
  distro and puts it next to the app.

How it works: [docs/design/wsl-server.md](docs/design/wsl-server.md). The Linux version of the
app, and its `.deb`, ended with 1.1.1.

## Install from a build

`task installer` builds the Windows installer into `target\installer` (it needs Inno Setup:
`winget install JRSoftware.InnoSetup`, and what [RELEASING](docs/RELEASING.md) lists). For development there are also scripts.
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
| `crates/dtm-proto` | The WSL protocol: messages, framing, rebuilding a streamed scan |
| `crates/dtm-server` | `disk-treemap-server`, which scans a WSL distro for the app |
| `crates/disk-treemap` | The desktop app (eframe/egui) |
| `crates/dtm-preview` | Explorer preview handler DLL (work in progress) |

Design notes: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Progress: [docs/PLAN.md](docs/PLAN.md).

## License

MIT, see [LICENSE](LICENSE).

Releases also contain third-party software under its own licenses: Rust crates, egui's fonts and, in
the WSL server, musl. The installer and the zip carry these licenses in `THIRD_PARTY_NOTICES.html`
([how it is made](docs/RELEASING.md#third-party-notices)).
