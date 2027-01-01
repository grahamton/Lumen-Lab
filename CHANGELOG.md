# Changelog

All notable changes to Lumen Lab are documented here.

## [Unreleased]

### Changed
- Large pattern files are ready much sooner. Dew stayed black for up to half a minute the first time you picked it, and now it takes a few seconds. Checking a new pattern file and starting the app are faster too. Releases now include Microsoft's newer shader compiler, `dxcompiler.dll`, which has to stay next to `lumenlab.exe`

## [2.4.0] - 2027-01-01

### Added
- Patterns from files. A pattern can now be one `.lumenpattern` file, so new ones no longer need a new version of the app. Add one in the new Pattern files panel, which opens from Source, or drop it on the window. It is then under My patterns in Source, with up to 16 faders of its own, and the looks that come with it are under From my patterns in Looks
- Three pattern files to try, in `examples/patterns`: Dew, Silk Folds and Ink Drops. `docs/pattern-files.md` explains how to use them and how to make your own
- Lumen Lab tries out each pattern file before it shows it, while your picture keeps running. A file with a mistake, or one that is far too slow, is refused with the reason. One that flashes a lot or may be slow is added with a warning. If the app stops while a pattern from a file is on, that pattern stays off at the next start until you turn it on
- AI apps connected over MCP can pick a pattern from a file and set its faders, and a game controller steps through your own patterns too
- A saved look remembers the pattern file it needs. If the file is missing, the look says which one, and works again once you add it
- Poi Flowers pattern: people in the dark swing glowing balls on cords, and the trails of light draw flowers, as in a long exposure. The kick throws the balls outward, mids open the flowers and highs make them flash, which leaves dashes in the trails. Complexity goes from one person to five, and Trail from short comet tails to long, full flowers. With Orbit, the people circle each other, near and far. Light has four kinds: Dashes, Steady, Blink and Stutter
- Whip Dance pattern: two whips of light, each a bundle of glowing strands, that leave their light in the air. The kick throws the whips, mids open the bundles like a hand and highs flick the tips. Complexity goes from 16 strands to 320, and Trail sets how long their light stays. A box holds the strands: the edges of the picture, one that drifts and turns, or none. Box size can move with the music like any other fader
- Solo Flower, a ready-made look with Poi Flowers: one person, with the longest trails
- Daylight Whip, Pencil Whip and Snowflake Whip, three ready-made looks with Whip Dance: colored ink on white, the same as a pencil drawing, and a six-sided star that keeps changing
- Sliders for Bass, Mids and Highs beside their level meters in Music. They set how hard each part pushes patterns, hits and pulsing shapes. Bass covers the kick too, and at 0 a part is left out. An AI app can set them as well

### Changed
- Music shows what it listens to, and whether it hears something, beside the name of the panel. The buttons in Source are closer together, so that all of them fit
- A game controller now plays like one. `LT` adds Wobble and `RT` is a zoom punch, and both spring back when you let go. `A` is a hit, like a kick drum for the picture, also without music. `B` is undo, Menu freezes the picture and View saves the look. Mirror on or off is a click of the right stick. Resetting the look, Drift and gliding through saved looks are no longer on the controller

### Fixed
- Undo now takes back what the sticks of a game controller did
- Filament and Liquid Light now land on the kick in full songs. Bass notes between the beats set them off too, so most beats were missed. Music without a kick still moves them with its bass
- A saved look or project with a pattern from a newer version no longer keeps the rest from opening. That look shows no pattern, and a note says which one is missing. If saved looks cannot be opened at all, a copy of their file (`lumen-storage.old-1.json`) stays next to it, and is never written over

## [2.3.0] - 2026-12-30

### Added
- Under the Bark pattern: turkey tail mushrooms take over dead wood. Pale threads branch out and banded fans open where they are fed. After a while they dry up and crumble, the wood rests, and new ones grow in another shape. Bass runs through each fan from root to rim, mids send food along the threads and make them fork, and highs spark at their tips and glint on the rims. Complexity brings more fans and longer threads, and Ruffles goes from smooth, round fans to curled ones that look like moth wings
- Second Life and Old Growth, two ready-made looks with it. In Old Growth, the fans slowly take over bare wood, and their rims curl with the mids

