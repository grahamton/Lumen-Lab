# Recipes and lessons

Learned from Ferrofluid, Ink Channels, Liquid Light, Filament, Ice Dye, Under the Bark, Poi Flowers and Whip Dance.

## A pattern with memory, in one file

```wgsl
// Smoke. The memory holds how thick it is in x.
fn flow(p: vec2<f32>) -> vec2<f32> {
    let q = p * 3.0 + vec2<f32>(0.0, -0.2 * u.gen_time);
    let n = grain_noise(q, 1);
    let up = (grain_noise(q + vec2<f32>(0.0, 0.05), 1) - n) / 0.05;
    let right = (grain_noise(q + vec2<f32>(0.05, 0.0), 1) - n) / 0.05;
    return vec2<f32>(up, -right) * 0.08 + vec2<f32>(0.0, 0.12);
}
fn seed(p: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }
fn grow(cell: vec2<i32>, p: vec2<f32>) -> vec4<f32> {
    let was = grown(p - flow(p) * u.step);
    let feed = smoothstep(0.03, 0.0, abs(p.y - 0.05));
    return was * exp(-0.25 * u.step) + feed * u.step * (1.0 + 2.0 * lows());
}
fn pattern(p: vec2<f32>) -> vec3<f32> {
    return 1.0 - exp(-grown(p).x * vec3<f32>(1.0, 2.0, 5.0));
}
```

What the file can use, and the comment at its top, is in `pattern-file.md`. `p` is 1 high, with its middle at 0.5, 0.5 and up positive. The memory has four numbers for each cell and is 480 x 270. `at(cell)` reads one cell and `grown(p)` reads softly between them. `grow` runs 60 times a second, and 600 times before the first picture. `memory` in the comment changes that, and so do `STEPS`, `SETTLE` and `CELLS` in the workbench.

## Things that start, live and die

A file can't have a list that grows. Give each thing a slot in the memory, and use a slot again when its thing is gone. This one keeps going through a held note and for 45 minutes:

```wgsl
// Rings. Row 0 of the memory has one slot for each: x, y, age, and the age at which it is gone.
// Cell 0 of row 1 has the kick of the last step, the seconds since the last start and how many started.
const SLOTS: i32 = 12;
fn seed(p: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }
fn grow(cell: vec2<i32>, p: vec2<f32>) -> vec4<f32> {
    let was = at(cell);
    let clock = at(vec2<i32>(0, 1));
    // A hit starts one. So does a held note, but only now and then, or it would stop after the first.
    let hit = kick() - clock.x > 0.2;
    let held = lows() > 0.2 && clock.y > 0.7;
    let starts = hit || held || clock.y > 4.0;
    if (cell.y == 1) {
        return vec4<f32>(kick(), select(clock.y + u.step, 0.0, starts), clock.z + f32(starts), 0.0);
    }
    if (cell.y > 1 || cell.x >= SLOTS) { return vec4<f32>(0.0); }
    let is_free = was.z >= was.w;
    if (starts && is_free && i32(clock.z) % SLOTS == cell.x) {
        // Another place each time. Lives differ, so that they don't all end together.
        let n = vec2<i32>(i32(clock.z), cell.x);
        let place = cell_random(n, 1) * vec2<f32>(1.78, 1.0) - vec2<f32>(0.39, 0.0);
        return vec4<f32>(place, 0.0, 2.0 + 3.0 * cell_random(n, 2).x);
    }
    return vec4<f32>(was.xy, min(was.z + u.step, was.w), was.w);
}
fn pattern(p: vec2<f32>) -> vec3<f32> {
    var light = 0.0;
    for (var i = 0; i < SLOTS; i++) {
        let slot = at(vec2<i32>(i, 0));
        // 0 when it starts and 1 when it is gone. It is dark at both ends, so nothing pops.
        let life = slot.z / max(slot.w, 0.001);
        let edge = abs(distance(p, slot.xy) - 0.3 * sqrt(life));
        light += smoothstep(0.0, 0.1, life) * (1.0 - life) * exp(-90.0 * edge);
    }
    return 1.0 - exp(-light * vec3<f32>(0.4, 1.2, 2.0));
}
```

## Which recipe for which photo

| In the photo | Recipe | Look at |
|---|---|---|
| Mazes, coral, channels, spots | Cells that feed and stop each other, many small steps | `ferrofluid_growth.wgsl`, `ferroink.wgsl` |
| Ink, smoke, marbling, stains | Color carried along by a flow | `ferroink.wgsl`, `icedye_growth.wgsl` |
| Blobs that merge, squeeze and split | Pressed liquid | `lightshow.wgsl` |
| Threads, light trails, silk | Bright lines that fade slowly | `filament.wgsl`, `filament_threads.rs` |
| Long exposures: things that swing, spin or are thrown | Work out where each light was on the processor, store only that, and draw the trails again for each picture | `light_toys.rs`, `poi.rs`, `whip.rs` |
| Ice, stone, skin, anything with bumps | A height map with light on it | `icedye.wgsl` |
| Roots, veins, branches, lightning | Each cell remembers which neighbor feeds it, and the flow adds up toward the root, so cords thicken by themselves | `bark.wgsl` |
| Mushrooms, shells, petals, feathers, scales that overlap | Each piece drawn by formula from its age, and the memory only says where and when | `bark.wgsl` |
| Tunnels, layers, rooms | Shapes that repeat into the distance, no memory | Gates in `visualizer.wgsl` |

