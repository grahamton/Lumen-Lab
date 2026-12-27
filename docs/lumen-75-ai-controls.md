# LUMEN-75 · Using Lumen Lab with an AI collaborator

Research against `d4b7005`. Recommendations are open for review. The goal is to let a collaborator answer three questions before touching a live picture. What will this control do here? What will change when I load this look? Can I get back in one step?

## App changes worth making

**Fix partial edits first.** The advertised Vortex spelling can cause a visible change even when the tool reports failure. Then fix values the app cannot read back into its own controls. Add richer control discovery after those two fixes. These are recommendations, with no feature removals proposed.

### 1. Make a shape edit succeed or fail as a whole

A second temporary handler test reproduced the following in memory. The 12 existing assistant tests also passed. The probe was removed.

* Add a mask shape following main. Call `set_shape` with its ID, `look: "Oil Lamp"` and `settings: {"warp.type":"logpolar"}`. The request failed, yet the shape now referenced Oil Lamp Scene and undo depth grew by one. A lit shape could visibly switch despite the error.
* Set that shape's hue to 0.4, then 0.8. The second edit changed the scene and added **zero** undo steps. A user pressing Undo could reverse an earlier action instead.

[set_shape](../crates/lumenlab-app/src/assistant.rs) assigns the source before checking the requested settings. It then edits scene data separately from the surface properties. [Shape history](../crates/lumenlab-core/src/state.rs) captures surfaces and corners, so wrapping all the existing calls in one `edit_shapes` still misses edits to scene contents.

**Proposal.** In core, resolve the destination and validate the complete change against it before creating or assigning anything. Commit the affected surface, any new or edited scene, and relevant editor state together. Capture only affected records and preserve independent mask history. Use the same operation for equivalent UI edits. Guard an active human draft. Verify invalid settings and movers leave source, library, selection, draft and undo depth unchanged. A combined valid source, hue and opacity edit should take one Undo and one Redo, including when two shapes shared the original scene.

### 2. Give old and new controls one meaning

* **Angle.** The probe called `randomize_with_seed(1)` through the same algorithm as Surprise me. It returned 4.863929 radians. Writing that exact angle back failed against ±3.14. Normalize by whole turns in core, including the ±π boundary. Clamping would rotate the picture. Preserve shortest-path [interpolation](../crates/lumenlab-core/src/animator.rs) and test a saved project plus a seeded random look.
* **Fewer colors.** Replaying the default settings failed on 256. Use a single Off meaning for comparison, display, movement and edits. The current transition interpolates raw numbers. Halfway from 256 to 8 gives 132 (still Off), while 33 to 8 gives 20.5 (already visible). Review that visual change before altering old transitions. Compare old and new files without silently rewriting them.
* **Mirror.** The [shader](../crates/lumenlab-gpu/src/shaders/visualizer.wgsl) uses Center offset for Side and Top. The panel only offers Slices. Reset Mirror clears the offset value but its mover is outside the panel's reset list. Offer Center offset in Side/Top and Mirror slices in Slices. Test that resetting Mirror clears an offset spin, and Undo restores it.

### 3. Make exploration safe during performance

* **Read quietly.** [Assistant polling](../crates/lumenlab-app/src/assistant.rs) marks even `get_show` as changed and notifies the store. The [observer](../crates/lumenlab-app/src/main.rs) can mark autosave dirty and request a redraw. Separate request logging from show mutation before adding more frequent reads. Check repeated reads against autosave and redraw counters. No frame loss was measured here.
* **Show the transition target.** [Look pads](../crates/lumenlab-ui/src/commands.rs) can wait for a beat or blend. A main edit during a blend can cancel it on the next tick. The UI checks the destination for its active pad while MCP checks the current snapshot. Expose waiting/blending and destination. By default warn before interrupting a transition or saving an intermediate frame. Test with a four-beat change and an intervening human fader move.
* **Distinguish assigned from effective.** Media hides Pattern, yet [mover eligibility](../crates/lumenlab-core/src/movers.rs) permits param1–3 on it. Keep dormant assignments recoverable. Explain when a mover has no visible target, when music is off and when a shader responds by itself. Share these reasons between the Music panel and MCP.
* **Keep old libraries accessible.** Saved looks, shape scenes, presets and media all compete in the same name search ahead of ready-made looks. Return a stable reference including source kind, and offer choices on ambiguous names. Preserve existing projects. Avoid merging libraries until their sharing and copy behavior is understood.

## Verified workflow

An isolated, temporary Rust test exercised the main handler alongside the 12 existing assistant tests. All 13 passed. The temporary test was removed. This was a state comparison, with no live show, projector, HTTP client, listening test or new visual assessment. Creative observations below come from the earlier session.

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