## [2.2.0] - 2026-12-29

### Added
- Ice Dye pattern: dye powder on a pile of ice, as in tie-dye. The powder soon melts away, its dye runs and drips down the pitted wet ice and the colors mix, and new ice takes the place of what has melted. Hold the mouse on the picture to melt it. Bass makes the ice heave and bleed, mids stir the colors and highs glitter. Melt goes from frosty to wet, Scales goes from glassy ice to scaly skin, and Palette has the same six sets of colors as Ink Channels
- Center offset fader in Mirror, for Side and Top: moves the mirror line left and right, or up and down
- An AI app connected over MCP can read the faders and buttons of any look, with their names, values and hover help, without loading it
- An AI app is told which movers a look dropped when it loads one, and why a mover does nothing right now
- Welcome guide written anew: pick a look, shape it, let the music move it, keep it and show it
- README sections about MIDI controllers, game controllers and what to try when something does not work

### Changed
- **Saved looks with a mover on Center offset move in a new way.** The mirror line now stays still and the pattern slides under it, so both halves move evenly. Before, the line itself moved and pushed one half of the picture. Looks without a mover there are the same as before
- A look, its settings and its movers from an AI app go in as one change, and one undo takes it back. Its changes to a shape are one undo step too
- Choosing the same unchanged look again for a shape no longer makes another copy of it

### Fixed
- Wrong values from an AI app are refused with a reason and change nothing
- An AI app can no longer cut off a blend to another look, or save a look halfway through one
- Two hover tips no longer mention a left panel that is gone

## [2.1.0] — 2026-12-25

### Added
- Twelve new ready-made looks, made with the five patterns that hear the music: Paintbox Masks, Black Crown, Oil Lamp, Long Exposure, Night Train, Ink Wells, Magnet Garden, Rose Window, Luna Moth, Turquoise Hall, Coral Reef and Velvet Maze
- Look transitions from the Looks panel: choose instant, 4, 8 or 16 beats; tapped tempo starts the glide on the next beat
- Kick, Bass, Mids and Highs meters in steps, each with a mark at its loudest moment for a second
- Tap tempo: tap along with a song with Tap in the top bar, `T` or a MIDI pad, and four lights show the beat. Click the tempo to set beat one (`Shift+T`), nudge the beat, or halve and double it. Overall speed stays as it was
- MCP clients can design looks by talking: they can make settings move with Hit, Spin and Drift, list, load, save and rename looks, and take back their own changes to the main visual
- MCP button in the top bar, lit while the server is on, with the switches, the endpoint, the setup command for Claude Code and the last request
- Share live output, a switch of its own for images of the main visual, apart from Share room and scan images. Off at every start
- An MCP client now starts with looks when no scan is loaded
- Every look has a picture and a name in the Looks panel, as a big pad that reacts the moment you press it. The one that shows has a bright bar and frame and says LIVE
- Saved looks are named after their settings, such as "Lava tunnel, 6 slices". Looks of older projects get names and pictures too
- Edit in Looks, to rename and delete saved looks
- Saved looks can go on a shape, under Shows
- Ferrofluid pattern: black magnetic fluid in orange dye, a maze that keeps growing. Hold the mouse on the picture and it is a magnet. Bass swells the spikes, mids push rings through the maze and highs glint
- Spikes, Center and Shine sliders in Pattern for Ferrofluid
- Ink Channels pattern: wet, bright ink in a black liquid, seen from straight above, that keeps flowing, splitting and merging, with small bubbles in the black. Bass makes it swell, pinch off and drip, mids stir the colors and highs make tiny bubbles sparkle
- Palette slider in Pattern for Ink Channels: Candy, Lava, Reef, Neon, Bone or Paintbox
- Liquid Light pattern: drops of dyed oil and water under glass, like a 1960s light show. Bass presses on the glass, mids swirl the colors and highs light up the bubbles
- Filament pattern: electric threads between drifting points of light. As they move, they leave silky trails that fade like a long exposure. Bass sweeps them from side to side, mids bring more threads and highs make them crackle and spark. Complexity goes from a few thick threads to all of them, and Silk sets how strong the trails are and how long they last
- Drift button in Motion, which sets a slow Spin on Angle and Position X
- Side and Top in Mirror, next to Slices
- A reset button on every panel below the picture
- Music lists what each band moves in this look
- Edges slider in Finish
- Texture slider in Pattern for Gates: fine grain on each gate, in its own color
- Tab hides and shows the panels, like H. Shift+Tab still steps through the buttons
- Tips on the buttons for shapes and masks on the picture
- Undo and redo also cover shapes, line up corners and deleted looks

