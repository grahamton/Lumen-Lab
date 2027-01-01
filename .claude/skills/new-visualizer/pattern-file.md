# How a pattern file is made

A `.lumenpattern` file is one text file of at most 256 KB: a comment with JSON at the very top, then WGSL. `crates/lumenlab-core/src/pattern_files.rs` reads the comment. The code that is put behind the file is in `crates/lumenlab-gpu/src/shaders/pattern_file.wgsl` and, for a memory, `pattern_file_memory.wgsl`.

```wgsl
/*{
  "lumenPattern": 1,
  "id": "3f9a41c07be2d658",
  "name": "Night Tide",
  "version": 1,
  "author": "Lumen Lab",
  "license": "CC0",
  "detail": { "name": "Foam", "help": "None at the bottom, a lot at the top." },
  "faders": [
    { "name": "Swell", "help": "How high the waves go.", "default": 40 }
  ],
  "looks": [
    { "name": "Night Tide" },
    { "name": "Storm", "state": { "generator": { "param1": 80, "own": [90] } } }
  ]
}*/
fn pattern(p: vec2<f32>) -> vec3<f32> {
    let wave = 0.5 + (0.05 + 0.2 * fader(1)) * sin(p.x * 6.0 + u.gen_time) + 0.1 * kick();
    let water = smoothstep(wave, wave - 0.3, p.y);
    return water * vec3<f32>(0.02, 0.2, 0.5) + detail() * exp(-40.0 * abs(p.y - wave));
}
```

| Field | What it is |
|---|---|
| `lumenPattern` | Always 1 |
| `id` | 16 random digits, 0 to 9 and a to f. **Never change it**: saved looks find the pattern by it. A new pattern needs a new one, also when it began as a copy |
| `name` | At most 30 letters. 14 fit in half of the Source panel |
| `version` | Raise it with every change that is passed on |
| `author`, `license` | Optional. Ask the user which name to put there, as others will read it |
| `detail` | Optional name and help for the Detail fader. Complexity and Pattern speed keep their names |
| `faders` | Up to 16 of its own. **Never reorder or remove one after sharing**, only add at the end: looks store them by number |
| `memory` | Only with `seed` and `grow`: `cells` high (9 to 1080, 270 if left out), `steps` for each second (60) and `settle`, the steps before the first picture (600) |
| `looks` | Up to 16. `state` is what a saved look holds, and only what differs from the defaults. The easiest way: let the user save a look with S, then copy its settings from `snapshots` in their `lumen-storage.json` into `state`, without `id`, `name`, the media and, inside `generator`, `type` and `patternFile`. A look without `movers` gets the default ones, so write `"movers": {}` for none. A misspelled name inside `state` is ignored without a word. If `own` is missing in there, all its faders were at 50, so write them out |

A field that is not in this table is refused.

## What the shader can use

| Name | What it gives |
|---|---|
| `p` | The place. The picture is 1 high, its middle is 0.5, 0.5 and up is positive |
| `u.gen_time` | Seconds, already with Pattern speed in them |
| `complexity()`, `detail()`, `fader(1)` to `fader(16)` | 0 to 1 |
| `kick()`, `lows()`, `mids()`, `highs()` | 0 to 1. The lows have the kick in them |
| `pixel_size()`, `u.resolution` | For sharp edges |
| `grain_noise(p, seed)`, `grain_cell(cell, seed)`, `cell_random(cell, seed)` | The same on every graphics card. The first two give one number from -1 to 1, the last two numbers from 0 to 1 |
| `grown(p)`, `at(cell)`, `u.step` | The memory, soft and by cell, and the seconds of one step |

Bindings, entry points and names from this table can't be defined in the file. Every loop needs a fixed end. Glow, colors, mirrors and movers are the work of the app, so leave them out of the shader.
