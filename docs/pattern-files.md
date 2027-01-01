# Pattern files

A **pattern file** is a whole pattern in one small text file, ending in `.lumenpattern`. Add it to Lumen Lab and it works like any other pattern, with its own faders and looks. You can send it to a friend, and you can make your own.

[Using them](#using-pattern-files) · [Make your first one](#make-your-first-one) · [The format](#the-format) · [The shader](#what-the-shader-can-use) · [Testing](#testing-and-fixing) · [Limits](#what-does-not-fit-in-a-file-yet) · [With Claude Code](#optional-make-one-with-claude-code) · [Safety](#safety)

Want something to try right away? [`examples/patterns`](../examples/patterns) has three. Open one on GitHub, press the download button (**Download raw file**), and drop it on the window.

![Glossy, see-through goo in red, amber and smoky brown on dark skin, throwing out arms and droplets](images/dew.jpg)

| File | What it is |
|---|---|
| [`dew.lumenpattern`](../examples/patterns/dew.lumenpattern) | Dew, in the picture above: living goo that bursts and throws droplets with the music. The largest of the three, and it has a memory |
| [`silk-folds.lumenpattern`](../examples/patterns/silk-folds.lumenpattern) | Dyed silk in slow folds that hear the music. The easiest to learn from |
| [`ink-drops.lumenpattern`](../examples/patterns/ink-drops.lumenpattern) | Drops of ink that swirl in dark water. It has a memory |

## Using pattern files

You don't need to write any code for this part. Do read [Safety](#safety) once: only add files from people you trust.

### Add one

1. In **Source**, click **Pattern files**.
2. Click **Add pattern** and pick the file. Or just drop the file on the window. You can do several at once.
3. Wait while it says **Checking**. This can take a minute or two.

When it passes, you see "Added ... to My patterns". Lumen Lab keeps its own copy, so you can move or delete the file you added.

### Where it shows up

| What | Where |
|---|---|
| The pattern | **Source**, at the top, under **My patterns** |
| Its faders | **Pattern**, with Complexity, the second fader and Pattern speed |
| Its looks, if it has any | **Looks**, under **From my patterns** |

Its faders work like all others: hover to read what one does, and use **+ Move** to make it move by itself. Mirror, Bend, Color, Finish and the rest work on it too. Press **S** to save a look of your own.

Some patterns hear the music by themselves. Then the Music panel says "the pattern" beside Kick, Bass, Mids or Highs.

### Pass one on

In **Pattern files**, click the folder button on its row and send that file.

Your projects and saved looks do **not** contain the pattern file. If you share a project that uses one, send the file too. Older versions of Lumen Lab can't use pattern files.

### Update one

Add the new file the same way. A file with the same id takes the place of the old one, and your looks use the new one. Lumen Lab does not compare version numbers, so adding an older file puts the older one back.

### Remove one

Click the bin button on its row, then **Click again**. Looks that use the pattern stay, and work again when you add the file again.

The copy is moved, not deleted. It is in the `removed` folder inside `%APPDATA%\LumenLab\patterns` (paste that into the address bar of File Explorer).

### A missing pattern

If a look needs a pattern you don't have, the picture says **This look needs the pattern ...**. Add the file, turn it on, or pick another look.

### A pattern that was turned off

If Lumen Lab stops without closing normally while a pattern from a file is on screen, that pattern is off at the next start. This also happens after a power cut, or if you end the app in Task Manager, so it is not always the pattern's fault. In **Pattern files**, click **Turn on** to check it and use it again.

### The check, and what it tells you

Before a new or changed file is used, Lumen Lab tries it out in a separate process: it draws it with everything low, in the middle and high, quiet and loud, and plays it a short pretend song.

If it does not work, it is not added, and the panel says why. **Check again** tries a file that is already in the list once more.

A pattern that works can still come with one of these warnings:

| Warning | What it means |
|---|---|
| **Flashes fast over much of the picture. That can cause seizures.** | More than 3 flashes a second over more than a quarter of the picture. Don't use it where people may be sensitive to flashing |
| **Stayed black in the check.** | Nothing was to be seen. It may need a certain fader setting, or it is broken |
| **Slow. The picture may stutter.** | One picture at 1080p took more than 12 milliseconds on your computer |

No warning does **not** prove that a pattern never flashes. See [Safety](#safety).

## Make your first one

You need Notepad or any plain text editor.

**1.** Copy this into a new file.

```wgsl
/*{
  "lumenPattern": 1,
  "id": "7c1e5a93d40b28f6",
  "name": "Pond Rings",
  "faders": [
    { "name": "Rings", "help": "Few wide ones or many thin ones.", "default": 40 }
  ]
}*/
fn pattern(p: vec2<f32>) -> vec3<f32> {
    // How far this place is from the middle.
    let far = length(p - vec2<f32>(0.5, 0.5));
    // Rings that travel outward.
    let many = 10.0 + 60.0 * fader(1);
    let wave = 0.5 + 0.5 * sin(far * many - u.gen_time * 2.0);
    let ring = pow(wave, 4.0);
    // Dark water, lit rings that fade with distance. The kick makes them brighter.
    let water = vec3<f32>(0.01, 0.04, 0.09);
    let light = vec3<f32>(0.2, 0.7, 0.8);
    return water + light * ring * exp(-2.0 * far) * (1.0 + kick());
}
```

**2.** Give it an id of its own. Open PowerShell, paste this line, and put the 16 characters it prints in the place of the `id`:

```powershell
-join (1..16 | ForEach-Object { '{0:x}' -f (Get-Random -Maximum 16) })
```

**3.** Save it as `pond-rings.lumenpattern`. In Notepad, set **Save as type** to **All files**, so that it does not end in `.txt`.

**4.** Drop it on the Lumen Lab window, and pick **Pond Rings** under **My patterns**.

**5.** Now change something. In the file, try one of these:

| Change | What happens |
|---|---|
| `vec3<f32>(0.2, 0.7, 0.8)` to `vec3<f32>(1.0, 0.4, 0.1)` | Amber rings (the numbers are red, green, blue) |
| `u.gen_time * 2.0` to `u.gen_time * 6.0` | Faster rings |
| `pow(wave, 4.0)` to `pow(wave, 20.0)` | Thinner lines |
| `(1.0 + kick())` to `(1.0 + 2.0 * lows())` | The bass lights it up |

**6.** Save, and drop the file on the window again. It says "Updated Pond Rings". If there is a mistake, it says which line, and the old one stays.

## The format

One UTF-8 text file of at most 256 KB, in two parts:

1. A comment at the very top, `/*{ ... }*/`, with a description in JSON.
2. Below it, the shader in WGSL, the language of the graphics card.

JSON is strict: names in double quotes, commas between entries, no comma after the last one, no comments. The top comment can't contain `/*` or `*/`.

| Field | Needed | What it is | Limit |
|---|---|---|---|
| `lumenPattern` | Yes | The kind of file. Always `1` | |
| `id` | Yes | What tells your pattern apart from all others | 16 characters from 0 to 9 and a to f, not all zeros |
| `name` | Yes | The name in Source | 30 letters. Up to 14 fit on a half width button |
| `version` | No | A whole number for you. Raise it when you pass on a change | Starts at 1 |
| `author` | No | Your name, as others will read it | Cut off after 80 letters |
| `license` | No | How others may use it, such as `CC0` | |
| `detail` | No | `name` and `help` for the second fader | As for faders |
| `faders` | No | Your own faders, each with `name`, `help` and `default` | 16 faders. Name 30 letters, help 240, one line. Default 0 to 100 (50 if left out) |
| `memory` | No | For a pattern that remembers, see [Memory](#memory) | |
| `looks` | No | Looks that come with the pattern | 16 looks. Name 60 letters |

A field that is not in this table is refused.

### Never change these after sharing

- **The `id`.** Saved looks find the pattern by it. A new pattern needs a new id, also when it began as a copy of another one.
- **The order of the faders.** Looks store fader values by number. Never remove one or move one. Only add new ones at the end.

Also keep what each fader does, or old looks will look different.

### Looks

Each look has a `name` and a `state`. The state only needs what differs from the defaults.

| In `state` | What it sets |
|---|---|
| `generator.param1` | Complexity, 0 to 100 |
| `generator.param2` | The second fader |
| `generator.param3` | Pattern speed |
| `generator.own` | Your faders, in order, such as `[70, 20]`. Those you leave out are at their defaults |
| `movers` | What moves. **Leave it out** and the look gets gentle music movement: Zoom on the bass, Complexity on the mids and Glow on the highs. Write `"movers": {}` for none |

A misspelled name inside `state` is silently ignored, so check that the look does what you meant.

A mover looks like this. `part` is `kick`, `bass`, `mids` or `highs`:

```json
"movers": {
  "generator.own1": { "type": "hit", "part": "bass", "amount": 25 },
  "transforms.rotation": { "type": "spin", "speed": 3 }
}
```

The easiest way to get the colors, mirrors and movers of a look right:

1. Set the picture up in the app and press **S**.
2. In **Looks**, click **Save project**.
3. Open that file in a text editor, and find your look under `snapshots`.
4. Copy the parts you want into `state`, such as `symmetry`, `color`, `effects`, `movers` and `generator`. Leave out `id`, `name`, `media`, `activeMediaId`, and inside `generator` also `type` and `patternFile`.

If your look has no `own` inside `generator`, all your faders were at 50. Then write that out yourself, one 50 for each of your faders, such as `"own": [50, 50]` for two. Without it, the look opens with the defaults from your file instead.

## What the shader can use

You write one function. It is called for every pixel, gets a place, and gives back a color:

```wgsl
fn pattern(p: vec2<f32>) -> vec3<f32>
```

`p` is the place. The picture is 1 high, its middle is at 0.5, 0.5, and up is positive. The color is red, green and blue, normally 0 to 1.

| Name | What it gives |
|---|---|
| `u.gen_time` | Seconds, with Pattern speed already in them |
| `complexity()`, `detail()` | The first and second fader, 0 to 1 |
| `fader(1)` to `fader(16)` | Your own faders, 0 to 1 |
| `kick()` | The drum hit, 0 to 1 |
| `lows()`, `mids()`, `highs()` | Bass (with the kick in it), mids and highs, 0 to 1 |
| `pixel_size()` | How big a pixel is in `p`, for clean edges |
| `u.resolution` | The size of the picture in pixels |
| `grain_noise(p, seed)` | Soft noise, -1 to 1 |
| `grain_cell(cell, seed)` | One random value for a whole number cell, -1 to 1 |
| `cell_random(cell, seed)` | Two random values for a cell, 0 to 1 |
| `PI` | 3.14159... |

`cell` is a `vec2<i32>` and `seed` is a whole number. Use these for randomness, as they give the same result on every graphics card.

Some rules:

- You can write as many functions of your own as you like.
- Don't use `@`, and don't give your own things the names above.
- Every loop needs a fixed end.
- Don't multiply by Pattern speed. It is already in the time.
- Glow, color changes, mirrors and movers are the job of the app. Leave them out.

### Music

Use `kick()`, `lows()`, `mids()` or `highs()` anywhere and the app knows that your pattern hears the music. The Music sliders still set how hard each part pushes. Make it look good in silence too.

Let each part do something different, and go easy: a large part of the picture that flashes on every beat can harm people.

### Memory

Trails, ink, smoke and growth need the pattern to remember. Add `"memory": {}` to the top comment and write two more functions:

| Function | When it runs |
|---|---|
| `fn seed(p: vec2<f32>) -> vec4<f32>` | Once, to fill the memory at the start |
| `fn grow(cell: vec2<i32>, p: vec2<f32>) -> vec4<f32>` | For each step, to make the new value of a cell |

`pattern` then draws what is in the memory. The memory is a 16:9 picture with four numbers in each cell, which can mean whatever you like.

| Name | What it gives |
|---|---|
| `grown(p)` | The last step at a place, read softly between cells. Beyond the border it mirrors |
| `at(cell)` | The last step in one cell |
| `u.step` | The seconds one step takes |

| Setting in `memory` | What it is | Range | If left out |
|---|---|---|---|
| `cells` | How many cells high | 9 to 1080 | 270 |
| `steps` | Steps in each second | 1 to 120 | 60 |
| `settle` | Steps taken before the first picture | 0 to 2000 | 600 |

Count time with `u.step` and `u.gen_time`, never with a number of frames. While the memory settles, `u.gen_time` starts below zero.

A small complete one, glowing smoke that the bass feeds:

```wgsl
/*{
  "lumenPattern": 1,
  "id": "b94f02c7a1d6385e",
  "name": "Night Smoke",
  "memory": { "cells": 270 },
  "faders": [
    { "name": "Feed", "help": "How much new smoke rises.", "default": 50 }
  ],
  "looks": [
    { "name": "Night Smoke" },
    {
      "name": "Thick Smoke",
      "state": {
        "generator": { "own": [85] },
        "movers": { "generator.own1": { "type": "hit", "part": "kick", "amount": 20 } }
      }
    }
  ]
}*/
// Which way the air moves at p: up, with swirls.
fn flow(p: vec2<f32>) -> vec2<f32> {
    let q = p * 4.0 + vec2<f32>(0.0, -0.3 * u.gen_time);
    let n = grain_noise(q, 1);
    let up = (grain_noise(q + vec2<f32>(0.0, 0.05), 1) - n) / 0.05;
    let right = (grain_noise(q + vec2<f32>(0.05, 0.0), 1) - n) / 0.05;
    return vec2<f32>(up, -right) * 0.06 + vec2<f32>(0.0, 0.12);
}

fn seed(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}

fn grow(cell: vec2<i32>, p: vec2<f32>) -> vec4<f32> {
    // Take the smoke from where it was one step ago, and let a little of it fade.
    let was = grown(p - flow(p) * u.step).x * exp(-0.6 * u.step);
    // New smoke in patches along the bottom.
    let patches = smoothstep(0.0, 0.6, grain_noise(vec2<f32>(p.x * 7.0, u.gen_time), 2));
    let source = smoothstep(0.06, 0.0, abs(p.y - 0.06)) * patches;
    let amount = was + source * u.step * (2.0 + 8.0 * fader(1)) * (1.0 + 2.0 * lows());
    return vec4<f32>(amount, 0.0, 0.0, 0.0);
}

fn pattern(p: vec2<f32>) -> vec3<f32> {
    let smoke = grown(p).x;
    return 1.0 - exp(-smoke * vec3<f32>(0.7, 1.3, 2.6));
}
```

## Testing and fixing

### The app's own check

This is the same check the app does when you add a file. Run it in the folder where `lumenlab.exe` is:

```powershell
.\lumenlab.exe --check-pattern "C:\path\to\pond-rings.lumenpattern"
```

It can take a minute or two. The last line says `passed` or `problem`:

- `passed` comes with `slowest` (milliseconds for one picture at 1080p, warns above 12), `flashes` (percent of the picture, warns above 25) and `is_black`.
- `problem` says what is wrong, with the line number in your file when it can.

Run this way it has no time limit. If it hangs, press **Ctrl+C**: a loop in your shader probably never ends.

### The workbench

If you have a copy of the source code and Rust, the workbench draws pictures and clips of a pattern file without opening the app. **It draws straight on the graphics card with no checks, so run the check above first.**

```powershell
cargo run --release -p lumenlab-gpu --example workbench -- my.lumenpattern out stills
```

| Mode | What you get |
|---|---|
| `stills` | A few pictures |
| `clip` | Ten seconds from quiet to full energy, and how much flashes. Needs ffmpeg |
| `time` | How fast it is. Set `HEIGHT=2160` for 4K |
| `long` | 45 minutes of the pattern, to see that it does not fade or fill up |
| `rates` | Whether it looks the same at other frame rates |

The workbench does not read your fader defaults or memory settings. Set them yourself, for example `$env:FADER1 = 35`, or `CELLS`, `STEPS` and `SETTLE` for the memory.

### Common errors

| Message | What to do |
|---|---|
| This is not a pattern file... | The file has to begin with `/*{` |
| The comment at the top of the file is wrong: ... | Look for a missing or extra comma or quote, or a misspelled field |
| The id has to be 16 random digits from 0 to 9 and a to f | Make a new one, see [step 2](#make-your-first-one) |
| Line 12: expected `;`, found ... | A `;` or bracket is missing on that line or the one before |
| A message about types, such as `f32` and `i32` | WGSL does not mix them. Write `2.0`, not `2`, or convert with `f32(...)` |
| The shader can't use @... | Remove everything with `@`. You only need the functions |
| A pattern with memory needs the functions seed and grow | Add both |
| The shader has a function grow, but the top does not mention memory | Add `"memory": {}` |
| The graphics card can't use this shader: ... "cannot be used as an l-value" or "unroll loop" | Don't write to `v[i]` with a changing `i`. Use `if`, one case at a time |
| The same message about a loop | Take `return`, `continue` and `switch` out of the loop |
| The pattern is too slow... / takes too long to draw, or never ends | Fewer loop rounds, less work for each pixel |
| Another file here has the same id | Two files in the patterns folder share an id. Remove one, or give one a new id |

`of` is a reserved word in WGSL, so you can't use it as a name.

## What does not fit in a file yet

A pattern file is one place in, one color out, and at most one memory. These don't fit:

- More than one memory picture, or several drawing steps at different sizes.
- Lights moved by the processor, as in Filament, Poi Flowers and Whip Dance.
- Your own images, textures or fonts.
- The sound itself, such as a waveform or spectrum. You get kick, bass, mids and highs.
- The mouse on the picture.
- Menus and buttons of your own, such as a list of palettes. You get faders.
- New names for Complexity and Pattern speed.

Such a pattern has to be built into the app.

## Optional: make one with Claude Code

**Nobody needs this to make or use pattern files.** It is for making a pattern from your photos together with an AI. This repository has a *skill* for Claude Code, called `new-visualizer`, which is a written set of steps that Claude follows.

What you need:

- [Claude Code](https://claude.com/claude-code), which needs a paid Claude account or API access.
- A copy of this repository.
- Windows with a graphics card, and [Rust](https://rustup.rs/) with the Visual Studio build tools (see [Build from source](../README.md#build-from-source)).
- [ffmpeg](https://ffmpeg.org/) for the clips.
- Lumen Lab itself, to check the file and try it.

To start, open Claude Code in the folder of the repository, type `/new-visualizer`, and share 3 to 6 photos that have a feeling in common. Say what you love about them. A video of the real thing moving helps a lot.

You approve each step before the next one:

| Step | What you judge |
|---|---|
| 1. Study | What the photos have in common |
| 2. Concepts | Three ideas, in words |
| 3. Still | One picture beside your photo |
| 4. Movement | A ten second clip |
| 5. Music | What bass, mids and highs do, one at a time |
| 6. Into the app | The pattern file, live, with music playing |
| 7. Ready to share | Checks, speed and its looks |

At the end you have a `.lumenpattern` file. Your photos and working files stay in a folder that Git leaves out.

## Safety

**A pattern file is code that runs on your graphics card. Only add files from people you trust.**

What Lumen Lab protects you from:

- The shader only gets a place and gives back a color. It can't use `@`, so it can't connect itself to anything else, such as your files or the network.
- Every new or changed file is checked in a separate process first, drawn on the processor before the graphics card, with time limits.
- If the app stops without closing normally while a file pattern is on screen, the pattern is off at the next start.
- The app uses its own copy of the file.

What it can't protect you from:

- **A hang the check did not find.** It tries a limited set of settings. A loop that only runs forever at another setting can make Windows restart the graphics card, and every program that draws with it loses its picture, including a show on the wall. Try a new pattern before a show.
- **Flashing.** The check looks at five seconds with all faders at 50. Other fader settings, the looks in the file, mirrors, Color, Finish and movers can flash more. A warning also does not stop you from using the pattern. Watch it yourself with loud music before others see it.
- **Speed on another computer.** Each computer checks for itself, and a slower one may stutter.
