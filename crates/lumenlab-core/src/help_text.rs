//! Plain-language control names, InfoBar hover tips, MIDI Learn help copy,
//! and keyboard shortcut legend matching `src/config/helpText.js` and `src/components/HelpModal.jsx`.

use crate::state::GeneratorType;

/// Default InfoBar message shown when no control is hovered or focused.
pub const IDLE_HELP: &str = "Hover over anything to see what it does. Press ? for help.";

/// Tooltip for the MIDI Learn bar when a MIDI controller is connected.
pub const MIDI_LEARN_HELP: &str = "MIDI Learn: click a slider or Tap, then turn a knob or press a pad on your controller to link it. Right-click to clear a link. Esc exits.";

/// Tooltip for the MIDI Learn bar when no MIDI controller is detected.
pub const MIDI_UNAVAILABLE_HELP: &str = "Connect a MIDI controller to map its knobs to sliders.";

/// Keyboard shortcuts displayed in the Help dialog.
pub const HELP_SHORTCUTS: &[(&str, &str)] = &[
    ("H or Tab", "Hide / show the panels"),
    ("L", "Choose panels"),
    ("F", "Fullscreen"),
    ("Space", "Freeze / resume motion"),
    ("B", "Blackout the output"),
    ("S", "Save the current look"),
    ("R", "Start / stop recording"),
    ("T", "Tap along to set the tempo"),
    ("Shift+T", "This is beat one"),
    ("P", "Show the alignment grid"),
    ("Shift+P", "Change the grid style"),
    ("Ctrl+Z", "Undo (Ctrl+Shift+Z redoes)"),
    ("?", "Open this help"),
];

/// A single InfoBar help entry keyed by `data-help` identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelpEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub tip: &'static str,
}