### Changed
- The app starts with Paintbox Masks, and Source lists the patterns that hear the music first
- In Ink Channels, each shape is mostly one color. Shapes that merge bleed into each other in soft wisps, such as pink to blue through violet
- The Music panel shows the active source and status (`hearing`, `very quiet`, `silent`, `no device`), merges each band meter with what it moves in the current look (dimming unused bands), shows the actual driving level after Hit strength with a small raw-input mark and clip highlight, and renames Music Sensitivity to Hit Strength
- Music frequency bands now use non-overlapping musical splits (2048-point FFT: Kick 35–120 Hz, Bass 120–300 Hz, Mids 300–3,000 Hz, Highs 3,000–14,000 Hz)
- Faders have a cap, like on a mixing desk. It marks what you set, and what moves a setting shows in a lane beside it. Grabbing the cap does not make the setting jump
- Picking a fader for MIDI learn leaves its value alone, and letting go of Shift mid-drag no longer makes it jump
- Freeze, Record and Blackout are bigger, stand at the right end of the top bar, and say what is on: FROZEN, REC with its time, BLACKOUT ON
- How a setting moves opens above its fader, with one button each for Off, Kick, Bass, Mids, Highs and Spin, a reset, and a close button. A click beside it closes it
- The choices of Motion, Mirror, Bend and Repeat are a row above their faders, a dot marks each panel below the picture that changes something, and these panels are a step lighter
- Let an AI app help is now Enable MCP server, and moved from Output to MCP in the top bar
- The button that shows and hides the handles moved from the picture to the top bar
- Looks is as wide as Output, and Save look stays at the top of it
- Music hits rise quickly on the beat and ease back down smoothly, and new looks default to gentler bass zoom, mids pattern detail and highs glow
- Mirror is off after Start over and after adding a picture or video
- Detail is named after what it does to each pattern, and now does something on Spiral, Lava and Fractal. Grid drifts with Pattern speed
- Color shift gives Spiral, Cells and Grid a color
- Fewer colors is off at the left end, like the other sliders
- Color split includes the stronger split that only some ready-made looks had
- Clearer names: Angle, Ripples, Overall speed and Mirrored
- A new mask no longer turns the picture black before you paint on it
- Deleting a look and loading a project ask for a second click

### Fixed
- Steady room hum and silence no longer auto-range into fake music hits
- Undo puts the settings of a shape look back on that look, not on the main visual
- Line up corners stay on the same spot of the picture when a panel opens, the window changes size or the projector has another shape. Older alignments are converted as if they were made on a 16:9 projector

### Removed
- The fourteen older ready-made looks, such as Kaleido Bloom and Neon Cortex. The patterns they used are still in Source
- Wander, now Drift. Older projects are converted
- The Projection switch. It follows the output window and the shapes
- Guide opacity, the second Blackout button and the Picture only layout
- The app never starts with a black picture

## [2.0.0] — 2026-12-23

Lumen Lab is now a native Windows app, rebuilt in Rust. It replaces the Electron version.