Mix them. The strongest ones have two or three layers of memory at different sizes.

## What looks cheap, and what to do

| It looks like | Because | Do this |
|---|---|---|
| Balloon letters, worms | All shapes are the same size | Mix huge, middle and tiny. Compare with the sizes from the study |
| Cut paper | The same crisp edge everywhere, evenly lit | Edges that are sharp here and soft there. Thick and thin places |
| A sheet on top of a photo | Layers move apart from each other | Grain, color and shape all move from the same place |
| A cut-out with a drop shadow | Hard outlines, one hard shadow | Hollows that get dark softly, light from all around |
| An old screensaver | Smooth blends of rainbow colors, one formula | Stains, a few colors, and black that has something in it |
| Wood grain | Fine, even lines | Blurry, cloudy patches, with plain areas between them |
| Fake wetness | One white dot of shine | Two or three soft lamps, a broad shine and small glints |
| Cookies, stickers | Pieces spread evenly, all with the same thick rim | Crowd them in groups with gaps between, and let rims differ |
| Roses | Every group is arranged in a circle | Only a few circles, the rest in rows and shelves |
| Tangled yarn, a firework | Every strand moves by itself | One shared movement, which reaches strands later the farther out they are |
| Stiff spokes | Strands fan out right at their starting point | Let them leave as one bundle that sways, and open farther out |
| Square blocks, jagged stars | Blurry lines drawn as flat pieces with square ends | Let each piece fade past its ends as far as to its sides, as `piece` in `light_toys.wgsl` |
| White mush | Many bright lines cross | Make lines dimmer the more there are |
| A lens in the middle | The picture bulges | Keep it flat and fill the whole frame |

Colors: dye and glass swallow light, so mix them with `exp(-amount * swallowed)`. Then yellow and pink give orange, not gray. Glowing things add light. Keep true black where the idea has it, as a projector can't draw black.

## Making it fast

Tried on Under the Bark, which went from 30 to 5 ms at 4K without a visible change. Compare pictures before and after: `ffmpeg -i a.png -i b.png -lavfi psnr -f null -`. Above 60 looks the same.

- **Find out what costs time first.** Leave out one drawing step at a time and time the rest.
- **Draw pieces as pieces**, not all of them for every pixel.
- **Don't draw what is hidden.** Give the pieces a depth and draw the front first.
- **Draw what never changes once** and keep it as a picture, such as the ground and its grain.
- **Leave early.** Work out the shadow and the outline first, and stop where there is nothing else.
- **Read noise once.** Two values that are always used together fit in one picture.
- **Draw blurry layers small**, at a quarter of 4K. Nobody can see the difference.
- **Compare two versions by taking turns**, as other programs may use the graphics card.

## Things that went wrong before

- **Life has to end.** If nothing dies, the picture fills up and stops after a minute. Let things dry, fall apart, rest and come back in another shape, as in "Things that start, live and die".
- **Things that belong together share one clock.** When each cell of a thread had its own, loose scraps kept waking each other and blocked everything after ten minutes.
- **A push has to start softly.** While something moves nobody sees a sudden start, but a trail keeps it as a corner. `Swell` in `poi.rs` builds up in two steps.
- **Turning back at every hit tangles things.** Mostly go on in the same direction, and turn only now and then, in an open curve.
- **Look at a late picture of the long run at full size.** Dots and corners don't show on the small sheets.
- **DirectX refuses loops with `switch`, `continue` or `return` in them**, and `of` is a reserved word in WGSL.

- **Count seconds, never frames.** Use `u.step` and `u.gen_time`.
- **Pattern Speed is already in `u.gen_time`.** Don't multiply by it.
- **Random values from whole numbers** (`cell_bits`, `grain_cell`, `grain_noise`). With `fract(sin())`, two pixels can disagree and cut a line through the picture.
- **Turn each layer of noise**, or its squares line up and show.
- **Details smaller than a pixel flicker.** Fade them with `pixel_size()`.
- **Light has to turn gently where the picture is mirrored**, or straight lines show when it is zoomed out.
- **When Complexity jumps, everything has to move as one.** `piece_height` in `growth.rs` does this.
- **Bass that splits the picture along the mirror line** is not to the user's taste.
