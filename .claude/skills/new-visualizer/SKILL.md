---
name: new-visualizer
description: Make a new visualizer (pattern) for Lumen Lab, or redo an old one, from a first still to the finished pattern in the app. Use before writing any shader for a new or replaced pattern.
---

Get one still right before anything else. Graham approves each step before the next.

## 1. Agree on the picture

- Ask for a reference photo, and for a clip when the movement matters. Ask whether it is a target to match or only inspiration.
- Say in one sentence what the pattern is, and how it differs from those in the app.
- Ask whether the current recipe can get there. If the shapes or the movement come from the wrong idea, tuning won't fix it. Things that leave trails, flow or grow need a pattern that remembers its last frame.
- Never commit reference photos or video frames. The repository is public.

## 2. Prototype

No controls, music or app wiring yet.

- One shader: write a file with `fn pattern(p: vec2<f32>) -> vec3<f32>`. No Rust and no new build needed.

  ```powershell
  cargo run --release -p lumenlab-gpu --example workbench -- <shader.wgsl> <folder> stills
  ```

- Several drawing steps, or a remembered frame: make an example of its own that uses `workbench/tools.rs`, as `filament_loom` does.
- Set `PHOTO` to the photo to get `beside.png`, with close-ups of both at the same scale. The other modes and settings are at the top of `crates/lumenlab-gpu/examples/workbench/main.rs`.
- Look at every picture yourself before showing it. Then show Graham the still, and after that the clip.
- Two or three tries. If the shapes or the movement are still wrong, stop, say so, and change the recipe or drop it.

Before the app, run `clip`, `time`, `time` with `HEIGHT=2160`, and `rates`. Run `long` as well if it remembers its last frame. Nothing else may use the graphics card during `time`.

## 3. Into the app

- The commit `LUMEN-73 Put Filament into the app` shows every place a pattern has to be added.
- Read "Things that are easy to get wrong" in `CLAUDE.md` first.
- Give it its own meaning for the two main faders, plain names and hover help, and one ready-made look.
- Decide what bass, mids and highs each do. Quiet music should still look good.
- Replacing a pattern: saved projects with the old name must still open.

## 4. Flashing

More than three flashes a second over a quarter of the picture can harm people. `clip` reports it for the prototype. In the app, add a test with fast, strobing bass, as for Liquid Light, which also limits how often it presses in real time. Movers and effects can add flashes that the test does not see.

## 5. Before calling it done

- The three commands in `.github/workflows/ci.yml`.
- `cargo test --release -p lumenlab-gpu`, as DirectX changes shaders only in a release build.
- The 4K speed test in `speed.rs`. The target is 6 ms.
- The running app, with the `run-lumenlab` skill.
- Say what was not tested, and list what needs a projector.