### Added
- Scan scene with camera (Output tab, Windows): projects stripes while a webcam watches, then shows the scene from the projector's view behind the mapped shapes. The pictures stay in memory unless you press Save scan pictures. A second, longer exposure reads dark surfaces. With the camera beside the projector it also finds rough depth, and Sweep through depth moves the light through the room from back to front. Stripe decoding follows MapMap (GPL-3.0)
- Mapped shapes can pulse with the bass, mids or highs of the music, and React to music can listen to what the computer is playing (Windows).
- Masks (Output tab, Mapped shapes): click an object in the scan and the mask follows its edges, pick everything of one color, or paint with a brush, with undo. Load saved scan brings back the scan pictures after a restart.
- Let an AI app help (Output tab, off by default): AI apps on this computer can connect over MCP to change shapes, masks, looks and music. Let it see the room is a separate switch, off at every start, because the pictures go to the company that runs the AI.
- Drop an image or video anywhere on the window to load it
- MIDI LEARN toggle in the control panel: pick a slider, turn a knob to bind it; mapped sliders show their CC, right-click or × clears a mapping, Esc exits
- Hover info bar: every control explains itself in plain language at the bottom of the panel
- Surprise Me button, double-click any slider or knob to reset it, saved looks (S) shown as chips in Presets
- Toasts for shortcuts (blackout, alignment grid, save look, record, undo), a BLACKOUT pill, and a warning when storage is full
- Banner at the top of the panel while a saved look is being edited
- First launch starts on a moving look instead of a black frame

### Changed
- Windows releases are a zip that includes FFmpeg, so video plays and records without installing anything else
- Plain-language labels throughout (Spiral, Cells, Lava, Zoom, Pattern speed, Mirror, Wobble, Bend, Glow, Color split, Line up projector, Mapped shapes, Saved looks...)
- Help rewritten as four short steps with the real shortcuts; Esc or backdrop closes it, `?` reopens it
- Output panel: an always-visible Projector block, with shapes, saved looks and alignments in a collapsible Advanced block; inline confirms replace browser dialogs
- Calibration and shape handles stay on screen and clear of the panel; new shapes start inset
- Rotation is in degrees; Fewer colors can be turned off
- Effects keep a consistent colour response, and glow no longer washes the frame out to white

### Fixed
- A schema change on update no longer wipes presets, snapshots, scenes, the media library, MIDI mappings, or projector profiles; only the live look resets
- Video decoders are released when switching away from a video
- Hard Reset asks for confirmation before erasing saved data
- MOTION speed slider could not be MIDI-mapped (learned `animation.speed`, but the value lives at `animation.bpm`)
- MIDI no longer drives integer params (slices, posterize) to fractional values
- MIDI clock and active-sensing messages no longer reach the store
- Undo only covered randomize/reset; every look edit is now undoable, one step per drag
- Nothing was saved while audio-reactive mode or animation was running; images over ~1.5 MB overflowed storage
- Uploaded videos stayed frozen on the main canvas; browser-session videos left dead entries after reload
- Shortcuts fired with Ctrl/Alt, on key repeat, inside dropdowns and behind the help dialog, and were dead after touching a slider
- Audio file input was silent; a denied microphone left the toggle on
- Snapshot animation never started
- Duplicated surfaces were distorted; output window and overlay states reopened after restart

### Performance
- Audio meters and projector sync no longer re-render the whole UI 20-30 times a second
- Rendering capped at 1.5x pixel density; the hidden main canvas skips drawing behind mapped shapes

### Release
- Windows only: there are no Mac or Linux builds of 2.0.0
- Releases are named "Lumen Lab vX.Y.Z" with notes taken from this changelog; a tag without a changelog section fails the release

## [1.3.0] — 2026-10-26

### Changed
- Renderer moved to three.js r186 `WebGPURenderer`, with automatic fallback to WebGL2 where WebGPU is unavailable (`?renderer=webgl` forces the fallback)
- Visualizer shader ported from GLSL to TSL, so one source compiles to WGSL (WebGPU) and GLSL (WebGL2)
- Bloom, chromatic aberration, and grain now run on three's native `RenderPipeline` (replaces pmndrs `postprocessing`, which is WebGL-only)
- Independent surfaces now carry their own scene's bloom / chromatic / grain values instead of the live ones
- Projection surfaces copy their source on each rendered frame (GPU canvases are only readable in the frame they were drawn)
- Electron 39 → 45 (WebGPU on Linux), electron-builder 26.18
- Installer no longer bundles `node_modules`; Vite already bundles everything the app needs

