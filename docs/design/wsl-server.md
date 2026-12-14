# Disk Treemap 2.0: scanning WSL distros from the Windows app

Status: **done**, released as 2.0.0. Target release: **2.0.0**.

The Windows app becomes the front end for WSL: it scans a distro's own filesystem through
`disk-treemap-server`, a small program running inside the distro, much as VS Code works with
its WSL server. The Linux GUI is dropped.

## Why

- **The Linux GUI under WSLg is poor.** On Wayland its window frame breaks (see
  [KNOWN_ISSUES.md](../KNOWN_ISSUES.md)); on X11 it renders badly. Both render on the CPU.
- **Scanning a distro from Windows is slow.** `\\wsl.localhost\<distro>` goes through WSL's
  9P file sharing. Inside the distro the same scan is two orders of magnitude faster (see
  [Phase 0](#phase-0-measurements)).

## Decisions

| Question | Decision |
|---|---|
| How the server starts | **On demand**: the app runs `wsl.exe -d <distro> --exec disk-treemap-server connect`, which reaches a resident server or starts one. The server stays up for a while after the app disconnects, keeping its last scan. A systemd user unit that starts it with the distro is optional. |
| Transport | `wsl.exe`'s stdin/stdout. No TCP port: no firewall prompts or tokens, works in NAT and mirrored networking, and only the Windows user who can run `wsl.exe` can connect. |
| What it scans | The distro's own filesystems. Never `/mnt/c` and the other Windows drives (`drvfs`/`9p` under `/mnt`): the Windows app scans those natively. Scans stay on one filesystem, as on Windows. |
| Linux GUI | **Dropped** in 2.0: no Linux GUI build, `.deb`, Linux install scripts or Linux GUI CI. |
| Scan as root | **Later**, with its own design. (`wsl.exe -u root` needs no password, so it's possible.) |

## Architecture

```
 Windows                                         WSL2 distro
┌───────────────────────────────┐              ┌──────────────────────────────────────┐
│ disk-treemap.exe (egui)       │              │  disk-treemap-server connect          │
│                               │  stdin/out   │   (bridge, lives as long as the link) │
│  Drive picker ── WSL section  │◄────────────►│          │ Unix socket                 │
│  Remote scan client:          │  wsl.exe     │          ▼                             │
│   · finds distros (registry)  │  --exec      │  disk-treemap-server serve (resident)  │
│   · installs the server       │              │   · dtm-core Scanner (native ext4)     │
│   · mirrors the DirNode tree ─┼─► same UI    │   · keeps the last scan(s)             │
│                               │              │   · lists mounts, streams the tree     │
└───────────────────────────────┘              └──────────────────────────────────────┘
        shared crate: dtm-proto (messages, framing, protocol version)
```

**The client mirrors the tree.** It turns the server's stream back into an ordinary
`Arc<DirNode>` tree, using the same `DirNode` calls the scanner uses. The treemap, Explorer,
Details, breakdown, rescan and live progress work unchanged. Only actions that touch the file
system know the tree is remote: "Show in folder" opens `\\wsl.localhost\<distro>\<path>`, copied
paths are Linux paths (with a "Copy Windows path" option), and remote paths are shown with `/`.

### Crates

| Crate | Role |
|---|---|
| `dtm-core` | Scanner and model. Adds a scan observer (the server streams from it), public calls to build a tree from another source (the client), and `mounts` (Linux mount list). |
| `dtm-proto` (new) | Messages, length-prefixed binary frames (serde + `postcard`), `PROTOCOL_VERSION`. |
| `dtm-server` (new) | Linux binary `disk-treemap-server`: `serve`, `connect` (the bridge) and `--stdio` (no daemon). A static musl build for x86_64 (no ARM64, by choice). |
| `disk-treemap` | Adds the WSL client: distro discovery, server install, connection, the mirrored tree. |

### Protocol (version 1, `dtm-proto`)

- **Framing.** The server first writes an 8-byte magic (`\0DTMSRV\x01`); the client skips
  anything before it, so stray output can't be taken for protocol. Then each message is a
  little-endian `u32` length and a `postcard` (serde) body, both ways.
- **Handshake.** The server sends `Hello(ServerInfo{proto, version, distro, user, uid, arch})` at
  once; the client sends `Hello{proto, client_version}`. On a protocol mismatch the server
  answers `Error` and exits.
- **Requests.** `ListMounts` → `Mounts` (Windows drives left out). `Scan{scan, path, threads}`
  (the client picks `scan`, an id). `Rescan{scan, dir}`. `Cancel{scan}`. `Close{scan}` (forget a
  scan's tree).
- **A scan's events.** `Started{scan, dir, path}` (for a rescan, `dir` is the folder, and the
  client drops its contents as the server has), then one `Listed{scan, dir, files, subdirs,
  first_child}` per folder, `Failed{scan, dir, error}` for unreadable folders and `Progress`
  about ten times a second, then `Done{scan, dir, progress, cancelled}`. A failed request gets
  `Error{scan, message}`.
- **Folder ids.** The root is 0. A `Listed` folder's subfolders get the ids `first_child`,
  `first_child + 1`, ... in the order listed, so ids never need sending per folder, yet a
  client that falls out of step notices (`Mirror` checks `first_child`).
- **On the server**, the scanner's observer hands each folder to a streamer thread, which
  numbers it and queues the event; one writer thread writes events, flushing whenever none
  are waiting, so a busy scan goes out in large writes.
- **On the client**, `dtm_proto::Mirror` applies the events to a `DirNode` tree with the
  scanner's own calls, and maps nodes back to ids for rescans.
- **Windows drives are refused.** `Scan` resolves links, then refuses a path on a Windows
  drive (`/mnt/c/...`), even through a symlink.

### Installing the server in a distro

The Windows installer carries the x86_64 server binary (`wsl\\x86_64\\`). On first
connection the app runs a short `/bin/sh` check through `wsl.exe --exec` (which skips the
user's shell startup files). If `~/.local/share/disk-treemap/server/<version>/disk-treemap-server`
is missing, the app pipes the binary in through `wsl.exe`'s stdin, which works even where the
Windows drives aren't mounted. Each version has its own folder, so a version mismatch just
installs the matching one; old versions are cleaned up.

### Windows-side UX

- The drive picker gets a **WSL** section: each distro (from `HKCU\…\Lxss` in the registry),
  ● running or ○ stopped, then its mounts. Picking a stopped distro starts it.
- Any `\\wsl.localhost\<distro>\…` or `\\wsl$\…` path (command line, folder picker, the
  "Open with" context menu) is scanned through that distro's server.
- The breadcrumb reads `Ubuntu-24.04 › /home/…`; the status bar shows the connection state
  (Starting distro…, Installing server…, Connected, Disconnected · Retry).

## Phases

| # | Phase | Status |
|---|---|---|
| 0 | Measurements (throwaway code) | ✅ |
| 1 | `dtm-core`: scan observer, tree building, mounts. Drop the Linux GUI build and packaging. | ✅ |
| 2 | `dtm-proto` and `dtm-server` (`--stdio`), with an end-to-end test | ✅ |
| 3 | Windows client: distros, server install, mirrored tree, drive picker. **First usable build.** | ✅ |
| 4 | Resident server: `serve`, `connect`, idle timeout (cached scans and the systemd unit left out: see below) | ✅ |
| 5 | Remote actions and polish: rescan, Show in folder, paths, `\\wsl.localhost` routing, reconnect | ✅ |
| 6 | Packaging and release 2.0.0 | ✅ |

## Phase 0: measurements

Measured 2026-12-14 on WSL 2.7.14 (WSLg 1.0.73), Ubuntu 24.04, Windows 11.

| What | Result |
|---|---|
| Start `wsl.exe --exec true`, distro stopped | 3.3 s (the distro boots) |
| Same, distro running | about 65 ms |
| `wsl.exe` stdout | binary-clean (all 256 byte values arrive unchanged, nothing else on stdout or stderr with `--exec`) |
| `wsl.exe` stdout throughput | about 700 MB/s; first byte after about 50 ms |
| Scan `~` (320k files, 48k folders, 20 GB) inside WSL | **0.04 s** (warm cache) |
| Same folder from Windows through `\\wsl.localhost` | **5.2 s**, about 130× slower |
| Scan `/usr` (51k files) inside WSL / through `\\wsl.localhost` | 0.01–0.04 s / 0.7 s |
| Detached process after `wsl.exe` exits | keeps running, and keeps the distro running (still up after 6 minutes, with systemd enabled) |
| Distro with nothing running in it | stops within 15 s of the last `wsl.exe` session ending |

What this means for the design:

- **The resident server works**, but it also keeps the distro, and its memory, up while it runs.
  So the server's idle timeout is what lets the distro stop: keep it short (a few minutes), and
  exit at once when the distro has no other users would be better still (later).
- **`connect` must not exit before the server has detached.** In the first try, a shell that
  started a detached process and exited at once lost it: WSL ended the session before `setsid`
  had finished. `connect` waits until the server's socket answers.
- **Scans are so fast natively** that the cached scan matters less than expected: a warm scan
  of 320k files takes 0.04 s. Caching still saves the cold first scan and keeps a rescan's
  state, so it stays in Phase 4, but it's not on the critical path.

The `/usr` counts differ slightly because the native scan stays on one filesystem, while the
Windows scan also walked into the drivers WSL mounts at `/usr/lib/wsl`.

## Phase 2: results

`cargo run -p dtm-server --example probe -- <path> wsl.exe -d <distro> --exec <server> --stdio`
runs the server from Windows and scans through it, as the app will. On u24 (server built with
`task server` in the distro):

| Scan from Windows through the server | Result | Time (server's own) |
|---|---|---|
| `/home/basu`, cold cache | 316k files, 46.5k folders, 18.5 GB | 585 ms (384 ms) |
| `/`, warm | 374k files, 53k folders, 47.8 GB | 212 ms (53 ms) |
| `/mnt/c/Users` | refused: on a Windows drive | |

Connecting took 40-60 ms each time. One frame per folder is cheap enough: 53k frames for `/`.

## Phase 3: the Windows client

- **`Scan`** (`scan.rs`) is a local `ScanHandle` or a `wsl::RemoteScan`, with the calls the app
  makes: root, progress, errors, cancel, rescan. Both give a `DirNode` tree.
- **Routing.** `start_scan` sends any `\\wsl.localhost\<distro>\…` or `\\wsl$\…` path to
  the distro. The tree's root is that UNC path, so Show in folder, Copy path, the title and
  "Scan … again" all work unchanged.
- **Connecting** (`wsl/client.rs`, on a thread, steps shown in the status bar): probe the distro
  (`uname -m`, installed builds); install the server for its architecture if this build's key
  (`<version>-<FNV hash of the binary>`) isn't there, piping it through `wsl.exe` and removing
  other builds; start it with `wsl.exe --exec /bin/sh -c 'exec …/disk-treemap-server --stdio'`;
  handshake. One connection per distro; a reader thread applies events to each scan's `Mirror`.
  If the server goes away, running scans end with "Lost the connection", and the next scan
  reconnects. Closing the app ends the server (its stdin closes).
- **Server binaries** ship next to the app in `wsl\<arch>\disk-treemap-server`
  (`DISK_TREEMAP_WSL_DIR` overrides). `task wsl-server` builds a static musl one in the default
  distro for development; Phase 6 builds them in CI.
- **Drive picker**: a WSL section lists the distros (`wsl.exe -l -v`, refreshed in the
  background, Docker Desktop's left out), with free space once connected. Picking one scans `/`.
- **Tested**: an opt-in test drives the real client against a distro
  (`$env:DTM_TEST_DISTRO='u24'; cargo test -p disk-treemap -- --ignored`): it installs the
  server, scans a folder, rescans a changed subfolder and checks `/mnt/c` is refused. Started
  from the command line on `\\wsl.localhost\u24\home\basu`, the app installed the server,
  scanned, and the server ended when the app closed. Not yet tried: the UI by eye (the screen was
  locked), and a connection lost mid-scan (`wsl --shutdown`).

## Phase 4: the resident server

- **`disk-treemap-server connect`** is what the app runs now. It reaches this build's resident
  server through a Unix socket next to the binary (`server.sock`, mode 0600, so only its owner
  can connect), or starts one (`serve`, in its own session with `setsid`) and waits until it
  answers with the magic. Then it relays stdin/stdout, passing each chunk on at once. Because it
  waits for the server's answer, it never exits before the server has detached (the Phase 0
  race). If no server can be reached, it serves the app itself, as `--stdio` does.
- **`serve`** handles any number of clients, each with its own session, and exits once it has had
  no clients for 5 minutes (`DISK_TREEMAP_SERVER_IDLE`, in seconds), removing its socket. It
  keeps the distro running only that long after the app closes.
- **Each build has its own socket**, in its own install folder, so an app never reaches a server
  of another build. Installing a new build removes the old folder; a server of the old build
  still running just idles out.
- **Tested**: a Linux test starts two `connect` clients, which share one server and both scan;
  the server stays while one is connected, exits after its idle time once both have gone, and the
  next client starts a new one. From Windows, the app's WSL test now goes through `connect`: the
  first run (installing the new build, starting the server) took 4.2 s in all, the second 1.0 s.
  Watched from Windows afterwards, u24 stayed up while the server idled (still running 300 s
  after the last client) and had stopped by 320 s: the server left at 5 minutes and WSL stopped
  the distro shortly after.

**Left out, on purpose:**

- **Cached scans.** Warm scans in the distro take 0.05-0.4 s (Phase 0 and 2), so a cache would
  save little and show stale sizes. The page cache, which is what makes a second scan fast,
  lasts as long as the distro runs anyway.
- **A systemd unit that starts the server with the distro.** A server with no idle timeout keeps
  the WSL VM, and its memory, up until `wsl --shutdown` (Phase 0: a running process keeps the
  distro up). Starting on demand costs about 65 ms when the distro is running, and the distro has
  to be started by something anyway. Easy to add later if it's wanted.

## Phase 5: polish

- **Readable WSL locations.** The window title, the breadcrumb's first part, the folder tree's
  root and "Scan … again" show `u24: /home/me` rather than `\\wsl.localhost\u24\home\me`
  (`wsl::display`). Paths the app acts on stay the UNC ones.
- **Copy Linux path** joins Copy path on a WSL item's right-click menu.
- **Disconnects.** When the server goes away (the distro shut down, say), the scan reports
  "Disconnected from <distro>", with a **Scan again** button in the status bar; a folder rescan
  is refused with "scan the whole folder again", since the server's copy of the tree is gone.
  The next scan reconnects, starting the distro and the server.
- Rescan this folder (Phase 3) and `\\wsl.localhost` routing (Phase 3) were already in.
- **Tested**: the opt-in WSL test now also stops the server after a scan and checks the
  disconnect is reported, the rescan refused, and a new scan reconnects. Not yet checked by eye
  (the screen was locked): the labels, the menus, and Show in folder on a `\\wsl.localhost`
  path.

## Phase 6: packaging and release

- **x86_64 only.** ARM64 distros aren't supported (the user's choice); the app says so if it
  meets one ("no server for aarch64 distros").
- **CI**: the `linux` job also builds the static (musl) server and hands it to the Windows job,
  which puts it in the installer, so every pull request builds a complete installer.
- **Release**: a `server` job on Ubuntu tests and builds it; the Windows job puts it in the
  installer and the zip as `wsl\\x86_64\\disk-treemap-server`. It's not a separate asset.
- **Locally**: `task wsl-server` before `task installer`; `build-installer.ps1` stops with that
  hint if the server is missing. `install.ps1` copies it too.
- Uninstalling the app leaves the server installed in distros
  (`~/.local/share/disk-treemap/server`); deleting that folder removes it.
