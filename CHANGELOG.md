# Changelog

What changed in each release of Disk Treemap. Add to **Unreleased** as changes land;
`scripts\release.ps1` turns it into the next version's section. See
[docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

### Added
- The installer and the portable zip carry `THIRD_PARTY_NOTICES.html`, the licenses of the software
  that is compiled into the app and the WSL server.

## [2.0.1] - 2026-12-20

### Fixed
- Files that aren't all on disk now count the space they take, so a drive's total lines up
  with Explorer's "Used space". OneDrive online-only files used to count at their full size,
  though they take no space until downloaded, which could make a drive look more than twice as
  full; sparse and NTFS-compressed files were overcounted the same way. Other files cost
  nothing extra to scan, and the scan never downloads a cloud file.

## [2.0.0] - 2026-12-13

Work toward 2.0: scanning WSL distros from the Windows app, through a server in the distro
([design](docs/design/wsl-server.md)).

### Added
- `dtm-core`: a scan observer (`ScanOptions::observer`) that hears about each folder as it's
  read, public calls to build a tree from another source, and a Linux mount list
  (`dtm_core::mounts`).
- `disk-treemap-server` (`dtm-server`), which scans a WSL distro for the Windows app over
  stdin/stdout, and its protocol (`dtm-proto`): one message per folder as the scan reads it,
  rescans of a folder, and the distro's disks. It refuses Windows drives such as `/mnt/c`.
- **Scan WSL distros from the app.** The drive picker lists your WSL distros; picking one scans
  it inside the distro, through `disk-treemap-server`, which the app installs there the first
  time. Opening a `\\wsl.localhost\…` or `\\wsl$\…` folder (folder dialog, command line)
  scans it the same way. Rescan this folder, Show in folder and Copy path work as for local
  folders. The status bar shows the distro starting and the server being installed.
- The WSL server stays running for 5 minutes after the app closes, shared by any number of
  app windows, so scanning the distro again soon after needs no new server. Then it exits and
  lets the distro stop.
- WSL locations read as `u24: /home/me` in the title, the breadcrumb and the folder tree, and
  WSL items have **Copy Linux path** on their right-click menu.
- If a distro shuts down while its scan is shown, the status bar says so and offers **Scan
  again**, which reconnects.

- The installer and the portable zip carry the WSL server (x86_64; built statically, so it runs
  on any x86_64 distro).

### Removed
- The Linux version of the app: no more `.deb`, Linux install scripts or Linux app builds in CI.
  WSL distros will be scanned from the Windows app instead. 1.1.1 was the last Linux release.

## [1.1.1] - 2026-12-13

### Fixed
- Under WSL, the app could quit with `Connection reset by peer` or `Broken pipe` errors,
  especially while resizing its window. It now opens its windows through X11 (XWayland) under
  WSL, which WSLg handles reliably and gives a title bar that stays attached to the window. Set
  `DISK_TREEMAP_DISPLAY=wayland` to use Wayland anyway, or `=x11` to use X11 elsewhere.

## [1.1.0] - 2026-12-13

### Added
- **Rescan this folder**, on a folder's right-click menu in the Explorer and the treemap. It reads
  just that folder again and updates its size and its parents' totals, without rescanning
  everything: handy for watching a folder's size.
- Drag a dock panel by its title bar to float it, and drag it back to dock it, like VS Code. The
  place it will dock lights up as the pointer nears the panel's side of the main window.
- Where a floating panel is over the main window, its background is the treemap behind it,
  frosted, and it follows the panel as it moves (Windows).

### Changed
- On Windows, floating panels' windows have no title bar of their own: the panel's title bar
  moves the window, and its close button hides the panel. They resize from their edges and keep
  rounded corners and a shadow.

## [1.0.1] - 2026-12-13

### Added
- An Ubuntu/Debian package, `disk-treemap_<version>_amd64.deb`, for Ubuntu 24.04 and newer,
  including WSL2. Install it with `sudo apt install ./disk-treemap_<version>_amd64.deb`. It adds
  a menu entry with the icon, which WSLg puts in the Windows Start menu. `task deb` builds it.

### Changed
- The Windows installer always installs for the current user, in
  `%LOCALAPPDATA%\Programs\DiskTreemap`, so it never needs admin rights. The experimental
  Explorer preview handler, which only works from Program Files, is no longer in the installer.
- `scripts\install.ps1` installs to `%LOCALAPPDATA%\DiskTreemap\bin` by default.

## [1.0.0] - 2026-12-13

### Added
- Linux build, for Ubuntu 24.04 and 26.04 including WSL2 (WSLg).
  - `scripts/setup-ubuntu.sh` installs what it needs.
  - The drive picker lists mounted filesystems.
  - A scan stays on one filesystem, like `du -x`.
  - "Show in File Explorer" opens Windows' File Explorer under WSL.
- `Taskfile.yml` for the common steps: build, run, check, clean, install and release.
- CI builds and tests on Ubuntu too.
- A Windows installer, `disk-treemap-<version>-setup.exe`.
  - It installs for the current user without admin rights, or for all users, and needs no
    PowerShell.
  - It adds Start-menu and Apps & features entries, and optionally "Open in Disk Treemap" on the
    right-click menu.
  - Releases are code-signed once signing is configured; see docs/RELEASING.md.
- A new app icon on every window, the exe, the installer and the Linux desktop entry.

### Changed
- Panels work like dock windows.
  - The Explorer and Details panels dock beside the treemap instead of floating over it.
  - The float button in a panel's title bar (or a double-click on the title) moves the panel into a
    window of its own. That window stays above the main one, and its button docks the panel again.
  - The command bar and status are a regular toolbar and status bar.
  - The drag-to-move overlays, the dock-to-edges toggle (Ctrl+D) and the panel opacity setting
    are gone. The blur setting now applies to the treemap's tooltip.

## [0.2.0] - 2026-12-12

### Added
- Atlas layout: the treemap fills the window, with the Explorer, details panel, command bar and
  status floating over it on frosted, blurred glass. Ctrl+B, Ctrl+I and Ctrl+\ show and hide
  them.
- Dark mode, with light, dark or follow-Windows themes.
- Settings for the panels' opacity and the blur behind them.
- Tile colour schemes: Vivid (the new default), Classic, Deep and Colour-blind safe.
- Panels can be dragged anywhere over the treemap; View › Reset panel positions puts them back.
- Panels can move out of the main window into windows of their own: drag one past the window's
  edge, or click its pop-out button. Close that window to dock it again.
- Dock panels to the edges (Ctrl+D): the panels sit beside the treemap instead of over it.
- See-through window (Ctrl+T): the desktop shows through; Settings › Window opacity sets how much.
- The app's version is shown in Settings.

### Changed
- The app draws with Direct3D 12 (through DirectComposition), which the see-through window
  needs. Set `WGPU_BACKEND=vulkan` to use Vulkan instead.

## [0.1.0] - 2026-12-12

First release: a multi-threaded scanner, a live folder tree and squarified treemap, Settings for
threads and theme, and install scripts for the app and the (paused) Explorer preview handler.

[Unreleased]: https://github.com/bmanc2000/disk-treemap/compare/v2.0.1...HEAD
[2.0.1]: https://github.com/bmanc2000/disk-treemap/compare/v2.0.0...v2.0.1
[2.0.0]: https://github.com/bmanc2000/disk-treemap/compare/v1.1.1...v2.0.0
[1.1.1]: https://github.com/bmanc2000/disk-treemap/compare/v1.1.0...v1.1.1
[1.1.0]: https://github.com/bmanc2000/disk-treemap/compare/v1.0.1...v1.1.0
[1.0.1]: https://github.com/bmanc2000/disk-treemap/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/bmanc2000/disk-treemap/compare/v0.2.0...v1.0.0
[0.2.0]: https://github.com/bmanc2000/disk-treemap/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/bmanc2000/disk-treemap/releases/tag/v0.1.0
