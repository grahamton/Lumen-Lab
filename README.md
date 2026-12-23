# Lumen Lab ⚡

A real-time, audio-reactive visual synthesizer and projection-mapping instrument — built in native **Rust** with **`gpui-kit` (v1.0.0 / `gpui-fast`)** and **`wgpu` (WGSL)**. Feed it math, images, or video and it generates psychedelic, audio-reactive visuals you can perform with live.

Built for VJs, textile artists, and screen printers.

---

## ✨ What It Does

- **6 Generators** — Fibonacci, Voronoi, Grid, Liquid, Plasma, and Fractal. Or drop in any image or video file.
- **Geometry** — Kaleidoscope, Mirror X/Y, Warp (polar, log-polar), tiling modes (`p1`, `p2`, `p4m`)
- **Effects** — Bloom, chromatic aberration, film grain/noise, edge detection, color grading (HSL + posterize), circle crop
- **Projection Mapping** — Four-corner output warp, multiple polygon-masked surfaces, test patterns, blackout, and a dedicated borderless fullscreen projector window on a shared `wgpu::Device`
- **Independent Surface Sources** — Route the live output, built-in generators, media, presets, snapshots, or scenes to individual mapped surfaces
- **Audio Reactivity** — Mic or audio file input (`cpal` + `symphonia` + `rustfft`), bass/mid/high bands drive the visuals
- **MIDI + Gamepad** — MIDI learn on any parameter (`midir`), Xbox/PlayStation controller support (`gilrs`)
- **Drift Mode** — Slow sinusoidal animation that mutates the canvas without touching controls
- **Presets** — Built-in presets, JSON import/export (backwards-compatible with v1.x presets & projects), and animated snapshot transitions (loop/ping-pong/once)
- **Undo/Redo** — `Ctrl+Z` / `Ctrl+Shift+Z`, 20-step history
- **Capture** — Record video (`ffmpeg` sidecar) and export 4K PNG stills (effects included)
- **Autosave** — State persists across sessions automatically

---

## 🦀 Rust Architecture & Workspace Layout

Lumen Lab is organized as a 5-crate Cargo workspace (`edition = "2024"`, `resolver = "3"`):

| Crate | Path | Role |
|-------|------|------|
| `lumenlab-core` | `crates/lumenlab-core` | App state schema, undo/redo, presets, scene authoring, animator, projection homography math, persistence |
| `lumenlab-gpu` | `crates/lumenlab-gpu` | Shared `wgpu` engine, WGSL visualizer & post-FX pipelines, multi-surface GPU compositor, 4K PNG readback |
| `lumenlab-io` | `crates/lumenlab-io` | Audio capture/decoding & FFT (`cpal`, `symphonia`, `rustfft`), MIDI (`midir`), gamepad (`gilrs`), media decode & `ffmpeg` recording |
| `lumenlab-ui` | `crates/lumenlab-ui` | `gpui-kit` (`gpui-fast`) sidebar controls, projection panel, vector calibration/surface overlays, help modal, actions |
| `lumenlab-app` | `crates/lumenlab-app` | Desktop binary (`lumenlab`): single-instance host, main workspace window, fullscreen projector window, unified frame loop |

---

## ⌨️ Key Shortcuts

| Key | Action |
|-----|--------|
| `H` | Hide / show sidebar |
| `F` | Fullscreen |
| `R` | Record toggle |
| `Space` | Freeze / unfreeze animation |
| `S` | Save state snapshot |
| `B` | Blackout |
| `P` / `Shift+P` | Cycle test pattern mode / type |
| `?` | Toggle help dialog |
| `Esc` | Close modal / exit calibration or MIDI learn |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / Redo |

---

## 📦 Install

Unzip `lumenlab-windows.zip` from the release and run `lumenlab.exe`. Keep `ffmpeg.exe` and `ffprobe.exe` next to it: they play and record video.

When you build from source, install [FFmpeg](https://ffmpeg.org/download.html) so that `ffmpeg` is on your `PATH`.

---

## 🏗️ Dev & Build Commands

### Rust Workspace (Primary)

```bash
cargo run --release -p lumenlab-app          # Launch native Lumen Lab (release build)
cargo test --workspace                       # Run all workspace unit & GPU tests
cargo clippy --workspace --all-targets       # Lint all crates
cargo build --release -p lumenlab-app        # Build release binary → target/release/lumenlab.exe
```

### GPU Backend CLI Flags

Lumen Lab auto-selects the best `wgpu` backend for your OS (DX12 on Windows, Metal on macOS, Vulkan on Linux). To force a specific backend:

- `--force-dx12` — Force DirectX 12
- `--force-vulkan` — Force Vulkan
- `--force-gl` (or `--force-webgl`) — Force OpenGL / ANGLE fallback

See [ROADMAP.md](./ROADMAP.md) for upcoming Desktop, Web, and Mobile tracks.

---

## 📜 License

GNU GPLv3
