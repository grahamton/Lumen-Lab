# Lumen Lab

**Live visuals that move with your music, projected onto real things.** A wall, a tree, an old hutch.

Start from a pattern, a picture or a video. Bend it into something new, let the music drive it, then fit it to whatever is in front of your projector. You don't need a projector to play with it, and you don't need to write any code.

Lumen Lab is a free, open source Windows app for VJs, projection artists, textile artists and screen printers. See it move at [lumenlab.rainbowfetch.com](https://lumenlab.rainbowfetch.com/).

![The live screen: mirrored, bright ink in the middle, with patterns and music on the left, ready-made looks on the right and faders below](docs/images/live-screen.jpg)

[See it](#five-patterns-that-hear-the-music) · [Install](#install) · [First five minutes](#first-five-minutes) · [Projection mapping](#projection-mapping) · [Shortcuts](#keyboard-shortcuts) · [AI control](#control-it-from-an-ai-app) · [Build from source](#build-from-source) · [Collaborate](#collaborate)

## Five patterns that hear the music

These don't just pulse along. Each one listens to the bass, mids and highs in its own way, and four of them keep growing and changing for as long as you leave them on. These nine pictures are ready-made looks, one click each.

| | | |
|:---:|:---:|:---:|
| ![Winding channels of pink, blue, green and turquoise ink in black liquid](docs/images/ink-wells.jpg)<br>**Ink Wells** | ![An orange maze around a mound of black magnetic spikes](docs/images/black-crown.jpg)<br>**Black Crown** | ![Red oil full of small bubbles on cream, with green and purple edges](docs/images/oil-lamp.jpg)<br>**Oil Lamp** |
| ![Glowing threads trailing blue and violet veils on black](docs/images/long-exposure.jpg)<br>**Long Exposure** | ![A twisting tunnel of orange, red and purple frames](docs/images/night-train.jpg)<br>**Night Train** | ![A turquoise eight-sided maze around a black star](docs/images/magnet-garden.jpg)<br>**Magnet Garden** |
| ![Mirrored ink in yellow, orange, purple and blue, like a mask](docs/images/paintbox-masks.jpg)<br>**Paintbox Masks** | ![A red and pink kaleidoscope of bubbles and hearts](docs/images/rose-window.jpg)<br>**Rose Window** | ![Green and gold veils mirrored like the wings of a moth](docs/images/luna-moth.jpg)<br>**Luna Moth** |

- **Ink Channels**: wet, bright ink flowing through black liquid. Bass makes it swell and drip, mids stir the colors and highs make tiny bubbles sparkle. It has six palettes.
- **Ferrofluid**: black magnetic fluid in a maze that keeps growing. Bass swells the spikes, mids push rings through the maze and highs glint. Hold the mouse on the picture to pull it like a magnet.
- **Liquid Light**: dyed oil between glass plates, like a 1960s light show. Bass presses the oil flat, and it pulls into fingers when the plates lift.
- **Filament**: electric threads that leave silky trails, like a long exposure. Bass sweeps them from side to side, mids bring more of them and highs make them spark.
- **Gates**: an endless twisting tunnel of frames that moves with the music.

Six simpler patterns are there to build on too: Spiral, Cells, Grid, Lava, Plasma and Fractal. Or start from your own picture or video.

## Install

You need a Windows PC. Mac and Linux aren't supported yet.

1. Download [`lumenlab-windows.zip`](https://github.com/grahamton/Lumen-Lab/releases/latest/download/lumenlab-windows.zip), the newest version. Older ones are on the [releases page](https://github.com/grahamton/Lumen-Lab/releases).
2. Unzip it and run `lumenlab.exe`. The app isn't signed, so Windows may ask you to confirm the first time.

Keep `ffmpeg.exe` and `ffprobe.exe` next to `lumenlab.exe`. They play and record video.

This page describes the newest code, which can be ahead of the latest download. The [changelog](CHANGELOG.md) lists what is still unreleased, and you can [build it yourself](#build-from-source) to try it now.

## First five minutes

1. **Pick a look.** Click one of the ready-made looks on the right, or press **Surprise me**. You can also drop a picture or video on the window.
2. **Shape it.** Move the faders under the picture, or drag the handles on the picture itself. Double-click a fader to reset it.
3. **Add music.** In **Music**, choose **Mic** for the microphone or **Computer** for whatever this computer is playing.
4. **Make it move.** Press **+ Move** under a fader and choose what drives it: the kick, bass, mids, highs, or a steady spin.
5. **Keep it.** Press `S` to save the look and `R` to record a video.

Point at any control and the line at the bottom of the window says what it does.

## What you can do

**Shape the picture**
- Fold it into a kaleidoscope or mirror it
- Bend it into a tunnel or a vortex
- Repeat it as a seamless tile for prints
- Finish it with glow, color split, film grain, edges or fewer colors

**Play it live**
- Change looks at once, or glide into the next one over 4, 8 or 16 beats
- Tap along with a song to set the tempo
- Link the knobs of a MIDI controller to any fader, or use an Xbox or PlayStation controller
- Freeze the picture or black it out with one key
- Take back up to 20 steps

**Get it out**
- Show it fullscreen on a projector
- Record MP4 video, or export a 4K PNG for print
- Save projects to files. Your work is also saved as you go

## Projection mapping

Everything here is in the **Output** panel. Open it with **Output** in the top bar.

1. Connect the projector and press **Open output window**.
2. Press **Line up** and drag the four corners until the picture fits.
3. Under **Mapped shapes**, add a shape over each object you want to light. Each shape can show its own look, picture or video, and pulse with the music.

### Scan the scene with a camera

A webcam can show you the scene from the projector's point of view, so you place shapes on the real objects instead of guessing.

1. Point the projector and a webcam at the scene, and dim the room.
2. Press **Scan scene with camera** and keep everything still while the stripes play.
3. The scene appears behind your shapes, ready to trace.

With the camera beside the projector, the scan also finds rough depth, and **Sweep through depth** moves light through the room from back to front.

Scan pictures stay in memory unless you press **Save scan pictures**.

### Masks

A mask keeps the light on one object. Click an object in the scan and the mask follows its edges, pick everything of one color, or paint it with a brush.

## Keyboard shortcuts

| Key | Action |
|-----|--------|
| `Space` | Freeze or resume |
| `B` | Blackout |
| `S` | Save this look |
| `R` | Start or stop recording |
| `T` | Tap along to set the tempo |
| `Shift+T` | This is beat one |
| `F` | Fullscreen |
| `H` or `Tab` | Hide or show the panels |
| `L` | Choose which panels are open |
| `P` / `Shift+P` | Change the test pattern mode / style |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `?` | Help |
| `Esc` | Close or cancel |

While lining up the projector:

| Key | Action |
|-----|--------|
| `1` to `4`, `Tab` | Choose a corner |
| Arrow keys | Nudge it (hold `Shift` for bigger steps) |
| `G` | Alignment grid |

## Control it from an AI app

AI apps on the same computer, such as Claude Code, can control Lumen Lab over [MCP](https://modelcontextprotocol.io). Ask for "slow, deep blue, breathing with the bass" and the AI app can build that look, check the result, adjust it and save it with a name. With a scan of your room, it can also light real objects.

This is off until you turn it on:

1. Click **MCP** in the top bar and turn on **Enable MCP server**.
2. Connect your AI app to `http://127.0.0.1:47810/mcp`. For Claude Code:

   ```bash
   claude mcp add --transport http --scope user lumenlab http://127.0.0.1:47810/mcp
   ```

3. To let it check its own work, turn on **Share live output** in the same panel.

You can also ask “What would this fader do if I switched from Filament to Oil Lamp?” The AI app can use `describe_controls` to inspect a look without loading it or requesting a picture. The same fader controls Silk in Filament and Bubbles in Oil Lamp.

If an AI app changes a shape’s look and opacity together in one `set_shape` call, press **Ctrl+Z** once to undo both. Mask edits have their own undo.

While you blend to another look over a few beats, an AI app has to wait before it changes or saves a look. It also leaves a shape look alone while you have it open.

**What it can change:** the main visual, shapes, masks and music settings. It can load, save and rename looks, and add a picture or video. It can't replace or delete a look, and it can take back only its own changes to the main visual, never yours. If you ask, it can turn on listening to what this computer plays, but never the microphone.

**What it can see:** no pictures, unless you allow it. Pictures may be sent to the company behind the AI app, so there are two separate switches, and both turn themselves off every time Lumen Lab starts:

- **Share live output**: the main visual by itself, including your own pictures or videos if the look shows them.
- **Share room and scan images**: the scan, what each shape lights, and the whole projector picture. A file that the AI app added itself needs this one too.

The MCP panel also shows the last request, so you can see what an AI app just did.

## Build from source

You need [Rust](https://rustup.rs) and, for video, [FFmpeg](https://ffmpeg.org/download.html) on your `PATH`.

```bash
cargo run --release -p lumenlab-app
```

Before sending a change, run what CI runs:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The app uses DirectX 12. For testing, `--force-vulkan` and `--force-gl` select another graphics backend.

| Crate | What's in it |
|-------|--------------|
| [`lumenlab-core`](crates/lumenlab-core) | App state, undo, looks, projection math, masks, saving |
| [`lumenlab-gpu`](crates/lumenlab-gpu) | Rendering and shaders (`wgpu`), 4K export |
| [`lumenlab-io`](crates/lumenlab-io) | Audio, MIDI, controllers, media, video recording |
| [`lumenlab-ui`](crates/lumenlab-ui) | Panels, controls and editors (`gpui-kit`) |
| [`lumenlab-app`](crates/lumenlab-app) | The `lumenlab` program: windows, frame loop, MCP server |

The [roadmap](ROADMAP.md) shows what could come next.

## Collaborate

Lumen Lab is made by one person, and I would love company. You don't have to write code. These would help most right now:

- **Try it on a real projector.** I don't have one at the moment, so mapping, scanning and 4K speed need your eyes. Tell me what you pointed it at and what went wrong.
- **Play a set with it.** VJs, tell me what slowed you down or was missing.
- **Print with it.** Textile artists and screen printers, show me what you made and what the export lacked.
- **Make a pattern.** The five that hear the music are shaders written in WGSL, and there is room for more.
- **Bring it to Mac or Linux.** Neither has been tested yet.

Say hello, ask a question or show what you made in [Discussions](https://github.com/grahamton/Lumen-Lab/discussions). Found a bug? [Open an issue](https://github.com/grahamton/Lumen-Lab/issues). For any change bigger than a small fix, please open one before you start, so we can agree on it and nobody's work is wasted. Changes you send are shared under the same license as the app.

You are welcome to fork it and build on it. If you release your own version, please give it its own name and look, say that it is based on Lumen Lab and link back here, so people know which one is which.

## License

Copyright © 2025-2026 rainbowfetch

Lumen Lab is free software under the [GNU GPLv3](LICENSE). You can use, change and share it. If you share a version of it, changed or not, you have to pass on its source code under the same license and keep the copyright notices.

Scan decoding follows [MapMap](https://github.com/mapmapteam/mapmap) (GPL-3.0). Windows releases include [FFmpeg](https://ffmpeg.org), under its own license in the zip.
