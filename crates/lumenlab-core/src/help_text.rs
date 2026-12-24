//! Plain-language control names, InfoBar hover tips, MIDI Learn help copy,
//! and keyboard shortcut legend matching `src/config/helpText.js` and `src/components/HelpModal.jsx`.

/// Default InfoBar message shown when no control is hovered or focused.
pub const IDLE_HELP: &str = "Hover over anything to see what it does. Press ? for help.";

/// Tooltip for the MIDI Learn bar when a MIDI controller is connected.
pub const MIDI_LEARN_HELP: &str = "MIDI Learn: click or move a slider, then turn a knob or press a pad on your controller to bind it. Right-click a slider to clear its mapping. Esc exits.";

/// Tooltip for the MIDI Learn bar when no MIDI controller is detected.
pub const MIDI_UNAVAILABLE_HELP: &str = "Connect a MIDI controller to map its knobs to sliders.";

/// Keyboard shortcuts displayed in the Help dialog.
pub const HELP_SHORTCUTS: &[(&str, &str)] = &[
    ("H", "Hide / show the panels"),
    ("L", "Choose panels"),
    ("F", "Fullscreen"),
    ("Space", "Freeze / resume motion"),
    ("B", "Blackout the output"),
    ("S", "Save the current look"),
    ("R", "Start / stop recording"),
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
        tip: "Step back. Ctrl+Z works too.",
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
        tip: "Clear the screen for performing. Press H to bring it back.",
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
        tip: "Roll the dice for a random look. Undo brings your old one back.",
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
        tip: "Sunflower-style spiral dots.",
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
        tip: "Soft blobs of flowing colour.",
    },
    HelpEntry {
        id: "generator.plasma",
        name: "Plasma",
        tip: "Classic swirling electric colour.",
    },
    HelpEntry {
        id: "generator.fractal",
        name: "Fractal",
        tip: "Domain-warped multi-octave fractal flow.",
    },
    HelpEntry {
        id: "generator.gates",
        name: "Gates",
        tip: "Fly through glowing gates. Bass lights the near ones, highs the far ones.",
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
        tip: "Fine-tunes the pattern: line thickness, soft edges, ripples or glow, depending on the pattern.",
    },
    HelpEntry {
        id: "generator.param3",
        name: "Pattern speed",
        tip: "How fast the pattern itself flows. Double-click to reset.",
    },
    HelpEntry {
        id: "color.hue",
        name: "Color shift",
        tip: "Slide every colour around the colour wheel.",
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
        name: "Mirror",
        tip: "Fold the picture into a kaleidoscope.",
    },
    HelpEntry {
        id: "symmetry.slices",
        name: "Mirror slices",
        tip: "6 = snowflake, 12+ = mandala.",
    },
    HelpEntry {
        id: "transforms.rotation",
        name: "Rotation",
        tip: "Spin the whole picture.",
    },
    HelpEntry {
        id: "displacement.amp",
        name: "Wobble",
        tip: "Funhouse-mirror bend.",
    },
    HelpEntry {
        id: "displacement.freq",
        name: "Wobble size",
        tip: "Low = big lazy waves, high = tiny ripples.",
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
        tip: "Wrap the picture around the centre like a tunnel.",
    },
    HelpEntry {
        id: "warp.log-polar",
        name: "Vortex",
        tip: "Endless zooming spiral, like falling into a vortex.",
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
        name: "Repeat",
        tip: "Copy the picture into a repeating wallpaper.",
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
        tip: "Squash the palette for a retro poster look. Far right = off.",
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
        tip: "Red, green and blue pulled slightly apart.",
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
        tip: "What to listen for: the kick drum, all the bass, the middle or the highs.",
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
        name: "React to music",
        tip: "Visuals pulse with the beat.",
    },
    HelpEntry {
        id: "audio.source",
        name: "Listen to",
        tip: "Your microphone, or whatever this computer is playing.",
    },
    HelpEntry {
        id: "audio.sensitivity",
        name: "Music sensitivity",
        tip: "How strongly the visuals respond to sound.",
    },
    HelpEntry {
        id: "canvas.shape",
        name: "Round frame",
        tip: "Crop the picture into a circle.",
    },
    // Motion
    HelpEntry {
        id: "animation.bpm",
        name: "Animation speed",
        tip: "How fast everything moves.",
    },
    HelpEntry {
        id: "flux.enabled",
        name: "Wander",
        tip: "Slowly changes things by itself.",
    },
    HelpEntry {
        id: "flux.amount",
        name: "Wander amount",
        tip: "How far the wandering drifts away from your settings.",
    },
    // Looks and presets
    HelpEntry {
        id: "preset.item",
        name: "Ready-made look",
        tip: "Click to try it. Undo brings back what you had.",
    },
    HelpEntry {
        id: "look.chip",
        name: "Saved look",
        tip: "Click to bring this look back.",
    },
    HelpEntry {
        id: "look.delete",
        name: "Delete look",
        tip: "Remove this saved look.",
    },
    HelpEntry {
        id: "look.save",
        name: "Save look",
        tip: "Keep the current look so you can come back to it. Press S.",
    },
    HelpEntry {
        id: "look.export",
        name: "Export PNG",
        tip: "Save a 4K picture of the canvas.",
    },
    HelpEntry {
        id: "project.save",
        name: "Save project",
        tip: "Download everything (looks, media, layout) as a file.",
    },
    HelpEntry {
        id: "project.load",
        name: "Load project",
        tip: "Open a project file you saved earlier.",
    },
    HelpEntry {
        id: "project.reset",
        name: "Start over",
        tip: "Put every setting back to how it began. Undo can rescue you.",
    },
    // Output / projector
    HelpEntry {
        id: "output.projection",
        name: "Projection",
        tip: "Send the picture through the projector mapping.",
    },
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
        id: "output.assistant",
        name: "Let an AI app help",
        tip: "AI apps can change shapes, masks, looks and music. Only from this computer.",
    },
    HelpEntry {
        id: "output.assistant-see",
        name: "Let it see the room",
        tip: "Sends scan and show pictures to the company that runs the AI. Off after a restart.",
    },
    HelpEntry {
        id: "output.assistant-copy",
        name: "Copy command for Claude Code",
        tip: "Run it in a terminal once. Other AI apps need the address shown here.",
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
        id: "output.blackout",
        name: "Blackout",
        tip: "Instantly black out the output. Press B again to bring it back.",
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
        tip: "Remove this shape. Click twice to confirm.",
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
        tip: "Brighten this shape with the bass, mids or highs while React to music is on.",
    },
    HelpEntry {
        id: "output.cut-points",
        name: "Cut points",
        tip: "Points outlining the shape. Drag them on the canvas.",
    },
    HelpEntry {
        id: "output.all-main",
        name: "All follow main",
        tip: "Make every visible shape show the main visual.",
    },
    HelpEntry {
        id: "output.reset-missing",
        name: "Fix missing",
        tip: "Send shapes whose source is gone back to the main visual.",
    },
    HelpEntry {
        id: "output.save-look",
        name: "Save current look",
        tip: "Save the pattern, colour and effects as a reusable look.",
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
        tip: "The left panel now edits this look. It saves as you go.",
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
        tip: "The left panel is editing a saved look, not the main visual.",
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
        tip: "Glow, colour split, grain and music reaction.",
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

/// Looks up a help entry by its `data-help` identifier.
pub fn get_help(id: &str) -> Option<&'static HelpEntry> {
    HELP_ENTRIES.iter().find(|entry| entry.id == id)
}
