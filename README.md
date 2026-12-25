<p align="center">
  <img src="assets/cat.svg" width="180" alt="op-pet">
</p>

<h1 align="center">op-pet 🐱</h1>

<p align="center">
  A tiny, hand-drawn vector desktop pet for Windows written in Rust.<br>
  It wanders around your desktop, climbs and walks across the top edges of your windows,<br>
  can be dragged around, and says <b>«оп!»</b> when you click it.
</p>

<p align="center">
  <img alt="platform" src="https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6?logo=windows&logoColor=white">
  <img alt="language" src="https://img.shields.io/badge/language-Rust-orange?logo=rust&logoColor=white">
  <img alt="renderer" src="https://img.shields.io/badge/graphics-SVG%20%2B%20resvg-6f42c1">
  <img alt="animation" src="https://img.shields.io/badge/animation-60%20fps-brightgreen">
</p>

---

## Features

- **Lives on your desktop** — a frameless, fully transparent, always-on-top window. It takes no space in the taskbar, steals no focus, and clicks on transparent pixels pass through to whatever is underneath.
- **Walks on its own** — wanders left and right, pauses to idle, breathes, blinks, and sways its tail.
- **Stands on windows** — the exposed top edges of visible windows and the taskbar are platforms for the cat. It walks along a window's title bar, turns around at edges, or steps off and falls. If the window is moved, closed, or covered, the cat falls down to the next available platform or to the desktop floor.
- **Respects z-order** — only the visible parts of a window's top edge count as platforms. The cat will never stand on a window hidden behind another window; partially covered title bars are clipped to the visible area.
- **Says «оп!»** — a left click triggers a short sound, a speech bubble above its head, and a bouncy jump with arms spread and paw pads out.
- **Dances to your media** — when audio or video starts playing anywhere on the system (a browser video, a music app, etc.), the cat puts on its headphones and dances. Pausing or stopping the media makes it take the headphones off and settle down.
- **Draggable** — hold the left mouse button on the cat and move it around; you can pull it all the way to the top edge of the screen. Release it and gravity takes over.
- **Always smooth** — physics and window updates are synchronized with the monitor refresh, animation runs at a steady 60 fps, and dragging/falling stay smooth.
- **Right-click menu** — «Закрыть кота» (Close the cat).
- **Single executable** — all assets are embedded; no runtime dependencies or installers required.

## Controls

| Action | Result |
| --- | --- |
| **Left click** | Say «оп!» + jump |
| **Left-button drag** | Pick the cat up and move it (release to drop) |
| **Right click** | Context menu → close the pet |

## How it works

### Vector cat, not sprite sheets

The cat is drawn as an SVG illustration (`assets/cat.svg`, generated from `src/cat.rs`): an orange chubby tabby with a cream belly, big glossy eyes, pink nose, whiskers, striped tail with a cream tip, and pink paw pads.

