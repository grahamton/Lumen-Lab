---
name: new-visualizer
description: Turn inspiration photos into a finished visualizer (pattern, shader) for Lumen Lab, from photo study and concepts to a tuned prototype and the finished pattern in the app. Use when the user shares photos or an idea for a new look, wants shapes or colors traced from a photo, wants a new or replaced pattern, or wants to go on with one that was started. Use before writing any shader for it.
---

Photos in, a pattern in the app out. Seven steps, and the user approves the result of each one before the next. Never skip ahead: everything after a wrong idea is wasted work.

| Step | What the user gets to judge |
|---|---|
| 1. Study | What the photos have in common |
| 2. Concepts | Three ideas, in words |
| 3. Still | One picture beside the photo |
| 4. Movement | A ten second clip |
| 5. Music | What bass, mids and highs do |
| 6. Into the app | The pattern, live, with music playing |
| 7. Ready to ship | Checks, speed and a pull request |

## Where everything goes

One folder for each pattern: `patterns.local/<name>/` in the main checkout. Git ignores `*.local`. **Photos, close-ups, traced shapes and video frames never get committed**, as the repository is public.

Keep `notes.md` in it up to date: the step, the concept in one sentence, the three qualities to keep, what was approved and what was turned down and why, and the settings the shader runs with. When asked to go on with a pattern, read it first. Later steps can happen in another session.

## 1. Study the photos

Ask for 3 to 6 photos that share a feeling, and one line on what the user loves about them. A clip helps with movement. Then run:

```powershell
cargo run --release -p lumenlab-gpu --example workbench -- photos patterns.local/<name> <photo> <photo>
```

It reads JPG, PNG and WebP. For each photo it makes:
- `photo-1.png`: upright, without camera data. Use this one from here on.
- `study-1.png`: the photo, its main colors as flat shapes, its light and dark, and three close-ups.
- `shapes-1.svg`: the shapes traced as curves, one path for each color. It opens in Figma or Illustrator.
- Printed: the main colors, ready for a shader, and how large the shapes are.

Look at every sheet yourself. Say what you see: material, light, edges, depth, the mix of large and small, and what seems to have been moving. Then name **three qualities to keep** and what to leave out.

The photos are a guide, not a target, unless the user says otherwise. Look for the process behind the picture. Photos of a plasma globe became Filament through the idea "a long exposure that never ends", without the globe.

The traced shapes are for measuring and for drawing motifs. Don't paste a photo's outlines into a pattern: shapes have to come from a process, or they can't grow and move. If a concept needs one real motif, such as a leaf, simplify it to 60 points or fewer and use its distance in the shader.

## 2. Three concepts

They differ in how they work, not only in color. For each: a plain working name, the idea in one sentence, what moves and what it leaves behind, quiet and full energy, what bass, mids and highs each push, split or spark, whether it remembers its last frame, and the largest risk. Say how it differs from the patterns the app already has. Recommend one, then stop and let the user choose.

## 3. One still

No controls, music or app code yet. Write `patterns.local/<name>/pattern.wgsl` and run:

```powershell
$env:PHOTO = "patterns.local/<name>/photo-1.png"; cargo run --release -p lumenlab-gpu --example workbench -- patterns.local/<name>/pattern.wgsl patterns.local/<name>/out stills
```

- A pattern without memory needs `fn pattern(p: vec2<f32>) -> vec3<f32>`.
- **Things that flow, grow, melt or leave trails need memory.** Our best patterns all have it. Add `seed` and `grow` to the same file. See `recipes.md` for an example and for what makes a picture look real or cheap. Read it before the first shader.
- More drawing steps than that: make an example of its own on `workbench/tools.rs`, as `filament_loom` does.

All modes and settings are at the top of `crates/lumenlab-gpu/examples/workbench/main.rs`.

Look at `beside.png` yourself first and fix what is plainly wrong. Then show it, and name its weakest point. Change what the user mentions and keep the rest.

**Three rounds at most.** If the shapes or the light are still wrong, tuning won't save it. Say so, and suggest another recipe or another concept.

## 4. Movement

Run `clip`, look at `sheet.png`, and show `clip.mp4`. It goes from quiet to full energy. Check that it is slow and alive when quiet, never jumps, and has no visible loop. `clip` also reports flashing, see step 5.

Then run `rates` and, with memory, `long`, which plays 45 minutes. It must not fade to white, gray, black or one even color.

## 5. Music

`u.music` has the kick, bass, mids and highs. Each one does something physical and different, not just brighter or larger. Try them alone: with `BASS=1`, set `KICK`, `MIDS` and `HIGHS` to 0, and so on. It still has to look good with no music.

**Flashing can harm people.** More than three flashes a second over a quarter of the picture is the limit.

Then run `time`, and `time` with `HEIGHT=2160`. Nothing else may use the graphics card meanwhile. The target at 4K is 6 ms.

## 6. Into the app

Ask before starting, and ask whether it needs a LUMEN ticket. Work on a new branch from a fresh `origin/main`. Follow `into-the-app.md`, which lists every place a pattern has to be added.

Then open it with the `run-lumenlab` skill or, for the user to try with music, as a normal start. **The user tries it by hand before anything is committed.**

## 7. Ready to ship

- The three commands in `.github/workflows/ci.yml`.
- `cargo test --release -p lumenlab-gpu`, as DirectX changes shaders only in a release build.
- The 4K speed test in `speed.rs`.
- Every fader at 0, 50 and 100, mirrored, zoomed out, and with a mover on Complexity.
- Say what was not tested, and list what needs a projector.

Commit, push and open a pull request only when asked. New ideas that come up on the way go in LUMEN-54, not into this pattern.
