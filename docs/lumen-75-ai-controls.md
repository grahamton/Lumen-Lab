# LUMEN-75 · Using Lumen Lab with an AI collaborator

The research began at `d4b7005`. This page describes the app after the fixes that came out of it. The goal is to let a collaborator answer three questions before touching a live picture. What will this control do here? What will change when I load this look? Can I get back in one step?

## What changed

* **Shape edits succeed or fail as a whole.** `set_shape` checks everything first. One Undo takes back the look, its settings and the shape together. A shape look that the user has open is left alone.
* **Values read can be written back.** Fewer colors reads as 33 when it is off, and Angle stays within its range. Saved files keep their old values.
* **Wrong values are refused.** Every tool checks its arguments against what it says it takes, so `blackout: "no"` is an error and nothing is passed over.
* **`describe_controls` reads the panels.** It returns faders and buttons with their on-screen names, tips, values and movers, for the main visual, a shape or a look that is not loaded. The names come from the same lists as the panels.
* **Center offset is a fader** in Mirror for Side and Top. Reset clears its mover too. The fader places the mirror line. A mover leaves the line there and slides the pattern under it, so both halves move evenly.
* **Reading is quiet.** It saves and redraws nothing.
* **Blends are safe.** While the user blends to another look over a few beats, changes that would stop it are refused, and so is saving a look. `get_show` marks the look it goes to and counts the beats left in `changing_look_beats_left`. Blackout, music and masks still work.
* **Idle movers have a reason.** `get_show` lists them in `idle_movers`, by the same rule as `describe_controls`.
* **Switching looks reports lost movers.** `set_main_visual` returns `dropped_movers`. The new look's own reactions stay the default.
* **Choosing a look again adds no copy.** A shape uses the unchanged copy that is there. Editing a library look that was not on the shape makes a copy, so the library keeps the original.

## Still open

* **Movement over time.** An AI app sees single pictures only. [LUMEN-84](lumen-84.md) has a first experiment, without real music or a performer's opinion.
* **Looks with the same name.** See [LUMEN-86](lumen-86.md).
* **Wider access.** Overall speed, Round and the beat length of a look change have no tool. Check in a real session whether anyone misses them.

## Verified workflow

This was checked with a temporary test of the main handler, before the fixes above. It was a state comparison, with no live show, projector, HTTP client, listening test or new visual assessment. Creative observations below come from the earlier session.

1. Start with Filament and a bass Hit on Zoom at 30. The handler returned Complexity 50, Silk 50 and Pattern speed 50. Zoom, Complexity and Glow had active movers. Music was off.
2. Load Oil Lamp alone. The returned mover map was empty. [Oil Lamp](../crates/lumenlab-core/src/presets.rs) supplies no movers. [Loading](../crates/lumenlab-core/src/looks.rs) replaces the set, so another look such as Black Crown can supply its own. Geometry lock preserves existing transforms, symmetry, warp and tiling and their movers.
3. Apply the settings and movers below separately. One main undo returned plain Oil Lamp, a second restored Filament and its movers. Repeat from Filament with this single `set_main_visual` call. It produced the same final response and one `{"undo":true}` restored the starting response.

```json
{
  "look": "Oil Lamp",
  "settings": {
    "symmetry.enabled": true,
    "symmetry.type": "mirrorX",
    "warp.type": "log-polar"
  },
  "movers": {
    "generator.param1": {"type": "hit", "part": "bass", "amount": 25}
  }
}
```

Each effective main call adds one explicit [history step](../crates/lumenlab-core/src/state.rs). MCP tracks up to 20 and refuses to revert over a changed main look. No-ops add none. This is a live edit, not a preview. Music enablement, saves, shapes and masks are outside that undo. Send only intended edits. Use `see` with view `look` if permitted, then save a new look only after review.

## Panel map

The 13 panels come from [PanelId](../crates/lumenlab-core/src/panels.rs). The [UI](../crates/lumenlab-ui/src/panels.rs) and [MCP handlers](../crates/lumenlab-app/src/assistant.rs) use different names for some choices.

