# Known issues

Problems we know about and plan to fix. Add new ones at the top.

## Linux/WSL: Mesa EGL warnings at startup

_Recorded 2026-12-13, v1.0.1._

Running the Linux build under WSL2 / WSLg (Ubuntu 24.04), Mesa prints warnings at every start
(harmless, but noisy). On X11, which the app uses under WSL since 1.1.1:
```
libEGL warning: DRI3 error: Could not get DRI3 device
libEGL warning: Ensure your X server supports DRI3 to get accelerated rendering
```
On Wayland, with no GPU driver (`DISK_TREEMAP_DISPLAY=wayland`):
```
libEGL warning: failed to get driver name for fd -1
libEGL warning: MESA-LOADER: failed to retrieve device information
MESA: error: ZINK: failed to choose pdev
libEGL warning: egl: failed to create dri2 screen
```

### What we know

- At startup wgpu checks every graphics backend, OpenGL/EGL included. WSL has no `/dev/dri`, so Mesa's EGL probe fails noisily. With `WGPU_BACKEND=vulkan` the warnings go away and the app works.
- **No GPU acceleration in WSL:** under WSL on Ubuntu 24.04, both Vulkan and OpenGL are `llvmpipe`, which renders on the CPU. Ubuntu's Mesa doesn't ship Microsoft's D3D12 drivers. The app works, without GPU acceleration.

### Possible fix

On Linux, use Vulkan only when a Vulkan driver is installed (the `.deb` already recommends `mesa-vulkan-drivers`), and fall back to OpenGL otherwise. Don't silence Mesa's logging.

### Fixed: WSLg connection reset ended the app (1.1.1)

`Io error: Connection reset by peer` / `Broken pipe`, then `Error: WinitEventLoop(ExitFailure(1))`,
often while resizing. On Wayland, winit draws the window's frame in sub-surfaces, which WSLg maps
to separate Windows windows and gets out of step (the title bar came loose from the window); a
resize could make WSLg drop the connection. The app now uses X11 under WSL, where WSLg draws the
frame itself.