### Fixed
- Packaged app opened to a blank window (circular vendor chunk imports)
- Preload script failed in the sandboxed renderer, hiding the projector window and display picker
- Video files blocked by the Content Security Policy
- EXPORT PNG never produced a file; it now renders the full pipeline (effects included) at 4K on the long edge
- Image and video input rendered black after the first texture upload
- Microphone stayed open (and the OS indicator stayed on) after disabling audio
- Projection window overwrote saved snapshots and MIDI mappings on close
- Saving re-serialized the whole state (including inline media) on every change
- Recording captured no frames from the WebGPU canvas; it now records a mirror fed by the render loop
- Landing page: download links, version, favicon, and PWA icons

### Security
- Navigation away from the app and new windows are blocked; external links open in the browser
- Only microphone, MIDI, and fullscreen permissions are granted
- No default menu in packaged builds (stray Ctrl+R / Ctrl+W / devtools mid-show)
- Removed `unsafe-eval` from the CSP

### Added
- Recovery from GPU device loss: canvases remount automatically, switching to WebGL2 after a WebGPU loss
- `--force-webgl` launch flag (or `LUMEN_RENDERER=webgl`) to skip WebGPU on problem machines
- App icon set
- CI (lint, test, build) and a tag-driven release workflow for Windows, macOS, and Linux

## [1.2.0] — 2026-07-22

### Added
- Projection mapping with four-corner output warp, calibration handles, test patterns, and blackout
- Multi-surface output with per-surface warp, masks, opacity, blend modes, and visibility
- Independent surface sources using built-in generators, media, presets, snapshots, or scenes
- Dedicated projection window with synchronized app state and audio meters
- Mixed-stage warning when visible surfaces are split between `LIVE OUTPUT` and independent sources
- Output-panel regression tests covering mixed-state, no-live, missing-source, and hide/show surface behavior
- Flat single-panel sidebar replacing 4-tab 929-line Controls.jsx
- Kaleidoscope toggle with default-on symmetry
- Drift mode (slow sine/cosine animation on scale + rotation)
- Undo/redo system (Ctrl+Z / Ctrl+Shift+Z) with 20-step history
- H key to hide/show panel with smooth CSS slide transition
- RESET button in Presets section
- Circle crop canvas shape option
- Warp mode selector (Off / Polar / Log-Polar) in Geometry section
- Color works on all generators via additive saturation injection

### Changed
- Projection source messaging now explicitly distinguishes live, independent, and missing surface states
- Output-panel recovery actions are normalized around `MAKE ALL LIVE` and `RESET MISSING TO LIVE`
- Hidden-surface state copy is now deterministic and consistent in the selected-surface panel
- BPM control renamed to SPEED (generator animation rate)
- FLUX renamed to DRIFT
- Generator speed (param3) exposed as top-strip knob

### Removed
- LFO matrix (4-oscillator system)
- Masking controls (luma threshold, center radius, feather)
- Individual RGB channel controls (replaced by HSL)
- Tiling overlap parameter
- Undo/redo history UI panel (kept keyboard shortcuts only)
- Tab key shortcut (conflicted with Chrome focus management; replaced with H)

### Performance
- Fine-grained Zustand selectors across all sidebar components (`useShallow`)
- `React.memo` on `ControlGroup` and `KnobSlider`
- Hoisted per-frame map allocations in `CanvasGL` to module-level constants
- Debounced `localStorage` persist writes to 500ms with flush on page unload
- Removed redundant store subscriptions in `CanvasGL` outer component

---

## [1.0.0] — 2025-12-15

### Added
- Real-time GLSL visual synthesizer (Electron + React + Three.js)
- 5 built-in generators: Fibonacci, Voronoi, Grid, Liquid, Plasma
- Image and video file input as live texture source
- Radial, Mirror-X, Mirror-Y symmetry modes
- Displacement, tiling (p1/p2/p4m), warp effects
- Bloom, chromatic aberration, noise, edge detection, color shift post-processing
- Hue / saturation / brightness / posterize color controls
- Audio reactivity (microphone + audio file) with bass/mid/high bands
- MIDI learn system (CC + note mapping, per-parameter)
- Xbox / PlayStation gamepad support
- 10 built-in presets + user preset manager + named snapshots
- Snapshot animator (loop / ping-pong / once) with easing functions
- WebM video recording, 4K PNG export
- Schema versioning with automatic state migration on updates
- Low-res preview mode and FX performance cap toggles
- Windows NSIS installer via electron-builder