The 12 panels come from [PanelId](../crates/lumenlab-core/src/panels.rs). The [UI](../crates/lumenlab-ui/src/panels.rs) and [MCP handlers](../crates/lumenlab-app/src/assistant.rs) use different names for some choices.

Read **main** with `get_show.main_visual` (flat dotted keys), plus sibling `movers`, `can_move` and `notes`. Write with `set_main_visual.settings`. The same keys work in `set_shape.settings` for an individual shape, which can create a private copy. Read those under `shapes_bottom_to_top[].settings` and `.movers` when resolved. Shapes following main report `look: "main"`. There is no per-shape list of movable controls. Values below are stored values, before motion.

| Panel | What MCP can read and change | Limits and differences |
|---|---|---|
| Source | Main `generator.type` per table below. List media in `looks.media`, import with `add_media`, select by name or ID with `look`. | No Surprise me action. Main settings omit the media object and active ID. Selecting a generator alone differs from loading a whole look. |
| Music | Read `output.music`, `listens_to`, `sensitivity`. Write `set_show.music` and Hit strength `sensitivity` 0–3. | Off → on selects Computer. No Mic selection, signal status, live meters or band levels. Keep microphone consent local. |
| Looks | `get_show.looks` lists saved, ready-made, on-shape, presets and media. Load with `look`. `save_look` creates or renames. | No inspection of arbitrary unloaded look settings, delete, overwrite or Now/4/8/16 beat transition control. MCP applies directly. Files actions (4K PNG, save/load project, start over) stay local. |
| Output | See breakdown below. | Separate look and room permissions. |
| Pattern | `generator.param1` Complexity, `param2` per table, `param3` Pattern speed, all 0–100. Also `generator.isAnimated`. | Generic settings include irrelevant fields. Extra faders depend on source. |
| Mirror | `symmetry.enabled` false for Off, true plus `symmetry.type` Slices → `radial`, Side → `mirrorX`, Top → `mirrorY`. Mirror slices `symmetry.slices` 2–32. | Slices idle outside radial. `symmetry.offset` −1–1 is in MCP but absent from this fader strip. |
| Bend | `warp.type` Off → `none`, Tunnel → `polar`, Vortex → `log-polar`. Wobble `displacement.amp` 0–200, Ripples `displacement.freq` 1–50. | Ripples idle at zero Wobble. |
| Repeat | `tiling.type` Off/Grid/Flip/Mirrored → `none`/`p1`/`p2`/`p4m`. How many `tiling.scale` 1–8. | Scale idle when off. |
| Place | `transforms.scale` Zoom 0.1–5, `rotation` Angle −3.14–3.14 radians, `x` and `y` Position −100–100. | UI displays degrees. Geometry lock also affects Mirror, warp and Repeat. Check returned settings. |
| Color | `color.hue` Color shift −1–1, `sat` Saturation and `light` Brightness 0–2, `posterize` Fewer colors 2–33 (33 Off), `effects.solarize` 0–100, Flip `effects.invert` 0/100. | Flip is numeric. Solarize cannot take a mover on the five music-aware patterns. |
| Finish | `effects.bloom` Glow 0–3, `chromaticAberration` Color split and `noise` Film grain 0–1, `edgeDetect` Edges 0–100. | Round changes canvas shape outside look settings. |
| Motion | Off/Drift via `drift`, reflected as spins on Angle and Position X. | Overall speed `animation.bpm` 20–200 (120 = 1×) is outside look settings. It differs from Pattern speed and tapped tempo. |

**Across panels.** The mover popup maps Off to a null entry, Hit to `type: hit` with `part` kick/bass/mids/highs and amount 0–100, Spin to `type: spin` with speed −50–50 degrees/sec. Explicit movers apply after drift. Drift off removes spins on those two paths. A Hit can replace a spin. No general panel or fader reset command. A path in `can_move` means the handler accepts it, even if the UI shows it idle.

### Pattern vocabulary

These names already exist in [contextual help](../crates/lumenlab-core/src/help_text.rs). MCP advertises Detail for every source. Extra settings use the `generator.` prefix.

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
| Media | none | No Pattern faders | — |

### Output and adjacent controls

