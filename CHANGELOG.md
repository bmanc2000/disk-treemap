# Changelog

What changed in each release of Disk Treemap. Add to **Unreleased** as changes land;
`scripts\release.ps1` turns it into the next version's section. See
[docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

### Added
- Linux build, for Ubuntu 24.04 and 26.04 including WSL2 (WSLg).
  - `scripts/setup-ubuntu.sh` installs what it needs.
  - The drive picker lists mounted filesystems.
  - A scan stays on one filesystem, like `du -x`.
  - "Show in File Explorer" opens Windows' File Explorer under WSL.
- `Taskfile.yml` for the common steps: build, run, check, clean, install and release.
- CI builds and tests on Ubuntu too.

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

[Unreleased]: https://github.com/bmanc2000/disk-treemap/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/bmanc2000/disk-treemap/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/bmanc2000/disk-treemap/releases/tag/v0.1.0
