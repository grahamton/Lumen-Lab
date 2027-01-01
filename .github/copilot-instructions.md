# Lumen Lab — Copilot Instructions

Lumen Lab is a real-time, audio-reactive visual synthesizer and projection-mapping desktop app built in **Rust** with **`gpui-kit` (v1.0.0 / `gpui-fast`)** and **`wgpu` (WGSL)** for VJs, textile artists, and screen printers.

---

## Commands

```bash
cargo run --release -p lumenlab-app              # Launch native Lumen Lab (release build)
cargo check --workspace --all-targets            # Fast type-check across all 5 crates
cargo clippy --workspace --all-targets -- -D warnings  # Strict lint across all crates
cargo test --workspace                           # Run all unit & headless GPU tests
cargo test --release -p lumenlab-app time_at_4k -- --ignored --nocapture  # Time every pattern and look at 4K (close the app first)
cargo run --release -p lumenlab-gpu --example workbench -- <shader> <folder> [mode]  # Try out a new pattern before it goes into the app
cargo fmt --all -- --check                       # Check formatting
cargo build --release -p lumenlab-app            # Build target/release/lumenlab.exe
```

GPU backend CLI flags: `--force-dx12`, `--force-vulkan`, `--force-gl` (or `--force-webgl`), `--force-metal`.

---

## Architecture (5-Crate Workspace)

```
User input (UI / MIDI / Gamepad / Audio / Shortcuts)
  → AppState (lumenlab-core) + AppStoreEntity
    → bridge.rs builds FrameRenderPlan
      → GpuEngine (lumenlab-gpu, shared wgpu::Device)
        → visualizer.wgsl + bloom_post.wgsl → compositor.wgsl
          → WindowComposition (IDCompositionVisual) on Main + Fullscreen Projector windows
```

### Workspace Crates

| Crate | Path | Role |
|-------|------|------|
| `lumenlab-core` | `crates/lumenlab-core` | `AppState` (`SCHEMA_VERSION = 6`), 20-step undo/redo (`history.rs`), 18 built-in presets (`presets.rs`), scene authoring, snapshot animator (`animator.rs`), the shared beat (`tempo.rs`), 3x3 homography math (`homography.rs`), pattern files (`pattern_files.rs`, their format and the list of them), projection source resolution, JSON persistence (`persistence.rs`), `ui_config.rs`, `help_text.rs`. Independent of `gpu`/`io`/`ui`. |
| `lumenlab-gpu` | `crates/lumenlab-gpu` | Shared `wgpu` engine (`pipeline.rs`), WGSL shaders (`visualizer.wgsl`, `bloom_post.wgsl`, `compositor.wgsl`), deduplicated per-source offscreen render targets, multi-surface GPU homography + N-gon mask compositor, patterns from files (`file_pattern.rs`) and their check (`check_file.rs`), 4K PNG readback, recording frame capture tap. Independent of `core`/`io`/`ui`. |
| `lumenlab-io` | `crates/lumenlab-io` | Audio capture/decoding & FFT (`cpal`, `symphonia`, `rustfft`), MIDI (`midir`), gamepad (`gilrs`), image/video media decode (`image` + `ffmpeg` sidecar), video recording (`ffmpeg`). Independent of `core`/`gpu`/`ui`. |
| `lumenlab-ui` | `crates/lumenlab-ui` | `gpui-kit` (`gpui-fast`) UI: `PanelsShell` (`panels.rs`, the panels around the picture), parameter `sections.rs`, `look_pads.rs` (the pads of the Looks panel), `pattern_files_panel.rs`, `projection_panel.rs`, `LumenSlider` / `RotaryKnob` (`widgets.rs`), `ProjectionCalibrationOverlay` & `ProjectionSurfaceEditorOverlay` (`overlays.rs`), `HelpModalOverlay` (`help_modal.rs`), `WgpuPortalController` (`portal.rs`), `actions.rs`, `theme.rs`. |
| `lumenlab-app` | `crates/lumenlab-app` | Desktop binary (`lumenlab`): CLI + single-instance guard (`cli.rs`), `AppStoreEntity` + `EngineRuntime` (`runtime.rs`), `bridge.rs`, the small pictures of looks (`stills.rs`, kept as files in `looks` next to the settings), the added pattern files (`pattern_files.rs`, in `patterns` next to the settings), main workspace window (`main.rs`), dedicated borderless fullscreen projector window (`projector_window.rs`), unified render loop in step with the screen (`frame_pacer.rs`). |

---

## Conventions & Key Notes

- **Crate isolation**: Keep `lumenlab-core`, `lumenlab-gpu`, and `lumenlab-io` free of dependencies on each other so they compile and test independently.
- **Windows manifest**: `gpui_platform_windows` already embeds a Per-Monitor-v2 DPI manifest (`RT_MANIFEST`). Do **not** embed a second `RT_MANIFEST` in `lumenlab-app`.
- **Frame timing (`frame_pacer.rs`)**: A thread waits for the refresh of the screen that shows the picture and wakes the render loop, at about 60 fps on most screens. Do not pace frames with timers, as Windows rounds them. Set `LUMEN_FRAME_LOG=1` with `RUST_LOG=info` to log how steady the frames are.
- **The beat (`tempo.rs`)**: Anything that has to land on a beat reads `state.tempo.at(Instant)`. It is worked out from real time, so never add it up per frame. It is not saved. `animation.bpm` is only Overall speed and has nothing to do with it.
- **Overlay layering (`gpui-fast`)**: `WgpuPortalController` uses `WindowComposition` (`IDCompositionVisual`). Interactive UI (the Panels menu, overlays, toasts, help modal) must render in `deferred(...)` layers with `.occlude()` and explicit priorities so they paint above the `wgpu` visual and receive hit-tested mouse events.
- **Keyboard shortcuts (`actions.rs` / `main.rs`)**: `H` / `Tab` (hide / show panels; while lining up, `Tab` picks the next corner), `L` (Panels menu), `F` (fullscreen), `R` (record toggle), `Space` (freeze/unfreeze), `S` (save look snapshot), `B` (blackout), `T` / `Shift+T` (tap tempo / this is beat one), `P` / `Shift+P` (cycle test pattern mode / type), `?` (help), `Esc` (close modal / exit calibration or MIDI learn), `Ctrl+Z` / `Ctrl+Shift+Z` (undo / redo).