Read **main** with `get_show.main_visual` (flat dotted keys), plus sibling `movers`, `can_move` and `notes`. Write with `set_main_visual.settings`. The same keys work in `set_shape.settings` for an individual shape, which can create a private copy. Read those under `shapes_bottom_to_top[].settings` and `.movers` when resolved. Shapes following main report `look: "main"`. `describe_controls` with a `shape_id` lists what can move there. Values below are stored values, before motion.

| Panel | What MCP can read and change | Limits and differences |
|---|---|---|
| Source | Main `generator.type` per table below. List media in `looks.media`, import with `add_media`, select by name or ID with `look`. | No Surprise me action. Main settings omit the media object and active ID. Selecting a generator alone differs from loading a whole look. |
| Pattern files | Pick one that is already in the app by its name or id with `generator.type`. Its own faders are `generator.own1` to `generator.own16`, 0 to 100. | No adding, checking, turning on or removing of files. |
| Music | Read `output.music`, `listens_to`, `sensitivity`, `bass`, `mids`, `highs`. Write `set_show.music`, Hit strength `sensitivity` 0–3, and `bass`, `mids` and `highs` 0–2 (1 is normal, `bass` covers the kick). | Off → on selects Computer. No Mic selection, signal status or live meters. Keep microphone consent local. |
| Looks | `get_show.looks` lists saved, ready-made, on-shape, presets and media. Load with `look`. `save_look` creates or renames. | No inspection of arbitrary unloaded look settings, delete, overwrite or Now/4/8/16 beat transition control. MCP applies directly. Files actions (4K PNG, save/load project, start over) stay local. |
| Output | See breakdown below. | Separate look and room permissions. |
| Pattern | `generator.param1` Complexity, `param2` per table, `param3` Pattern speed, all 0–100. Also `generator.isAnimated`. | Generic settings include irrelevant fields. Extra faders depend on source. |
| Mirror | `symmetry.enabled` false for Off, true plus `symmetry.type` Slices → `radial`, Side → `mirrorX`, Top → `mirrorY`. Mirror slices `symmetry.slices` 2–32. | Slices shows Mirror slices. Side and Top show Center offset, `symmetry.offset` −1–1. |
| Bend | `warp.type` Off → `none`, Tunnel → `polar`, Vortex → `log-polar`. Wobble `displacement.amp` 0–200, Ripples `displacement.freq` 1–50. | Ripples idle at zero Wobble. |
| Repeat | `tiling.type` Off/Grid/Flip/Mirrored → `none`/`p1`/`p2`/`p4m`. How many `tiling.scale` 1–8. | Scale idle when off. |
| Place | `transforms.scale` Zoom 0.1–5, `rotation` Angle −3.14–3.14 radians, `x` and `y` Position −100–100. | UI displays degrees. Geometry lock also affects Mirror, warp and Repeat. Check returned settings. |
| Color | `color.hue` Color shift −1–1, `sat` Saturation and `light` Brightness 0–2, `posterize` Fewer colors 2–33 (33 Off), `effects.solarize` 0–100, Flip `effects.invert` 0/100. | Flip is numeric. Solarize cannot take a mover on the patterns that hear the music. |
| Finish | `effects.bloom` Glow 0–3, `chromaticAberration` Color split and `noise` Film grain 0–1, `edgeDetect` Edges 0–100. | Round changes canvas shape outside look settings. |
| Motion | Off/Drift via `drift`, reflected as spins on Angle and Position X. | Overall speed `animation.bpm` 20–200 (120 = 1×) is outside look settings. It differs from Pattern speed and tapped tempo. |

**Across panels.** The mover popup maps Off to a null entry, Hit to `type: hit` with `part` kick/bass/mids/highs and amount 0–100, Spin to `type: spin` with speed −50–50 degrees/sec. Explicit movers apply after drift. Drift off removes spins on those two paths. A Hit can replace a spin. No general panel or fader reset command. A path in `can_move` means the handler accepts it, even if the UI shows it idle.

### Pattern vocabulary

These names already exist in [contextual help](../crates/lumenlab-core/src/help_text.rs). `describe_controls` returns them. Extra settings use the `generator.` prefix.

