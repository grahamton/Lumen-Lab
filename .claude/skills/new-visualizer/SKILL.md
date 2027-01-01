---
name: new-visualizer
description: Turn inspiration photos into a finished visualizer (pattern, shader) for Lumen Lab, from photo study and concepts to a tuned prototype and the finished pattern in the app. Use when the user shares photos or an idea for a new look, wants shapes or colors traced from a photo, wants a new or replaced pattern, or wants to go on with one that was started. Use before writing any shader for it.
---

Photos in, a pattern file out: one `.lumenpattern` that the user adds to the app and can pass on. Eight steps, and the user approves the result of each one before the next. Never skip ahead: everything after a wrong idea is wasted work.

| Step | What the user gets to judge |
|---|---|
| 1. Study | What the photos have in common |
| 2. Concepts | Three ideas, in words |
| 3. Still | One picture beside the photo |
| 4. Movement | A ten second clip |
| 5. Music | What bass, mids and highs do |
| 6. Into the app | The pattern file, live, with music playing |
| 7. Ready to share | Checks, speed and its looks |
| 8. Clean up | The list of what is deleted |

## Where everything goes

One folder for each pattern: `patterns.local/<name>/` in the main checkout. Git ignores `*.local`. **Photos, close-ups, traced shapes and video frames never get committed**, as the repository is public.

Keep `notes.md` in it up to date after every step, so that another session can go on from it alone:

```markdown
# <name>
Now: step 5, mids. Waiting for: feedback on the clip.
Run: <the exact command>
Ticket and branch: <once there are any>
Concept: <one sentence>
Loved: <the user's own words about the photos>
Keep: <the three qualities>
## Decisions
<date, step: what was approved, what was turned down and why, what was tried and dropped>
## Speed and open problems
```

Change the `Now` line each time, not only the end of the file. When asked to go on with a pattern, read the notes first. Before step 6 is a good moment for a new session, as the app work needs the notes and not the talk before it.

## 1. Study the photos

Ask for 3 to 6 photos that share a feeling, and for:
- One line on what the user loves about them.
- **What made the picture**: the thing, the tool or toy, and how it was shot. "LED whip and poi, long exposure" said more than any traced color.
- **A video of the real thing moving**, also one from the web. Stack its frames into one picture to see the paths. That showed in a minute what two rounds of guessing had not.

If the user asks to isolate or cut something out, ask whether they want the cut-out itself or only a pattern about that part. Then run:

```powershell
cargo run --release -p lumenlab-gpu --example workbench -- photos patterns.local/<name> <photo> <photo>
```

It reads JPG, PNG and WebP. For each photo it makes:
- `photo-1.png`: upright, without camera data. Use this one from here on.
- `study-1.png`: the photo, its main colors as flat shapes, its light and dark, and three close-ups.
- `shapes-1.svg`: the shapes traced as curves, one path for each color. It opens in Figma or Illustrator.
- Printed: the main colors, ready for a shader, and how large the shapes are.

The main colors are averages. In a long exposure they come out gray, while the lights had pure colors.

Look at every sheet yourself. Say what you see: material, light, edges, depth, the mix of large and small, and what seems to have been moving. Then name **three qualities to keep** and what to leave out.

The photos are a guide, not a target, unless the user says otherwise. Look for the process behind the picture. Photos of a plasma globe became Filament through the idea "a long exposure that never ends", without the globe.

The traced shapes are for measuring and for drawing motifs. Don't paste a photo's outlines into a pattern: shapes have to come from a process, or they can't grow and move. If a concept needs one real motif, such as a leaf, simplify it to 60 points or fewer and use its distance in the shader.

## 2. Three concepts

They differ in how they work, not only in color. For each: a plain working name, the idea in one sentence, what moves and what it leaves behind, quiet and full energy, what bass, mids and highs each push, split or spark, whether it remembers its last frame, and the largest risk. Also answer what happens **when the picture is full**: what dies, where does the next one start, and what still moves during a held note? "Things that start, live and die" in `recipes.md` has an example. Say how it differs from the patterns the app already has. Put them in `concepts.md` as a table with the columns "Now" and an empty "Your change". Recommend one, then stop and let the user choose. If words are not enough, make a rough still of two of them, side by side.