* **Projector and scan.** Read blackout, window status, picture size and scan/depth/dark-detail availability. Write blackout via `set_show`. Display selection/refresh, window open/close, Line up, grid overlay/replace and style, alignment reset/profiles, camera capture, scan save/load, background and depth sweep stay local.
* **Pictures.** `get_show.you_may_see` reports access. `see` supports a cropped area. Look gives one main image. Room, dark_detail, depth, show and mask require room sharing. The user controls both grants, server enablement, endpoint copying and request review.
* **Shapes.** Read stacking order, name, visibility, opacity, blend, pulse, source and mask summary. `add_shape` starts unlit. `set_shape` changes name, visibility, opacity 0–1, source, settings, movers, drift, blend (Lighten/Solid/Glow/Darken → screen/normal/add/multiply) and pulse (Off/Kick/Mids/Highs → off/bass/mid/high). UI Kick maps to **bass** here, unlike a mover's kick. `remove_shape` deletes, with recovery through user undo. No direct duplicate, corner editing, cut-point editing, bulk All on main, library management or draft editing controls. Hide for temporary comparisons.
* **Masks.** `edit_mask` supports object/color picks, paint, polygon area, everything, nothing, invert and last mask undo across shapes. Add/remove/keep_only, reach and radius adjust selection. Picks require scan data. This history differs from main undo.
* **Toolbar.** Freeze and geometry lock appear as notes when active. No MCP freeze, recording, Tap/Beat one/nudge/halve/double, MIDI learn, handles, layout, help, general undo or redo. Keep permissions and hardware management user-controlled. These omissions alone do not justify new tools.

## MCP follow-up

**First priority alongside the spelling fixes — make read values safe to reuse.** The test returned `color.posterize: 256` from the default state. The shared setter rejects numbers outside 2–33. Both 256 and 33 display as Off and bypass [posterization](../crates/lumenlab-gpu/src/shaders/visualizer.wgsl). Today send 33 for Off. Test that a full settings read can be written back to both targets without an error or an unnecessary undo step. Preserve old project values on disk.

1. **Fix values that fail when copied.** Both setters share one free-form settings description. It suggests `mirrorx`, `mirrory` and `logpolar`. Generate typed enum choices from the same serialized values the app reads. Test every advertised choice through both setters, including the enable flag for Mirror. Explain shape pulse `bass` as Kick, since [the renderer](../crates/lumenlab-app/src/pulse.rs) uses band zero. Keep existing wire names compatible.
2. **Give controls their on-screen meaning.** A collaborator asking for more Silk should find one writable path, its range and current value without guessing. Reuse `PanelId::params_for`, `get_help_for`, [control specs and formatting](../crates/lumenlab-core/src/ui_config.rs), and [mover rules](../crates/lumenlab-core/src/movers.rs). Share choice labels and idle conditions with the panel code. Return panel, label, path, tip, min/max/step, raw and displayed value, mover, eligibility and reason for inactivity for a requested main, shape or candidate look. Test all sources, including Media, and the distinction between Plasma Ripples and Bend Ripples. Use static [MCP input schemas](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) for valid inputs and read changing values on demand. Avoid a separate hand-maintained shader manual.
3. **Make a look change predictable.** Teach the existing combined call first. A read-only comparison could show which movers will stay, disappear or change meaning before applying a look. Compare that with an explicit keep-compatible option in both UI and MCP. Preserve the destination look by default during the experiment. Flag conflicts such as Silk → Bubbles even though the path is legal. Respect locks and explicit overrides. Only explore multi-call grouping if iterative sessions still need it, with a guard against intervening human edits.
4. **Evaluate movement over time.** A still can show framing and color. It cannot establish timing. Start by comparing the existing still with a short, time-stamped strip of main frames and aligned kick/bass/mids/highs levels. Include silence, clipping and freeze indicators. Honor the same sharing checks as each individual frame, including restrictions on AI-added media and draft editing. Stop on revocation. Avoid capturing audio or room imagery for this experiment. Measure render cost and ask whether the strip helps identify which control moved. For judging the song fit, use the performer's assessment.
5. **Defer broader access.** Check demand for Overall speed, Round and beat transitions during a real session. Treat their scope explicitly so changing one shape cannot unexpectedly alter the whole show.

## Creative comparison to run

The earlier session favored the mirrored Filament tunnel and gentle bass zoom on Ink Channels. Those are preferences. Wobble remains useful by choice. The [Filament simulation](../crates/lumenlab-gpu/src/filament_threads.rs) already varies thread activity with mids and low end. [Silk](../crates/lumenlab-gpu/src/filament.rs) controls trail persistence. Gates, Liquid Light, Ferrofluid, Ink Channels and Filament all have built-in responses even with no assigned movers.

Hold the same passage, framing, palette and input strength steady. Compare mirrored Filament with native response alone, then bass on Complexity and highs on Silk together, then the same pair with slow Angle spin. Return to the baseline between trials. Ask whether the threads follow the melody, whether trails obscure the beat and whether the slower movement helps. Compare against Wobble only as a separate variation. Check the same passage on Oil Lamp with and without a Complexity hit. Record judgments separately from successful tool calls. No new animation mode is assumed.