| Source | Wire value | What increasing param2 does | Extra faders |
|---|---|---|---|
| Spiral | fibonacci | Thickness widens arms | — |
| Cells | voronoi | Softness turns dots into glowing cells | — |
| Grid | grid | Thickness widens lines | — |
| Lava | liquid | Softness softens blob edges | — |
| Plasma | plasma | Ripples adds rings | — |
| Fractal | fractal | Swirl folds clouds tighter | — |
| Gates | gates | Twist turns successive gates farther | texture 0–100 |
| Liquid Light | lightshow | Bubbles adds air bubbles | — |
| Ferrofluid | ferrofluid | Maze connects drops | spikes, center, shine 0–100 |
| Ink Channels | ferroink | Maze stretches drops into winding paths | palette 0–5, Candy/Lava/Reef/Neon/Bone/Paintbox |
| Filament | filament | Silk brightens trails and extends their lifetime | — |
| Ice Dye | icedye | Melt makes the ice wetter and the colors run | palette 0–5, as for Ink Channels, texture 0–100 (Scales) |
| Under the Bark | bark | Ruffles curls the fans and notches their rims | — |
| Poi Flowers | poi | Trail makes the trails of light last longer | orbit 0–100, light 0–3, Dashes/Steady/Blink/Stutter |
| Whip Dance | whip | Trail makes the light of the strands last longer | walls 0–2 (Box), Edges/Moving/None, room 0–100 (Box size) |
| Media | none | No Pattern faders | — |

### Output and adjacent controls

* **Projector and scan.** Read blackout, window status, picture size and scan/depth/dark-detail availability. Write blackout via `set_show`. Display selection/refresh, window open/close, Line up, grid overlay/replace and style, alignment reset/profiles, camera capture, scan save/load, background and depth sweep stay local.
* **Pictures.** `get_show.you_may_see` reports access. `see` supports a cropped area. Look gives one main image. Room, dark_detail, depth, show and mask require room sharing. The user controls both grants, server enablement, endpoint copying and request review.
* **Shapes.** Read stacking order, name, visibility, opacity, blend, pulse, source and mask summary. `add_shape` starts unlit. `set_shape` changes name, visibility, opacity 0–1, source, settings, movers, drift, blend (Lighten/Solid/Glow/Darken → screen/normal/add/multiply) and pulse (Off/Kick/Mids/Highs → off/bass/mid/high). UI Kick maps to **bass** here, unlike a mover's kick. `remove_shape` deletes, with recovery through user undo. No direct duplicate, corner editing, cut-point editing, bulk All on main, library management or draft editing controls. Hide for temporary comparisons.
* **Masks.** `edit_mask` supports object/color picks, paint, polygon area, everything, nothing, invert and last mask undo across shapes. Add/remove/keep_only, reach and radius adjust selection. Picks require scan data. This history differs from main undo.
* **Toolbar.** Freeze and geometry lock appear as notes when active. No MCP freeze, recording, Tap/Beat one/nudge/halve/double, MIDI learn, handles, layout, help, general undo or redo. Keep permissions and hardware management user-controlled. These omissions alone do not justify new tools.

## Creative comparison to run

The earlier session favored the mirrored Filament tunnel and gentle bass zoom on Ink Channels. Those are preferences. Wobble remains useful by choice. The [Filament simulation](../crates/lumenlab-gpu/src/filament_threads.rs) already varies thread activity with mids and low end. [Silk](../crates/lumenlab-gpu/src/filament.rs) controls trail persistence. Gates, Liquid Light, Ferrofluid, Ink Channels and Filament all have built-in responses even with no assigned movers.

Hold the same passage, framing, palette and input strength steady. Compare mirrored Filament with native response alone, then bass on Complexity and highs on Silk together, then the same pair with slow Angle spin. Return to the baseline between trials. Ask whether the threads follow the melody, whether trails obscure the beat and whether the slower movement helps. Compare against Wobble only as a separate variation. Check the same passage on Oil Lamp with and without a Complexity hit. Record judgments separately from successful tool calls. No new animation mode is assumed.
