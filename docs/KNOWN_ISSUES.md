# Known issues

Problems we know about and plan to fix. Add new ones at the top.

- **Windows: files compressed with CompactOS or `compact /exe` count at full length.** That
  compression (WOF) doesn't mark files as compressed, so the scan doesn't know to ask for
  their size on disk; on a CompactOS install that can be several GB.
- **Windows: files with several hard links count once per link.** A file reachable by two
  names (common in `C:\Windows\WinSxS`, and from some package managers) is counted under
  each, so a full C: scan can read 15–20 GB above Explorer's used space. Counting each file
  once needs its file ID, which costs a handle open per file and would slow the scan; not done
  yet. Folders the scan can't read, the page and hibernation files, shadow copies and NTFS
  metadata pull the other way, so totals won't match Explorer exactly.

## Closed

- **Linux/WSL: Mesa EGL warnings at startup, and WSLg ending the app.** Recorded with 1.0.1.
  The WSLg connection reset was fixed in 1.1.1 (X11 under WSL). The rest closed when the Linux
  app was dropped in 2.0; WSL distros are scanned from the Windows app instead (see
  [design/wsl-server.md](design/wsl-server.md)).
