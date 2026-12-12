# Disk Treemap

A fast Windows disk-usage viewer. It scans a folder or drive on many threads and shows the
result as a folder tree and a nested, squarified treemap that updates live while the scan runs.

An Explorer preview handler for folders (`dtm-preview`) is in progress and paused; see
[docs/PLAN.md](docs/PLAN.md).

## Download

Get `disk-treemap-<version>-windows-x64.zip` from the
[Releases](../../releases) page, unzip it and run `target\release\disk-treemap.exe`.

## Usage

```
disk-treemap.exe [PATH] [--threads N]
```

- Click a tile to select it, double-click to zoom in, use the breadcrumb or **Up** to go back.
- The thread count (1 to 4 × logical cores) and the theme are in **Settings** and are saved.
- "N unreadable" in the status bar lists the folders that could not be read.

## Build

Requires Rust (stable) on Windows.

```powershell
cargo build --release
cargo test --workspace
```

Binaries land in `target\release`: `disk-treemap.exe` (the app) and `dtm_preview.dll`
(the preview handler).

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