## 3. One still

No controls, music or app code yet. Write `patterns.local/<name>/<name>.lumenpattern`, which `pattern-file.md` describes, and run:

```powershell
$env:PHOTO = "patterns.local/<name>/photo-1.png"; cargo run --release -p lumenlab-gpu --example workbench -- patterns.local/<name>/<name>.lumenpattern patterns.local/<name>/out stills
```

- A pattern without memory needs `fn pattern(p: vec2<f32>) -> vec3<f32>`.
- **Things that flow, grow, melt or leave trails need memory.** Our best patterns all have it. Add `seed` and `grow` to the same file. See `recipes.md` for an example and for what makes a picture look real or cheap. Read it before the first shader.
- More drawing steps than that, or lights that move on the processor, do not fit in a pattern file. Say so, and suggest a concept that does. If the user still wants it, make an example of its own on `workbench/tools.rs`, as `filament_loom` does, and build it into the app later.

The workbench first runs the safety check of the app in a second process, and stops with `problem` if the shader could hang the graphics card. Never draw a pattern in a way that goes around it.

All modes and settings are at the top of `crates/lumenlab-gpu/examples/workbench/main.rs`.

Look at `beside.png` yourself first and fix what is plainly wrong. Then show it, and name its weakest point. Change what the user mentions and keep the rest.

Run `time` with `HEIGHT=2160` on the still too. Far over 6 ms is fine here, but write down what will make it faster, and solve it in step 4. Under the Bark began at 30 ms.

**Three rounds at most.** If the shapes or the light are still wrong, tuning won't save it. Say so, and suggest another recipe or another concept.

## 4. Movement

Run `clip`, look at `sheet.png`, and show `clip.mp4`. It goes from quiet to full energy. Check that it is slow and alive when quiet, never jumps, and has no visible loop.

Then run `clip` with `$env:MUSIC = "hold"`: 30 seconds of one note that doesn't stop. New things still have to start at the end of it. `movement` in the output falls to about 0 if the picture came to a stop. Remove `MUSIC` again afterwards, as settings stay in the same PowerShell window.

**Show every new fader as soon as it is added**, here and in later steps: `faders` with `$env:ONLY = "FADER1"` puts it at 0, 50 and 100 side by side. The user says whether it does what they want before the next one is made.

Then run `rates` and, with memory, `long`, which plays 45 minutes. It must not fade to white, gray, black or one even color. Look at pictures from late in that run as well: the numbers can be fine while the picture has turned into scraps.

## 5. Music

`kick()`, `lows()`, `mids()` and `highs()` are the music, 0 to 1. Each one does something physical and different, not just brighter or larger. **Build one at a time, bass, then mids, then highs, and show a clip of each before the next.** The first try is usually too strong or too faint, and that only shows when it is alone. It still has to look good with no music.

| `MUSIC` for `clip` | What is heard |
|---|---|
| `drum`, `chord`, `hat` | One pretend instrument alone: kick and bass, mids, or highs. `BPM` is their speed |
| `mix` | All three |
| `hold` | A bass note and a chord that don't stop |
| a file with a song | The song, as the app hears it. `START` is where it begins, `LENGTH` how many seconds |

The sound is in the clip. To let the pattern hear only one part of a song, set the others of `KICK`, `BASS`, `MIDS` and `HIGHS` to 0. The clip still plays the whole song, so say that when you show it.

- **Look at whether the beat shows**: `clip` prints how much more moves right after a beat than before it. About 1 times means that nobody sees it.
- **Try a real song before calling this step done.** Pretend sounds are silent between beats, real bass is not. Throw things with `kick()`, as `lows()` is the louder of kick and bass and blurs the beat.

**Flashing can harm people.** More than three flashes a second over a quarter of the picture is the limit. Run `flashes` with the song in `MUSIC`. It also tries a strobe and silence, and saves no video. Never show anybody the strobe.

