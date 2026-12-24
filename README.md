# Lumen Lab

Lumen Lab makes live, music-reactive visuals and projects them onto real things: a wall, a tree, an old hutch. Start from a pattern, a picture or a video, bend it into something new, then fit it to whatever is in front of your projector.

It is a native Windows app, built in Rust, for VJs, projection artists, textile artists and screen printers.

## Install

1. Download `lumenlab-windows.zip` from the [releases page](https://github.com/grahamton/Lumen-Lab/releases) (version 2.0.0 or later).
2. Unzip it and run `lumenlab.exe`. The app isn't signed, so Windows may ask you to confirm the first time.

Keep `ffmpeg.exe` and `ffprobe.exe` next to `lumenlab.exe`. They play and record video.

## Quick start

1. Pick a pattern, drop a picture or video on the window, or press **Surprise me**.
2. Shape it with Mirror, Bend, Repeat, Color and Finish. Double-click any slider to reset it.
3. In **Music**, choose Mic or Computer, for the microphone or the sound this computer is playing.
4. Press `S` to save a look you like, and `R` to record.

## What it does

**Visuals**
- Ten patterns: Spiral, Cells, Grid, Lava, Plasma, Fractal, and Gates, Liquid Light, Ferrofluid and Ferro Ink, which move with the music themselves, or your own pictures and videos
- Ferrofluid is alive: it keeps growing, and you can pull it with the mouse like a magnet
- Kaleidoscope and mirror folds, Tunnel and Vortex bends, and seamless tiling for prints
- Glow, color split, film grain, edges, color grading and fewer colors

**Live control**
- Bass, mids and highs drive the picture
- MIDI learn: pick a slider, turn a knob, and they're linked
- Tap tempo: tap along with a song, and a light in the top bar shows the beat
- Xbox and PlayStation controllers
- Saved looks to recall or animate between, and 20 steps of undo

**Output**
- A fullscreen projector window
- MP4 recording and 4K PNG stills
- Project files to save and load. Your work is also saved automatically

## Projection mapping

Everything here is in the **Output** tab.

1. Connect the projector and press **Open output window**.
2. Use **Line up** to drag the four corners until the picture fits.
3. Add shapes over the objects you want to light. Each shape can show its own look, picture or video, and can pulse with the bass, mids or highs.

### Scan the scene with a camera

A webcam can show Lumen Lab the scene from the projector's point of view, so you can place shapes on the real objects instead of guessing.

1. Point the projector and a webcam at the scene, and dim the room.
2. Press **Scan scene with camera** and keep everything still while the stripes play.
3. The scene appears behind your shapes, ready to trace.

With the camera beside the projector, the scan also finds rough depth, and **Sweep through depth** moves light through the room from back to front.

Scan pictures stay in memory unless you press **Save scan pictures**.

### Masks

A mask limits a shape to one object. Click an object in the scan and the mask follows its edges, pick everything of one color, or paint it with a brush.

## MCP server

MCP clients on the same computer, such as Claude Code, can control Lumen Lab over [MCP](https://modelcontextprotocol.io). You can design looks by talking, with no projector: ask for "slow, deep blue, breathing with the bass", let the client look at the result and adjust it, then have it save the look with a name. With a scan of your room it can also light real objects.

A client can:

- change the main visual, and make settings move with Hit, Spin and Drift
- list your looks, load one, save the current one and rename a saved one. It cannot replace or delete a look
- take back its own changes to the main visual, never yours
- change shapes, masks and music settings, and add a picture or video

1. Click **MCP** in the top bar and turn on **Enable MCP server**.
2. Connect your client to `http://127.0.0.1:47810/mcp`. For Claude Code:

   ```bash
   claude mcp add --transport http --scope user lumenlab http://127.0.0.1:47810/mcp
   ```

This is off by default. Images may be sent to the AI provider of the client, so sharing them has two more switches, and both turn themselves off every time the app starts:

- **Share live output**: the main visual by itself, including your own pictures or videos if the look shows them.
- **Share room and scan images**: the scan, what each shape lights, and the whole projector picture. A file that a client added itself needs this one too.

The MCP panel also shows the last request, so you can see what a client just did.

Hit movers only move while music is on. Asked to, a client can turn on listening to what this computer plays, never the microphone.

## Keyboard shortcuts

| Key | Action |
|-----|--------|
| `Space` | Freeze or resume |
| `S` | Save this look |
| `R` | Start or stop recording |
| `B` | Blackout |
| `T` | Tap along to set the tempo |
| `Shift+T` | This is beat one |
| `F` | Fullscreen |
| `H` or `Tab` | Hide or show the panels |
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

The app uses DirectX 12 on Windows. For testing, `--force-vulkan` and `--force-gl` select another graphics backend.

| Crate | What's in it |
|-------|--------------|
| [`lumenlab-core`](crates/lumenlab-core) | App state, undo, looks, projection math, masks, saving |
| [`lumenlab-gpu`](crates/lumenlab-gpu) | Rendering and shaders (`wgpu`), 4K export |
| [`lumenlab-io`](crates/lumenlab-io) | Audio, MIDI, controllers, media, video recording |
| [`lumenlab-ui`](crates/lumenlab-ui) | Panels, controls and editors (`gpui-kit`) |
| [`lumenlab-app`](crates/lumenlab-app) | The `lumenlab` program: windows, frame loop, MCP server |

See [CHANGELOG.md](CHANGELOG.md) for what's new and [ROADMAP.md](ROADMAP.md) for what could come next.

## License

[GNU GPLv3](LICENSE). Scan decoding follows [MapMap](https://github.com/mapmapteam/mapmap) (GPL-3.0). Windows releases include [FFmpeg](https://ffmpeg.org), under its own license in the zip.
