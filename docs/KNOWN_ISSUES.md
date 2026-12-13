# Known issues

Problems we know about and plan to fix. Add new ones at the top.

## Linux/WSL: Mesa EGL warnings at startup; WSLg connection reset ends the app

_Recorded 2026-12-13, v1.0.1._

Running the Linux build (`disk-treemap_1.0.1_amd64.deb`) under WSL2 / WSLg (Ubuntu 24.04) has two problems.

**1. Mesa prints warnings at every start** (harmless, but noisy):
```
libEGL warning: failed to get driver name for fd -1
libEGL warning: MESA-LOADER: failed to retrieve device information
libEGL warning: failed to get driver name for fd -1
MESA: error: ZINK: failed to choose pdev
libEGL warning: egl: failed to create dri2 screen
```

**2. On one machine, the app exited with an error** (on the next run it worked):
```
Io error: Connection reset by peer (os error 104)   (4 times)
Error: WinitEventLoop(ExitFailure(1))
```

### What we know

- **Warnings:** at startup wgpu checks every graphics backend, OpenGL/EGL included. WSL has no `/dev/dri`, so Mesa's EGL probe fails noisily. With `WGPU_BACKEND=vulkan` the warnings go away and the app works.
- **No GPU acceleration in WSL:** under WSL on Ubuntu 24.04, both Vulkan and OpenGL are `llvmpipe`, which renders on the CPU. Ubuntu's Mesa doesn't ship Microsoft's D3D12 drivers. The app works, without GPU acceleration.
- **The exit:** the window's connection to WSLg's display server was reset, so winit's event loop stopped. Likely causes are WSLg restarting (sleep or resume, a Remote Desktop reconnect, `wsl --shutdown`) or an older WSL.

### Possible fixes

- **Warnings:** on Linux, use Vulkan only when a Vulkan driver is installed (the `.deb` already recommends `mesa-vulkan-drivers`), and fall back to OpenGL otherwise. Don't silence Mesa's logging.
- **The exit:** still needs `wsl --version` from the affected machine, and a check whether `WAYLAND_DISPLAY= disk-treemap` (X11) avoids it. If X11 is stable under WSLg, make the app prefer it there.
