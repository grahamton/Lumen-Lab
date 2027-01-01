# Lumen Lab

**Put on a song and play with the picture.** It melts, sparks, wiggles and drips along with the music.

Start from a pattern, a picture or a video. Mirror it, bend it into a tunnel, poke it with the mouse and let the kick drum mess with it. If you like what you see, save it. If you don't, press **Surprise me**.

You don't need any gear, any experience or any code. Got a projector? Even better, it can light up real objects too.

Lumen Lab is a free, open source Windows app for anyone who loves music and strange, pretty things. See it move at [lumenlab.rainbowfetch.com](https://lumenlab.rainbowfetch.com/).

![The live screen: glowing red, gold and violet strands on black in the middle, with patterns and music on the left, looks on the right and faders below](docs/images/live-screen.jpg)

[See it](#nine-patterns-that-hear-the-music) · [Install](#install) · [First five minutes](#first-five-minutes) · [Pattern files](#add-your-own-patterns) · [Projection mapping](#projection-mapping) · [Shortcuts](#keyboard-shortcuts) · [MIDI](#midi-controllers) · [Game controllers](#game-controllers) · [AI control](#control-it-from-an-ai-app) · [Troubleshooting](#troubleshooting) · [Build from source](#build-from-source) · [Collaborate](#collaborate)

## Nine patterns that hear the music

These don't just pulse along. Each one listens to the bass, mids and highs in its own way, and eight of them keep growing and changing for as long as you leave them on. These nine pictures are ready-made looks, one click each.

| | | |
|:---:|:---:|:---:|
| ![Winding channels of pink, blue, green and turquoise ink in black liquid](docs/images/ink-wells.jpg)<br>**Ink Wells** | ![An orange maze around a mound of black magnetic spikes](docs/images/black-crown.jpg)<br>**Black Crown** | ![Red oil full of small bubbles on cream, with green and purple edges](docs/images/oil-lamp.jpg)<br>**Oil Lamp** |
| ![Glowing threads trailing blue and violet veils on black](docs/images/long-exposure.jpg)<br>**Long Exposure** | ![A twisting tunnel of orange, red and purple frames](docs/images/night-train.jpg)<br>**Night Train** | ![A turquoise eight-sided maze around a black star](docs/images/magnet-garden.jpg)<br>**Magnet Garden** |
| ![Mirrored ink in yellow, orange, purple and blue, like a mask](docs/images/paintbox-masks.jpg)<br>**Paintbox Masks** | ![A red and pink kaleidoscope of bubbles and hearts](docs/images/rose-window.jpg)<br>**Rose Window** | ![Green and gold veils mirrored like the wings of a moth](docs/images/luna-moth.jpg)<br>**Luna Moth** |

- **Ink Channels**: wet, bright ink flowing through black liquid. Bass makes it swell and drip, mids stir the colors and highs make tiny bubbles sparkle. It has six palettes.
- **Ferrofluid**: black magnetic fluid in a maze that keeps growing. Bass swells the spikes, mids push rings through the maze and highs glint. Hold the mouse on the picture to pull it like a magnet.
- **Liquid Light**: dyed oil between glass plates, like a 1960s light show. The kick presses the oil flat, and it pulls into fingers when the plates lift.
- **Filament**: electric threads that leave silky trails, like a long exposure. The kick sweeps them from side to side, mids bring more of them and highs make them spark.
- **Ice Dye**: dye powder melting into a pile of ice, as in tie-dye. Colors run down the ice and mix, bass makes it heave and bleed, mids stir and highs glitter. Hold the mouse on the picture to melt it. Scales goes from glassy ice to rainbow scales.
- **Under the Bark**: turkey tail mushrooms that take over dead wood. Pale threads branch through the dark, banded fans open, dry up and crumble, and new ones grow somewhere else. Bass surges through the fans, mids send food along the threads and make them fork, and highs spark at their tips. Ruffles goes from smooth, round fans to curled ones that look like moth wings.
- **Poi Flowers**: glowing balls swung in the dark, with trails of light that draw flowers. The kick throws them, mids open the flowers and highs make them flash. One person can dance alone, or up to five can circle each other.
- **Whip Dance**: two whips of glowing strands that leave their light in the air. The kick throws them, mids open the bundles and highs flick the tips. A box holds them, and it can shrink and grow with the music.
- **Gates**: an endless twisting tunnel of frames that moves with the music.

One fader, three kinds of Ice Dye:

| Scales at 0 | Scales at 50 | Scales at 100 |
|:---:|:---:|:---:|
| ![Smooth, glassy ice in green, yellow and red with blue powder on it](docs/images/ice-dye-glassy.jpg)<br>**Glassy ice** | ![Wet, half scaly ice in green, pink and yellow](docs/images/ice-dye-mixed.jpg)<br>**A bit of both** | ![Bumpy, shiny skin in green, yellow, red and blue](docs/images/ice-dye-rainbow-scales.jpg)<br>**Rainbow scales** |

And three kinds of Under the Bark:

| Ruffles at 0 | Ruffles at 50 | Ruffles at 100 |
|:---:|:---:|:---:|
| ![Round, smooth mushroom fans with blue, gold and brown bands on dark wood, with pale threads between them](docs/images/under-the-bark-smooth.jpg)<br>**Smooth fans** | ![The same fans with wavy rims](docs/images/under-the-bark-wavy.jpg)<br>**Wavy rims** | ![The same fans, curled and split like the wings of moths](docs/images/under-the-bark-moth-wings.jpg)<br>**Moth wings** |

And three lengths of trail in Poi Flowers:

| Trail at 0 | Trail at 50 | Trail at 100 |
|:---:|:---:|:---:|
| ![Six glowing balls with short tails of light on black](docs/images/poi-flowers-short.jpg)<br>**Comet tails** | ![The same balls with ribbons of light in rainbow colors that curl into loops](docs/images/poi-flowers-middle.jpg)<br>**Ribbons** | ![Long ribbons of light in rainbow colors that draw whole flowers](docs/images/poi-flowers-long.jpg)<br>**Full flowers** |

The same three places of Trail in Whip Dance:

| Trail at 0 | Trail at 50 | Trail at 100 |
|:---:|:---:|:---:|
| ![Two bundles of thin glowing strands on black, one blue and one pink](docs/images/whip-dance-short.jpg)<br>**Bare strands** | ![The same strands with their light spun around them, inside a box](docs/images/whip-dance-middle.jpg)<br>**Sweeps** | ![Light in all colors that fills the whole box](docs/images/whip-dance-long.jpg)<br>**Full of light** |

Six simpler patterns are there to build on too: Spiral, Cells, Grid, Lava, Plasma and Fractal. Or start from your own picture or video.

Poi Flowers and Whip Dance come with four ready-made looks: **Solo Flower**, **Daylight Whip**, **Pencil Whip** and **Snowflake Whip**.

## Install

You need a Windows PC. Mac and Linux aren't supported yet.

1. Download [`lumenlab-windows.zip`](https://github.com/grahamton/Lumen-Lab/releases/latest/download/lumenlab-windows.zip), the newest version. Older ones are on the [releases page](https://github.com/grahamton/Lumen-Lab/releases).
2. Unzip it and run `lumenlab.exe`. The app isn't signed, so Windows may ask you to confirm the first time.

Keep `ffmpeg.exe` and `ffprobe.exe` next to `lumenlab.exe`. They play and record video.

This page describes the newest code, which can be ahead of the latest download. The [changelog](CHANGELOG.md) lists what is still unreleased, and you can [build it yourself](#build-from-source) to try it now.

## First five minutes

![The live screen: mirrored, bright ink in the middle and the Paintbox Masks look chosen on the right](docs/images/live-screen-paintbox.jpg)

1. **Pick a look.** Click one of the ready-made looks on the right, or press **Surprise me**. You can also drop a picture or video on the window.
2. **Shape it.** Move the faders under the picture, or drag the handles on the picture itself. Double-click a fader to reset it.
3. **Add music.** In **Music**, choose **Mic** for the microphone or **Computer** for whatever this computer is playing.
4. **Make it move.** Press **+ Move** under a fader and choose what drives it: the kick, bass, mids, highs, or a steady spin.
5. **Keep it.** Press `S` to save the look and `R` to record a video.

Point at any control and the line at the bottom of the window says what it does. The [dictionary](docs/dictionary.md) has every part of the app on one page.

## What you can do

**Shape the picture**
- Fold it into a kaleidoscope or mirror it
- Bend it into a tunnel or a vortex
- Repeat it as a seamless tile for prints
- Finish it with glow, color split, film grain, edges or fewer colors

**Play it live**
- Change looks at once, or glide into the next one over 4, 8 or 16 beats
- Tap along with a song to set the tempo
- Choose how hard the bass, mids and highs push, with the Bass, Mids and Highs sliders in **Music**
- Add new patterns from files, and pass them on
- Link the knobs of a MIDI controller to any fader, or use an Xbox or PlayStation controller
- Freeze the picture or black it out with one key
- Take back up to 20 steps

**Get it out**
- Show it fullscreen on a projector
- Record MP4 video, or export a 4K PNG for print
- Save projects to files. Your work is also saved as you go

## Add your own patterns

A pattern file is a whole pattern in one file, ending in `.lumenpattern`, with its faders and looks. You can add one that somebody made, without a new version of the app.

1. Click **Pattern files** at the top of **Source**.
2. Press **Add pattern**, or drop the file on the window.
3. Wait while Lumen Lab checks it, which can take a minute or two. Then pick it under **My patterns** in Source. Its looks are under **From my patterns** in Looks.

A file with a mistake is refused, with the reason. A pattern that flashes a lot or may be slow comes with a warning. A project doesn't carry pattern files, so send them along with it.

![Glossy, see-through goo in red, amber and smoky brown on dark skin, throwing out arms and droplets](docs/images/dew.jpg)

This is **Dew**, one of three pattern files to try in [`examples/patterns`](examples/patterns).

Want to make one? Read [how to make a pattern file](docs/pattern-files.md). If you use Claude Code, the `new-visualizer` skill in this repository is an optional way to make one from your photos or ideas.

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

## MIDI controllers

Link a knob, slider or pad on your controller to a fader in the app:

1. Plug in the controller. Lumen Lab finds it by itself.
2. Click the **MIDI learn** button in the top bar, the one with the small keyboard.
3. Click a fader, then turn the knob you want for it. Repeat for the next one.
4. Press **Done** or `Esc`.

Link a pad to **Tap** to tap the tempo from your controller. To remove a link, right-click the fader while MIDI learn is on. Your links are still there the next time you open the app.

## Game controllers

Plug in an Xbox or PlayStation controller and it works right away. The buttons can't be changed yet.

| Xbox | PlayStation | What it does |
|------|-------------|--------------|
| Left stick | Left stick | Move the picture |
| Right stick | Right stick | Left and right to turn, up and down to zoom |
| `LT` | `L2` | Wobble while you squeeze it, then back to where it was |
| `RT` | `R2` | Zoom punch: squeeze it on the beat, and it springs back when you let go |
| `A` | Cross | A hit, like a kick drum for the picture. It also works without music |
| `B` | Circle | Undo |
| `LB` / `RB` | `L1` / `R1` | Previous / next pattern |
| D-pad | D-pad | Change the kind of mirror |
| Click the right stick | Click the right stick | Mirror on or off |
| `X` | Square | Flip colors |
| `Y` | Triangle | Surprise me |
| Menu | Options | Freeze the picture, or let it go on |
| View | Share or Create | Save this look |

The hit shows best with a pattern that hears the music, or with a setting that moves with the kick or the bass.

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

## Troubleshooting

**The picture doesn't react to the music.** Look at the status in the **Music** panel:

| It says | Try this |
|---------|----------|
| Off | Choose **Mic** or **Computer** |
| silent or very quiet | Turn the music up. Lumen Lab listens to the default microphone or speakers in Windows, so check that those are the ones you use |
| no device | Connect a microphone or speakers and make them the default in the Windows sound settings, then choose **Mic** or **Computer** again |
| blocked | Allow desktop apps to use the microphone, in the Windows privacy settings |

If it says hearing and nothing moves, raise **Hit strength**, check that the **Bass**, **Mids** and **Highs** sliders in **Music** are not at 0, pick one of the nine patterns that hear the music, or press **+ Move** under a fader.

**The projector isn't in the list.** Press `Windows+P` and choose **Extend**. Then press the refresh button next to **Projector display** in **Output**, and pick the projector.

**The picture is black or stands still.** Check **Blackout** (`B`) and **Freeze** (`Space`) in the top bar.

**A video won't play, or recording won't start.** Keep `ffmpeg.exe` and `ffprobe.exe` in the same folder as `lumenlab.exe`. If you moved the app, move all three.

**A look says it needs a pattern.** Open **Pattern files** and add that file, or turn it on. A pattern is off if Lumen Lab stopped while it was on.

**A note says looks use a pattern this version doesn't have.** They come from a newer version. The rest of your looks open as usual.

**Going back to version 2.3.0 or older.** Copy `lumen-storage.json` from `%APPDATA%\LumenLab` to a safe place first. Those versions can't read looks with Poi Flowers or Whip Dance. They then start fresh and replace all your saved looks.

**Your saved looks could not be opened.** Lumen Lab starts fresh and keeps a copy of the old file, named `lumen-storage.old-1.json`, next to your settings in `%APPDATA%\LumenLab`.

**A picture or video is missing from a project.** Projects link to your files and don't copy them. Put the file back where it was, or add it again.

**Where are my recordings?** In your Videos folder, with names that start with `LumenLab_Rec`.

Still stuck? [Open an issue](https://github.com/grahamton/Lumen-Lab/issues) and say what you did and what you saw.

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
- **Put it on at a party.** Or play a set with it. Tell me what people loved, and what slowed you down.
- **Print with it.** Textile artists and screen printers, show me what you made and what the export lacked.
- **Make a pattern.** A [pattern file](docs/pattern-files.md) is a shader written in WGSL, and you don't need to change the app to share one.
- **Bring it to Mac or Linux.** Neither has been tested yet.

Say hello, ask a question or show what you made in [Discussions](https://github.com/grahamton/Lumen-Lab/discussions). Found a bug? [Open an issue](https://github.com/grahamton/Lumen-Lab/issues). For any change bigger than a small fix, please open one before you start, so we can agree on it and nobody's work is wasted. Changes you send are shared under the same license as the app.

You are welcome to fork it and build on it. If you release your own version, please give it its own name and look, say that it is based on Lumen Lab and link back here, so people know which one is which.

## License

Copyright © 2025-2026 rainbowfetch

Lumen Lab is free software under the [GNU GPLv3](LICENSE). You can use, change and share it. If you share a version of it, changed or not, you have to pass on its source code under the same license and keep the copyright notices.

Scan decoding follows [MapMap](https://github.com/mapmapteam/mapmap) (GPL-3.0). Windows releases include [FFmpeg](https://ffmpeg.org), and Microsoft's [DirectX Shader Compiler](https://github.com/microsoft/DirectXShaderCompiler), each under its own license in the zip.