At startup the app builds **470 animated SVG poses** and rasterises them with [`resvg`](https://github.com/linebender/resvg) in parallel across CPU cores (~0.5 s):

| Animation | Frames | Cycle |
| --- | --- | --- |
| Idle (breathing, blinking, tail sway) | 120 | 2.0 s |
| Walk (waddle, arm swing, foot lifts) | 48 | 0.8 s |
| Fall (flailing arms, kicking feet) | 36 | 0.6 s |
| Drag (waving paws, dangling legs) | 36 | 0.6 s |
| «оп!» reaction (jump, open mouth, spread arms) | 34 | 0.57 s, one-shot |
| Headphones on/off (raises paws, puts them on) | 30 | 0.5 s, reversible |
| Dance (sways, bounces, waves paws, taps feet) | 60 | 1.0 s |

Fall, drag and «оп!» also have headphone-wearing variants, so the cat keeps them on if you drag it or click it mid-dance.

All cycles are authored at 60 fps and advance by a fixed fraction of a frame per display tick, so timer wake-up jitter cannot disturb the cadence. The main loop waits on a high-resolution waitable timer while pumping input, renders changed frames shortly before the next DWM composition, and pins them with `DwmFlush`; unchanged frames skip `UpdateLayeredWindow`.

If composition timing is unavailable or paused (DWM off, lock screen), the loop falls back to a 120 Hz waitable-timer pump. Platform enumeration runs after each composition so it never eats into the render budget.

### Rendering

- Native Win32 layered window (`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`) updated with `UpdateLayeredWindow` and a 32-bit premultiplied-alpha DIB — per-pixel transparency and alpha-based hit testing come for free from Windows.
- No GUI toolkit: just `windows-sys` bindings, raw Win32 messaging, and a small software blitter.

### Window platforms & physics

- Every ~220 ms the app enumerates top-level windows in z-order with `EnumWindows` + DWM (`DWMWA_EXTENDED_FRAME_BOUNDS`, `DWMWA_CLOAKED`).
- Only windows that actually show on the desktop are counted: click-through layered overlays such as GPU/recording HUDs, tooltips and titlebar strips are ignored, so they neither become platforms nor hide the window edges underneath them.
- The top edge of each window is clipped against the rectangles of all windows above it in z-order; only the remaining visible segments (plus the taskbar/desktop floor) become platforms.
- Simple platformer physics: gravity, terminal velocity, walking with edge detection (turn around or walk off), landing on the highest platform under the cat.
- Dragging temporarily suspends physics; on release the cat falls and lands on the first platform beneath it.

### Audio & media detection

A short «оп» sample (`assets/op.wav`, mono 16-bit PCM) is embedded and played asynchronously via `PlaySoundW` with `SND_MEMORY | SND_ASYNC`, so repeated clicks don't block and the audio never needs a file on disk.

A background thread polls the Windows Global System Media Transport Controls sessions (`Windows.Media.Control`, SMTC) every 150 ms and checks whether any session reports `Playing`. The main loop uses a short off-delay (250 ms) so gaps between tracks or seeking don't make the cat take its headphones off, then drives a reversible 0→1 headphone progress value: raising it puts the headphones on and starts the dance loop, lowering it plays the transition backwards and returns the cat to normal idle/walk behavior.

## Requirements

- Windows 10 or 11 (x64; WndProc, DWM frame bounds and composition timing, waitable timers)
- Rust toolchain (stable) with the MSVC target for building from source

## Build & run

```bash
# debug build
cargo build

# optimised single-file executable
cargo build --release
```

The compiled binary is `target/release/op-pet.exe`. Run it and the cat appears near the bottom-right corner of your desktop.

No installer, runtime, or extra DLLs are needed — just the executable.

## Project layout

```
.
├── Cargo.toml / Cargo.lock
├── README.md
├── assets
│   ├── cat.svg        # static vector reference of the cat (idle pose)
│   ├── bubble.png     # «оп!» speech bubble
│   └── op.wav         # embedded «оп» sound
├── examples
│   └── cat_preview.rs # renders pose previews and regenerates assets/cat.svg
└── src
    ├── main.rs        # entry point, DPI setup, frame pacing loop and cleanup
    ├── window.rs      # Win32 window, layered back buffer, window procedure
    ├── app.rs         # pet state machine: physics, behavior, input, context menu
    ├── platform.rs    # screen work area, window enumeration, stand-on platforms
    ├── render.rs      # assets, layout, sprite compositing, layered window push
    ├── media.rs       # OS media playback detection (SMTC watcher thread)
    ├── audio.rs       # embedded «оп» sound playback
    └── cat.rs         # vector cat: poses, SVG template, rasterisation
```

## Development

Render preview sheets of the poses and regenerate `assets/cat.svg`:

```bash
cargo run --release --example cat_preview
```

The preview writes `work_cat_*.png` files with the pose sheets and prints per-frame edge margins so you can verify that no pose (tail, paws, jump) is clipped by the canvas.

## Dependencies

| Crate | Purpose |
| --- | --- |
| [`windows-sys`](https://crates.io/crates/windows-sys) | Raw Win32 API bindings (windowing, GDI/DIB, DWM, input, audio, timers) |
| [`windows`](https://crates.io/crates/windows) | Windows media session (SMTC) playback status detection |
| [`resvg`](https://crates.io/crates/resvg) | SVG parsing and rasterisation of the animated cat poses |
| [`image`](https://crates.io/crates/image) | PNG decoding (speech bubble) and PNG output in the preview example |
