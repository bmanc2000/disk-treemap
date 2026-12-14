# Known issues

Problems we know about and plan to fix. Add new ones at the top.

_None open._

## Closed

- **Linux/WSL: Mesa EGL warnings at startup, and WSLg ending the app.** Recorded with 1.0.1.
  The WSLg connection reset was fixed in 1.1.1 (X11 under WSL). The rest closed when the Linux
  app was dropped in 2.0; WSL distros are scanned from the Windows app instead (see
  [design/wsl-server.md](design/wsl-server.md)).