/// All InfoBar help entries verbatim from `src/config/helpText.js`.
pub const HELP_ENTRIES: &[HelpEntry] = &[
    // Panel header + footer
    HelpEntry {
        id: "ui.undo",
        name: "Undo",
        tip: "Step back in the look, shapes, line up corners and deleted looks. Ctrl+Z works too.",
    },
    HelpEntry {
        id: "ui.redo",
        name: "Redo",
        tip: "Step forward again. Ctrl+Shift+Z.",
    },
    HelpEntry {
        id: "ui.help",
        name: "Help",
        tip: "A quick tour of how Lumen Lab works. Press ? any time.",
    },
    HelpEntry {
        id: "ui.hide",
        name: "Hide panels",
        tip: "Clear the screen for performing. Press H or Tab to bring it back.",
    },
    HelpEntry {
        id: "ui.panels",
        name: "Panels",
        tip: "Choose which panels are open. Press L any time.",
    },
    HelpEntry {
        id: "ui.output",
        name: "Output",
        tip: "Projector window, lining up, scanning and shapes.",
    },
    HelpEntry {
        id: "ui.blackout",
        name: "Blackout",
        tip: "Turn the output black at once. Press B again to bring it back.",
    },
    HelpEntry {
        id: "ui.surprise",
        name: "Surprise me",
        tip: "Roll the dice for a random look. The pattern stays. Undo brings your old one back.",
    },
    HelpEntry {
        id: "ui.freeze",
        name: "Freeze",
        tip: "Pause all motion. Press again to carry on.",
    },
    HelpEntry {
        id: "ui.record",
        name: "Record",
        tip: "Capture the canvas to a video file. Press R.",
    },
    // Pattern picker
    HelpEntry {
        id: "generator.fibonacci",
        name: "Spiral",
        tip: "Spiral arms that turn around the middle.",
    },
    HelpEntry {
        id: "generator.voronoi",
        name: "Cells",
        tip: "Organic cells like soap bubbles.",
    },
    HelpEntry {
        id: "generator.grid",
        name: "Grid",
        tip: "Crisp lines and squares.",
    },
    HelpEntry {
        id: "generator.liquid",
        name: "Lava",
        tip: "Soft blobs of flowing color.",
    },
    HelpEntry {
        id: "generator.plasma",
        name: "Plasma",
        tip: "Classic swirling electric color.",
    },
    HelpEntry {
        id: "generator.fractal",
        name: "Fractal",
        tip: "Slow, folding clouds of color.",
    },
    HelpEntry {
        id: "generator.gates",
        name: "Gates",
        tip: "Fly through glowing gates. Bass lights the near ones, highs the far ones.",
    },
    HelpEntry {
        id: "generator.lightshow",
        name: "Liquid Light",
        tip: "Dyed oil and water under glass. Bass presses, mids swirl, highs light the bubbles.",
    },
    HelpEntry {
        id: "generator.ferrofluid",
        name: "Ferrofluid",
        tip: "Black magnetic fluid in orange dye. Hold the mouse on the picture to pull it. Bass swells, mids push, highs glint.",
    },
    HelpEntry {
        id: "generator.ferroink",
        name: "Ink Channels",
        tip: "Wet ink in a black liquid. Bass makes it swell, pinch off and drip, mids stir the colors, highs make tiny bubbles sparkle.",
    },
    HelpEntry {
        id: "generator.filament",
        name: "Filament",
        tip: "Electric threads that leave silky trails of light. Bass sweeps them, mids bring more threads, highs make them crackle and spark.",
    },
    HelpEntry {
        id: "generator.icedye",
        name: "Ice Dye",
        tip: "Dye powder melting into a pile of ice. Hold the mouse on the picture to melt it. Bass makes the ice heave and bleed, mids stir the colors, highs glitter.",
    },
    HelpEntry {
        id: "generator.bark",
        name: "Under the Bark",
        tip: "Mushroom threads and banded fans that take over dead wood. Bass surges through the fans, mids feed the threads until they fork, highs spark at the tips.",
    },
    HelpEntry {
        id: "generator.poi",
        name: "Poi Flowers",
        tip: "Glowing balls swung in the dark, with trails that draw flowers. The kick throws them, mids open the flowers, highs make them flash.",
    },
    HelpEntry {
        id: "generator.whip",
        name: "Whip Dance",
        tip: "Two whips of light held in a box. The kick throws them, mids open their bundles, highs flick the tips.",
    },
    HelpEntry {
        id: "generator.image",
        name: "Image or video",
        tip: "Use your own picture or clip as the starting pattern.",
    },
    HelpEntry {
        id: "media.bin",
        name: "Your media",
        tip: "Switch between pictures and clips you have added.",
    },
    HelpEntry {
        id: "generator.file",
        name: "My patterns",
        tip: "A pattern that you added from a file. Its faders are in the Pattern panel.",
    },
    HelpEntry {
        id: "patternfiles.panel",
        name: "Pattern files",
        tip: "Add patterns from files, also those that somebody else made.",
    },
    HelpEntry {
        id: "patternfiles.add",
        name: "Add pattern",
        tip: "Choose a pattern file. It is checked first, and then it is under My patterns in Source.",
    },
    HelpEntry {
        id: "patternfiles.row",
        name: "Pattern file",
        tip: "Show its file to send it to somebody, or click Remove twice. Looks that use it stay, and work again once you add it.",
    },
    // Knobs (also used as sliders)
    HelpEntry {
        id: "transforms.scale",
        name: "Zoom",
        tip: "Zoom the pattern in or out. Double-click to reset.",
    },
    HelpEntry {
        id: "generator.param1",
        name: "Complexity",
        tip: "How much is going on: more spiral arms, cells or lines.",
    },
    HelpEntry {
        id: "generator.param2",
        name: "Detail",
        tip: "Fine-tunes the pattern. What it does depends on the pattern.",
    },
    HelpEntry {
        id: "generator.param2.fibonacci",
        name: "Thickness",
        tip: "Thin arms on the left, wide ones on the right.",
    },
    HelpEntry {
        id: "generator.param2.voronoi",
        name: "Softness",
        tip: "Small dots on the left, soft glowing cells on the right.",
    },
    HelpEntry {
        id: "generator.param2.grid",
        name: "Thickness",
        tip: "Thin lines on the left, thick ones on the right.",
    },
    HelpEntry {
        id: "generator.param2.liquid",
        name: "Softness",
        tip: "Hard-edged blobs on the left, soft ones on the right.",
    },
    HelpEntry {
        id: "generator.param2.plasma",
        name: "Ripples",
        tip: "More rings on the right.",
    },
    HelpEntry {
        id: "generator.param2.fractal",
        name: "Swirl",
        tip: "Calm clouds on the left, tightly folded ones on the right.",
    },
    HelpEntry {
        id: "generator.param2.gates",
        name: "Twist",
        tip: "How far each gate is turned from the one before it.",
    },
    HelpEntry {
        id: "generator.param2.lightshow",
        name: "Bubbles",
        tip: "No air bubbles on the left, many on the right.",
    },
    HelpEntry {
        id: "generator.param2.ferrofluid",
        name: "Maze",
        tip: "Loose drops on the left, one long maze on the right.",
    },
    HelpEntry {
        id: "generator.param2.ferroink",
        name: "Maze",
        tip: "Round drops on the left, long winding ones on the right.",
    },
    HelpEntry {
        id: "generator.param2.filament",
        name: "Silk",
        tip: "Bare threads on the left. On the right, their trails are brighter and last longer.",
    },
    HelpEntry {
        id: "generator.param2.icedye",
        name: "Melt",
        tip: "Frosty ice with dry powder on the left. On the right it is wet, and the colors run.",
    },
    HelpEntry {
        id: "generator.param2.bark",
        name: "Ruffles",
        tip: "Round, smooth fans on the left. On the right they curl and split, like moth wings.",
    },
    HelpEntry {
        id: "generator.param2.poi",
        name: "Trail",
        tip: "Short comet tails on the left, long full flowers on the right.",
    },
    HelpEntry {
        id: "generator.param2.whip",
        name: "Trail",
        tip: "Bare strands on the left. On the right, their light stays in the air for seconds.",
    },
    HelpEntry {
        id: "generator.param3",
        name: "Pattern speed",
        tip: "How fast the pattern itself flows. Double-click to reset.",
    },
    HelpEntry {
        id: "generator.texture",
        name: "Texture",
        tip: "Fine grain on each gate, in its own color. It moves along with the gate.",
    },
    HelpEntry {
        id: "generator.texture.icedye",
        name: "Scales",
        tip: "Glassy ice with smooth water on the left. On the right, scaly skin covers everything.",
    },
    HelpEntry {
        id: "generator.spikes",
        name: "Spikes",
        tip: "How big the black spikes grow. At 0 there are none, only the maze.",
    },
    HelpEntry {
        id: "generator.center",
        name: "Center",
        tip: "How big the mound of spikes in the middle is. At 0 the maze fills the middle too.",
    },
    HelpEntry {
        id: "generator.shine",
        name: "Shine",
        tip: "How strongly the wet edges and the spikes catch the light. At 0 they are matte.",
    },
    HelpEntry {
        id: "generator.palette",
        name: "Palette",
        tip: "The set of colors: Candy, Lava, Reef, Neon, Bone or Paintbox.",
    },
    HelpEntry {
        id: "generator.orbit",
        name: "Orbit",
        tip: "At 0 everyone who swings the lights stays in place. Turned up, they circle each other, near and far.",
    },
    HelpEntry {
        id: "generator.light",
        name: "Light",
        tip: "How the lights shine: Dashes on the highs, Steady, Blink all the time, or Stutter in uneven bursts.",
    },
    HelpEntry {
        id: "generator.walls",
        name: "Box",
        tip: "What holds the strands: the Edges of the picture, a Moving box that drifts and turns, or None.",
    },
    HelpEntry {
        id: "generator.room",
        name: "Box size",
        tip: "How much room the strands have. 100 is the whole picture. It does nothing without a box.",
    },
    HelpEntry {
        id: "color.hue",
        name: "Color shift",
        tip: "Slide every color around the color wheel. It also gives black and white patterns a color.",
    },
    HelpEntry {
        id: "handles.ring",
        name: "Zoom and turn",
        tip: "Drag the ring out or in to zoom, and around to turn. Let go while turning to make it spin.",
    },
    HelpEntry {
        id: "handles.wedge",
        name: "Mirror slices",
        tip: "Drag the dot along the edge for more or fewer slices. It turns the mirror on. Arrow keys work too.",
    },
    HelpEntry {
        id: "handles.cross",
        name: "Position",
        tip: "Drag the cross to move the picture behind the mirror. Arrow keys work too.",
    },
    // Geometry
    HelpEntry {
        id: "symmetry.enabled",
        name: "Mirror off",
        tip: "Show the picture without folding it.",
    },
    HelpEntry {
        id: "symmetry.radial",
        name: "Mirror: Slices",
        tip: "Fold the picture into a kaleidoscope.",
    },
    HelpEntry {
        id: "symmetry.side",
        name: "Mirror: Side",
        tip: "The left half mirrors the right one, like an ink blot.",
    },
    HelpEntry {
        id: "symmetry.top",
        name: "Mirror: Top",
        tip: "The top half mirrors the bottom one, like a lake.",
    },
    HelpEntry {
        id: "symmetry.slices",
        name: "Mirror slices",
        tip: "6 = snowflake, 12+ = mandala.",
    },
    HelpEntry {
        id: "symmetry.offset",
        name: "Center offset",
        tip: "Move the mirror line left or right in Side, or up or down in Top. A mover slides the pattern under the line.",
    },
    HelpEntry {
        id: "transforms.rotation",
        name: "Angle",
        tip: "Tilt the picture. Add a Spin to keep it turning.",
    },
    HelpEntry {
        id: "displacement.amp",
        name: "Wobble",
        tip: "Bend the picture in waves. Add a mover to make them wobble.",
    },
    HelpEntry {
        id: "displacement.freq",
        name: "Ripples",
        tip: "How many waves: a few lazy ones on the left, many tiny ones on the right.",
    },
    HelpEntry {
        id: "warp.type",
        name: "Bend",
        tip: "Warp space itself. Off, Tunnel or Vortex.",
    },
    HelpEntry {
        id: "warp.none",
        name: "Bend off",
        tip: "No bending. The picture stays flat.",
    },
    HelpEntry {
        id: "warp.polar",
        name: "Tunnel",
        tip: "Wrap the picture around the middle like a tunnel. Add a Spin to Position Y to travel through it.",
    },
    HelpEntry {
        id: "warp.log-polar",
        name: "Vortex",
        tip: "Like Tunnel, but deeper. Add a Spin to Position Y to fall into it.",
    },
    HelpEntry {
        id: "transforms.x",
        name: "Position X",
        tip: "Slide the picture left or right.",
    },
    HelpEntry {
        id: "transforms.y",
        name: "Position Y",
        tip: "Slide the picture up or down.",
    },
    HelpEntry {
        id: "tiling.type",
        name: "Repeat off",
        tip: "Show the picture once.",
    },
    HelpEntry {
        id: "tiling.grid",
        name: "Repeat: Grid",
        tip: "Copies side by side, all the same way round.",
    },
    HelpEntry {
        id: "tiling.flip",
        name: "Repeat: Flip",
        tip: "Every other column is turned over.",
    },
    HelpEntry {
        id: "tiling.mirrored",
        name: "Repeat: Mirrored",
        tip: "Every other column and row is turned over, so that the edges meet.",
    },
    HelpEntry {
        id: "tiling.scale",
        name: "How many",
        tip: "How many copies fit across the picture. At 1 there is nothing to repeat.",
    },
    // Color
    HelpEntry {
        id: "color.sat",
        name: "Saturation",
        tip: "Low = washed out, high = vivid.",
    },
    HelpEntry {
        id: "color.light",
        name: "Brightness",
        tip: "Make everything darker or brighter.",
    },
    HelpEntry {
        id: "color.posterize",
        name: "Fewer colors",
        tip: "Fewer colors, like a poster or a screen print. Far left = off.",
    },
    HelpEntry {
        id: "effects.invert",
        name: "Flip colors",
        tip: "Swap light and dark, like a photo negative.",
    },
    // Effects
    HelpEntry {
        id: "effects.bloom",
        name: "Glow",
        tip: "Bright areas bleed soft light.",
    },
    HelpEntry {
        id: "effects.chromaticAberration",
        name: "Color split",
        tip: "Pull red, green and blue apart. Past the middle, whole copies slide apart.",
    },
    HelpEntry {
        id: "effects.noise",
        name: "Film grain",
        tip: "Sprinkle in old-film speckle.",
    },
    HelpEntry {
        id: "effects.solarize",
        name: "Solarize",
        tip: "Flip only the bright parts, like a photo left too long in the light.",
    },
    HelpEntry {
        id: "effects.edgeDetect",
        name: "Edges",
        tip: "Only the outlines of the picture. Good for line art and print separations.",
    },
    HelpEntry {
        id: "mover.button",
        name: "Move",
        tip: "Make this slider move by itself or with the music.",
    },
    HelpEntry {
        id: "mover.off",
        name: "Off",
        tip: "Stay where the slider is.",
    },
    HelpEntry {
        id: "mover.spin",
        name: "Spin",
        tip: "Go round and round, or up and back where the slider has two ends.",
    },
    HelpEntry {
        id: "mover.hit",
        name: "Hit",
        tip: "Jump with the music and rest between.",
    },
    HelpEntry {
        id: "mover.part",
        name: "Follow",
        tip: "What to listen for: the kick drum, bass, mids or highs.",
    },
    HelpEntry {
        id: "mover.amount",
        name: "How much",
        tip: "How far each hit pushes the slider.",
    },
    HelpEntry {
        id: "mover.speed",
        name: "Spin speed",
        tip: "Below zero goes the other way.",
    },
    HelpEntry {
        id: "audio.enabled",
        name: "Music off",
        tip: "Do not listen. Nothing jumps with the music.",
    },
    HelpEntry {
        id: "audio.source",
        name: "Listen to",
        tip: "Your microphone, or whatever this computer is playing.",
    },
    HelpEntry {
        id: "audio.mic",
        name: "Mic",
        tip: "Listen to the room through your microphone.",
    },
    HelpEntry {
        id: "audio.system",
        name: "Computer",
        tip: "Listen to whatever this computer is playing.",
    },
    HelpEntry {
        id: "audio.listen",
        name: "Listen to music",
        tip: "Turn the music on, so that hits move.",
    },
    HelpEntry {
        id: "audio.moves",
        name: "Music drive",
        tip: "How hard each band pushes this look right now. The small bottom mark shows incoming sound; unused bands are dimmed.",
    },
    HelpEntry {
        id: "audio.status",
        name: "Audio source",
        tip: "Shows which input is active and whether sound is arriving.",
    },
    HelpEntry {
        id: "audio.sensitivity",
        name: "Hit strength",
        tip: "How hard the music pushes hits and patterns. Volume is already leveled for you.",
    },
    HelpEntry {
        id: "audio.bass",
        name: "Bass",
        tip: "How hard the kick and the bass push. 1 is normal, 0 leaves them out.",
    },
    HelpEntry {
        id: "audio.mid",
        name: "Mids",
        tip: "How hard voices, chords and melodies push. 1 is normal, 0 leaves them out.",
    },
    HelpEntry {
        id: "audio.high",
        name: "Highs",
        tip: "How hard hi-hats and other bright sounds push. 1 is normal, 0 leaves them out.",
    },
    HelpEntry {
        id: "canvas.shape",
        name: "Round frame",
        tip: "Crop the picture into a circle.",
    },
    // Motion
    HelpEntry {
        id: "animation.bpm",
        name: "Overall speed",
        tip: "How fast patterns and spins move. 1x is normal. Hits follow the music instead.",
    },
    HelpEntry {
        id: "motion.still",
        name: "No drift",
        tip: "Stop the slow drift. Other movers go on.",
    },
    HelpEntry {
        id: "motion.drift",
        name: "Slow drift",
        tip: "Slowly turn and slide the picture, so that it never stands still. Sets a Spin on Angle and Position X.",
    },
    // Looks and presets
    HelpEntry {
        id: "preset.item",
        name: "Ready-made look",
        tip: "Press to try it. Undo brings back what you had.",
    },
    HelpEntry {
        id: "look.chip",
        name: "Saved look",
        tip: "Press to bring this look back. Edit has its name and Delete.",
    },
    HelpEntry {
        id: "look.delete",
        name: "Delete look",
        tip: "Remove this saved look. Click twice. Undo brings it back.",
    },
    HelpEntry {
        id: "look.edit",
        name: "Edit looks",
        tip: "Shows the buttons to rename and delete saved looks. Leave it off during a show.",
    },
    HelpEntry {
        id: "look.save",
        name: "Save look",
        tip: "Keep the current look so you can come back to it. Press S.",
    },
    HelpEntry {
        id: "look.transition",
        name: "Look transition",
        tip: "Choose how many beats a look takes to change. With a tapped tempo, the change starts on the next beat. Touch a setting to take control.",
    },
    HelpEntry {
        id: "look.export",
        name: "Export PNG",
        tip: "Save a 4K picture of the canvas.",
    },
    HelpEntry {
        id: "project.save",
        name: "Save project",
        tip: "Save your looks, settings and layout as a file. Pictures and clips are linked, not copied, so keep those files.",
    },
    HelpEntry {
        id: "project.load",
        name: "Load project",
        tip: "Open a project file. It replaces what you have now, so save that first.",
    },
    HelpEntry {
        id: "project.reset",
        name: "Start over",
        tip: "Put every setting back to how it began. Undo can rescue you.",
    },
    // Output / projector
    HelpEntry {
        id: "output.scan",
        name: "Scan scene with camera",
        tip: "Projects stripes for about a minute while the camera watches, then shows what the projector sees behind your shapes.",
    },
    HelpEntry {
        id: "output.scan-show",
        name: "Show scan",
        tip: "Show the scanned scene in this window so you can fit shapes to real objects. It is never projected.",
    },
    HelpEntry {
        id: "output.scan-save",
        name: "Save scan pictures",
        tip: "Saves the scanned scene and its depth to Videos, in Lumen Lab scan. Otherwise the scan is gone when you close the app.",
    },
    HelpEntry {
        id: "tempo.tap",
        name: "Tap",
        tip: "Tap along with the song, starting on beat one. 4 taps set the tempo, 16 make it exact. T works too.",
    },
    HelpEntry {
        id: "tempo.light",
        name: "Beat",
        tip: "Steps with the beat. The first light, in orange, is beat one.",
    },
    HelpEntry {
        id: "tempo.panel",
        name: "Tempo",
        tip: "Beats per minute. Click to move the beat, or to halve or double it. Overall speed is not changed by it.",
    },
    HelpEntry {
        id: "tempo.beatOne",
        name: "Beat one",
        tip: "Click exactly on beat one of the song, and the beat starts there. Shift+T works too.",
    },
    HelpEntry {
        id: "tempo.nudge",
        name: "Nudge",
        tip: "Move the beat a tiny bit, if the light comes too late or too early.",
    },
    HelpEntry {
        id: "tempo.halve",
        name: "Halve or double",
        tip: "For when you tapped twice as fast or half as fast as the song.",
    },
    HelpEntry {
        id: "ui.mcp",
        name: "MCP Server",
        tip: "Connect MCP clients such as Claude Code. Lit while the server is on.",
    },
    HelpEntry {
        id: "mcp.enable",
        name: "Enable MCP server",
        tip: "Lets MCP clients on this computer read and change looks, movement, shapes, masks and music. Local connections only.",
    },
    HelpEntry {
        id: "mcp.share-output",
        name: "Share live output",
        tip: "Clients can request frames of the main visual, including your own media. They may be sent to the client's AI provider. Resets when you restart.",
    },
    HelpEntry {
        id: "mcp.share-room",
        name: "Share room and scan images",
        tip: "Clients can request scan, shape and projector images. They may be sent to the client's AI provider. Resets when you restart.",
    },
    HelpEntry {
        id: "mcp.copy-command",
        name: "Copy Claude Code setup command",
        tip: "Run it once in a terminal. Other MCP clients connect to the endpoint.",
    },
    HelpEntry {
        id: "output.scan-load",
        name: "Load saved scan",
        tip: "Brings back the pictures you saved. They only fit if the projector and the scene have not moved since.",
    },
    HelpEntry {
        id: "output.new-mask",
        name: "New mask",
        tip: "Adds a shape made of single pixels. Click objects in the scan to light them, or paint with the brush.",
    },
    HelpEntry {
        id: "output.shape-mask",
        name: "Mask",
        tip: "Choose which pixels of this shape are lit: click an object or a color in the scan, or paint. Ctrl+Z undoes.",
    },
    HelpEntry {
        id: "output.scan-depth",
        name: "Show as depth",
        tip: "Show how near things are instead of the picture: black is furthest, white is nearest.",
    },
    HelpEntry {
        id: "output.scan-sweep",
        name: "Sweep through depth",
        tip: "The projected light travels through the room from the back to the front, over and over.",
    },
    HelpEntry {
        id: "output.line-up",
        name: "Line up projector",
        tip: "Drag the 4 corner dots until the picture fits your wall. Esc to finish.",
    },
    HelpEntry {
        id: "output.corner",
        name: "Corner",
        tip: "Choose the corner that the arrow keys move.",
    },
    HelpEntry {
        id: "output.guide-grid",
        name: "Guide grid",
        tip: "Show a grid between the corners while you line up.",
    },
    HelpEntry {
        id: "output.nudge",
        name: "Nudge",
        tip: "How far one press of an arrow key moves a corner.",
    },
    HelpEntry {
        id: "output.grid-mode",
        name: "Alignment grid",
        tip: "Show a test grid to line up the projector. P cycles.",
    },
    HelpEntry {
        id: "output.grid-style",
        name: "Grid style",
        tip: "Pick the grid style. Shift+P changes it.",
    },
    HelpEntry {
        id: "output.reset-alignment",
        name: "Reset alignment",
        tip: "Put the four corners back to the full picture.",
    },
    HelpEntry {
        id: "output.display",
        name: "Display",
        tip: "Which screen the output window opens on.",
    },
    HelpEntry {
        id: "output.window",
        name: "Output window",
        tip: "Open or close the full-screen output window for the projector.",
    },
    HelpEntry {
        id: "output.advanced",
        name: "Mapped shapes",
        tip: "Map the picture onto several shapes and keep saved looks.",
    },
    HelpEntry {
        id: "output.new-shape",
        name: "New shape",
        tip: "Add a shape you can place on a wall, window or box.",
    },
    HelpEntry {
        id: "output.shape-row",
        name: "Shape",
        tip: "Click to select this shape and edit it below.",
    },
    HelpEntry {
        id: "output.shape-summary",
        name: "Shapes",
        tip: "What your shapes are showing right now.",
    },
    HelpEntry {
        id: "output.shape-copy",
        name: "Copy shape",
        tip: "Make a copy of this shape, nudged so you can see it.",
    },
    HelpEntry {
        id: "output.shape-delete",
        name: "Delete shape",
        tip: "Remove this shape. Click twice. Undo brings it back.",
    },
    HelpEntry {
        id: "output.shape-edit",
        name: "Edit on canvas",
        tip: "Drag shape corners right on the picture. Esc when done.",
    },
    HelpEntry {
        id: "output.shape-edit-mode",
        name: "Move or cut",
        tip: "Move the corners, or cut the shape outline into any polygon.",
    },
    HelpEntry {
        id: "output.shape-corners",
        name: "Move corners",
        tip: "Drag the four corners onto your wall, window or box. Arrow keys nudge.",
    },
    HelpEntry {
        id: "output.shape-cut",
        name: "Cut shape",
        tip: "Cut the outline into any form by dragging its points.",
    },
    HelpEntry {
        id: "output.cut-add",
        name: "Add point",
        tip: "Add a point to the outline, after the chosen one.",
    },
    HelpEntry {
        id: "output.cut-reset",
        name: "Reset cut",
        tip: "Back to a plain rectangle.",
    },
    HelpEntry {
        id: "mask.object",
        name: "Object",
        tip: "Click an object in the scan to pick all of it. Needs a scan.",
    },
    HelpEntry {
        id: "mask.color",
        name: "Color",
        tip: "Click a color in the scan to pick what looks like it. Needs a scan.",
    },
    HelpEntry {
        id: "mask.brush",
        name: "Brush",
        tip: "Paint the mask by hand.",
    },
    HelpEntry {
        id: "mask.add",
        name: "Add",
        tip: "Light what you pick or paint.",
    },
    HelpEntry {
        id: "mask.remove",
        name: "Remove",
        tip: "Darken what you pick or paint.",
    },
    HelpEntry {
        id: "mask.keep",
        name: "Keep only",
        tip: "Darken everything except what you pick.",
    },
    HelpEntry {
        id: "mask.size",
        name: "Size or reach",
        tip: "How big the brush is, or how much a click picks.",
    },
    HelpEntry {
        id: "mask.undo",
        name: "Undo",
        tip: "Take back the last change to this mask.",
    },
    HelpEntry {
        id: "mask.swap",
        name: "Swap",
        tip: "Light what is dark, and darken what is lit.",
    },
    HelpEntry {
        id: "mask.clear",
        name: "Clear",
        tip: "Start again with an empty mask.",
    },
    HelpEntry {
        id: "output.shape-source",
        name: "Shows",
        tip: "What this shape shows: the main visual or a saved look.",
    },
    HelpEntry {
        id: "output.shape-rename",
        name: "Rename",
        tip: "Give this shape a name you will recognise.",
    },
    HelpEntry {
        id: "output.shape-visibility",
        name: "Hide or show",
        tip: "Hide this shape on stage without deleting it.",
    },
    HelpEntry {
        id: "output.shape-opacity",
        name: "Opacity",
        tip: "How see-through this shape is.",
    },
    HelpEntry {
        id: "output.shape-blend",
        name: "Blend",
        tip: "Lighten, solid, glow or darken against shapes beneath.",
    },
    HelpEntry {
        id: "output.shape-pulse",
        name: "Pulse",
        tip: "Light this shape up with the kick, mids or highs. It stays dim between beats. The music has to be on.",
    },
    HelpEntry {
        id: "output.cut-points",
        name: "Cut points",
        tip: "Points outlining the shape. Drag them on the canvas.",
    },
    HelpEntry {
        id: "output.all-main",
        name: "All follow main",
        tip: "Make every shape you can see show the main visual. It also repairs shapes whose look is gone.",
    },
    HelpEntry {
        id: "output.save-look",
        name: "Save current look",
        tip: "Save the pattern, color and effects as a reusable look.",
    },
    HelpEntry {
        id: "output.look-row",
        name: "Saved look",
        tip: "A look you saved. Put it on a shape or the main visual.",
    },
    HelpEntry {
        id: "output.look-show",
        name: "Show on main",
        tip: "Put this look on the main visual.",
    },
    HelpEntry {
        id: "output.look-edit",
        name: "Edit this look",
        tip: "Source and the faders now edit this look. It saves as you go.",
    },
    HelpEntry {
        id: "output.look-more",
        name: "More",
        tip: "Rename, copy, overwrite or delete this look.",
    },
    HelpEntry {
        id: "output.look-new-edit",
        name: "New look and edit",
        tip: "Turn this shape's source into a look and start editing it.",
    },
    HelpEntry {
        id: "output.look-save-shape",
        name: "Save as look",
        tip: "Save what this shape shows as a reusable look.",
    },
    HelpEntry {
        id: "output.save-alignment",
        name: "Save alignment",
        tip: "Remember this projector alignment for next time.",
    },
    HelpEntry {
        id: "output.alignment-row",
        name: "Saved alignment",
        tip: "A projector alignment you saved.",
    },
    HelpEntry {
        id: "output.alignment-load",
        name: "Use alignment",
        tip: "Snap the corners back to this saved alignment.",
    },
    HelpEntry {
        id: "output.media-row",
        name: "Media",
        tip: "A picture or clip you added.",
    },
    HelpEntry {
        id: "output.media-main",
        name: "Show on main",
        tip: "Use this picture or clip as the main visual.",
    },
    HelpEntry {
        id: "output.media-assign",
        name: "Use on shape",
        tip: "Show this picture or clip on the selected shape.",
    },
    HelpEntry {
        id: "output.media-more",
        name: "More",
        tip: "Rename or remove this media.",
    },
    HelpEntry {
        id: "output.authoring-banner",
        name: "Editing a look",
        tip: "Source and the faders change this saved look, not the main visual.",
    },
    HelpEntry {
        id: "output.keep-changes",
        name: "Use on main",
        tip: "Stop editing and put this look on the main visual.",
    },
    HelpEntry {
        id: "output.discard-exit",
        name: "Done editing",
        tip: "Stop editing. The main visual goes back; your edits stay in the look.",
    },
    // Section headers
    HelpEntry {
        id: "section.geometry",
        name: "Geometry",
        tip: "Mirror, wobble, bend and move the picture.",
    },
    HelpEntry {
        id: "section.output",
        name: "Output",
        tip: "Fit the picture to a projector, screen or surface.",
    },
    HelpEntry {
        id: "section.color",
        name: "Color",
        tip: "Tint, brighten and simplify the palette.",
    },
    HelpEntry {
        id: "section.effects",
        name: "Effects",
        tip: "Glow, color split, grain and music reaction.",
    },
    HelpEntry {
        id: "section.motion",
        name: "Motion",
        tip: "Make it move and drift on its own.",
    },
    HelpEntry {
        id: "section.presets",
        name: "Presets",
        tip: "Ready-made looks, your saved looks, and project files.",
    },
];

/// The help of a control. "Detail" is named after what it does to the pattern.
pub fn get_help_for(id: &str, pattern: GeneratorType) -> Option<&'static HelpEntry> {
    if let Some(help) = pattern.file().and_then(|file| file.help_for(id)) {
        return Some(help);
    }
    let named = matches!(id, "generator.param2" | "generator.texture")
        .then(|| get_help(&format!("{id}.{}", pattern.as_str())))
        .flatten();
    named.or_else(|| get_help(id))
}

/// Looks up a help entry by its `data-help` identifier.
pub fn get_help(id: &str) -> Option<&'static HelpEntry> {
    HELP_ENTRIES.iter().find(|entry| entry.id == id)
}