Then run `time`, and `time` with `HEIGHT=2160`. Nothing else may use the graphics card meanwhile. The target at 4K is 6 ms, but **aim for 4 here**: the app adds 1 to 2 ms, and Glow another 1 to 2. Time it with the full `SETTLE`, as a half grown picture is much faster.

## 6. Into the app

Finish the comment at the top of the file: name, help for each fader, and one to three looks. Then check the whole file the way the app does, also its comment:

```powershell
target/release/lumenlab.exe --check-pattern patterns.local/<name>/<name>.lumenpattern
```

The last line says `passed` or `problem`. More than 12 ms or 25% flashes gives a warning in the app. The user adds the file themself, in Source, Pattern files, or by dropping it on the window. No branch, no build, no pull request. To change it, edit the file, raise its `version` and add it again.

**Building a pattern into the app** is only for one that does not fit in a file, or that the user wants to ship with the app. Ask first, and ask whether it needs a LUMEN ticket. Work on a new branch from a fresh `origin/main` and follow `into-the-app.md`, which lists every place it has to be added.

Show the user `faders`, which puts every fader at 0, 50 and 100 on one sheet. The middle has to be the approved picture.

Then open it with the `run-lumenlab` skill (`-Patterns` and `-KeepOpen`). **The user tries it by hand, with music, before it counts as done.** Copy their `lumen-storage.json` first.

Ask for a screen recording of a setup they like. Their settings make a better ready-made look than the defaults: read the faders in the recording, and the exact movers from their saved state. They may have changed things since, so the recording decides. A look they saved with S works just as well: copy it from their saved state, movers included, but leave that file as it is.

**Check each ready-made look on its own**, not only the pattern:
- Flashing, with a song and with a strobe. Flipped colors and Edges make thin dark lines on white, which flicker far more. Tell the user the numbers and let them decide.
- Its small picture in the Looks panel, and whether it goes black for seconds, with and without music. Mirrors show only a part of the pattern, and something small can drift out of it.

## 7. Ready to share

For a pattern file: `faders`, `views` (mirrored and zoomed out), `flashes` with a song, `rates` and `long` once more, and the check above without a warning. The file must not name a person or a private folder. Say what was not tested, and list what needs a projector. The rest of this step is for patterns that are built into the app.

- The three commands in `.github/workflows/ci.yml`.
- `cargo test --release -p lumenlab-gpu`, as DirectX changes shaders only in a release build.
- The 4K speed test in `speed.rs`.
- The whole window at 1440 x 900: a new button or fader can push others out of sight.
- Every fader at 0, 50 and 100, mirrored, zoomed out, and with a mover on Complexity.
- Say what was not tested, and list what needs a projector.

- New names in `docs/dictionary.md`. Use the names from there with the user, whatever words they use.
- Pictures for the README: the Detail fader at 0, 50 and 100. A new pattern may also deserve the main screenshot.

Commit, push and open a pull request only when asked. The prototype stays in `patterns.local`.

**A release** happens only when asked. Raise the version in `Cargo.toml`, name the section in `CHANGELOG.md`, merge, and tag `v<version>`: GitHub then builds a private draft. Download that zip, run it with `drive.ps1 -Exe`, record a video with it, and publish only with the user's yes. The website in `site/` is put live on its own, after the release, so that it doesn't show what people can't download yet.

Afterwards, add what was learned to `recipes.md`. New ideas that come up on the way go in LUMEN-54, not into this pattern.

## 8. Clean up

Once the user has approved the finished pattern, list what can be made again:

```powershell
pwsh -NoProfile -File .claude/skills/new-visualizer/clean.ps1 patterns.local/<name>
```

It deletes nothing. Only builds and files with a name that the workbench gives can go. One still, the last clip and everything else stay, and the pictures, videos and sounds among them are listed by name. Show the user what would go, with the sizes and the names of the clips. **Nothing in there is in Git, so what is deleted is gone.** Only after their yes to that list, run it again with `-Delete`, which deletes exactly what was listed and skips what was changed since.
