//! The tools an AI app can use through [`crate::mcp`]. They run on the UI thread and change the
//! same state as the panels, so the user sees every change and can undo it.
//!
//! Points and areas are given in the projector picture, from 0 to 1, whatever the shape.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gpui_kit::{App, Entity};
use lumenlab_core::{
    ALL_CONTROLS, AudioSource, BEND_CHOICES, BlendMode, DRIFT_CHOICES, GeneratorType, HitPart,
    LOOK_NAME_LENGTH, MAX_SPIN, MIRROR_CHOICES, MaskOp, MediaAsset, MediaKind, Mover, OWN_PARAMS,
    PanelId, PickKind, PixelMask, Point2D, ProjectionSourceContext, ProjectionSurface,
    ProjectorView, REPEAT_CHOICES, SceneStateSnapshot, SurfacePulse, SurfaceSourceMode, TilingType,
    apply_homography, builtin_presets, compute_homography, file_patterns, format_control_value,
    get_control_spec, get_help, get_help_for, get_projection_surface_scene_state,
    get_projection_surface_source_meta, invert_3x3, mul_3x3, own_fader, point_in_polygon,
    stage_to_projector,
};
use lumenlab_gpu::{GpuEngine, GpuPatternMode, GpuStageConfig};
use lumenlab_io::{classify_media_path, encode_jpeg_base64, path_to_file_url};
use lumenlab_ui::{ASSISTANT_PORT, AppStoreEntity, McpRequest, Pick};
use serde_json::{Map, Value, json};

use crate::bridge;
use crate::mcp::{Description, McpServer, ToolResult};
use crate::runtime::EngineRuntime;

#[cfg(test)]
mod look_probes;
#[cfg(test)]
mod motion_probe;
#[cfg(test)]
mod transition_probes;

const NO_ROOM: &str = "The user has not allowed pictures of the room. If you need to look, ask \
    them to turn on \"Share room and scan images\" under MCP in the top bar. The view look shows the main \
    visual alone and has its own switch";
const NO_LOOK: &str = "The user has not allowed pictures of the main visual. If you need to \
    look, ask them to turn on \"Share live output\" under MCP in the top bar";
const AI_MEDIA: &str = "The main visual shows a file that an AI app added. To see it, the user \
    also has to turn on \"Share room and scan images\" under MCP in the top bar";
const EDITING: &str = "The user is editing the look of a shape, so the main visual is not on \
    the screen. Ask them to close that look first";
const BLENDING: &str = "The user is blending to another look over a few beats, and this would stop \
    it. Nothing was changed. Try again when changing_look_beats_left in get_show is null";
/// How many of its own changes an AI app can take back.
const MAX_TAKE_BACKS: usize = 20;
const VIEW_WIDTH: u32 = 1920;
const MAX_POINTS: usize = 200;

const LOOKS_FIRST: &str = "Lumen Lab makes moving visuals that react to music. You design \
    looks for its main visual by talking with the user. To make one from a description: read \
    get_show, inspect a look's faders with describe_controls before loading it, \
    start from the nearest look or pattern with set_main_visual, change a few \
    settings at a time, make it move with movers or drift, look with see (view look), adjust, \
    and save it with save_look when the user likes it. Calm and slow: low generator.param3 and \
    small spin speeds. Moving with the music: hit movers, which need music on (set_show). \
    Send look, settings and movers together in set_main_visual for one undo step. Send \
    set_main_visual with only undo true to take that step back. Never overwrite what the user made \
    without asking. The picture may be large in a real room: avoid strobing, so no big hits on \
    brightness or inverted colors. No scan of a room is loaded. To light real objects, ask the \
    user to scan in the Output panel; then use shapes and masks.";

const ROOM_FIRST: &str = "Lumen Lab projects moving light onto real objects in a room. A shape \
    lights part of the projector picture; its mask says which pixels. Start with get_show. To \
    light an object: look at the room with see, add_shape, edit_mask with pick_object on a point \
    of the object, look at the result with see (view mask), then fix it by changing reach or \
    adding and removing more points. Inspect faders with describe_controls and give the shape \
    a look with set_shape. All points are x, y from 0 \
    to 1 in the projector picture, from the top left. The room picture comes from the last \
    camera scan; only the user can scan. You can also design the main visual: change a few \
    settings with set_main_visual, make it move with movers, check with see (view look), and \
    keep it with save_look. The light is live in a real room: avoid strobing.";

type Args = Map<String, Value>;

/// Keeps the server running while the user allows it, and answers its calls.
#[derive(Default)]
pub struct Assistant {
    server: Option<McpServer>,
    has_scan: Arc<AtomicBool>,
    changes: Changes,
}

/// The main visual before and after each change that an AI app made, the last one at the end.
type Changes = Vec<(SceneStateSnapshot, SceneStateSnapshot)>;

impl Assistant {
    /// Returns `true` if the state changed.
    pub fn poll(
        &mut self,
        store: &Entity<AppStoreEntity>,
        gpu: &RefCell<GpuEngine>,
        runtime: &RefCell<EngineRuntime>,
        projector_size: [u32; 2],
        cx: &mut App,
    ) -> bool {
        if !store.read(cx).state.ui.assistant_enabled {
            self.server = None;
            self.changes.clear();
            return false;
        }
        let has_scan = store.read(cx).scene.is_some();
        self.has_scan.store(has_scan, Ordering::Relaxed);
        if self.server.is_none() {
            let has_scan = Arc::clone(&self.has_scan);
            let description = Description {
                instructions: Box::new(move || instructions(has_scan.load(Ordering::Relaxed))),
                tools: tools(),
            };
            match McpServer::start(ASSISTANT_PORT, description) {
                Ok(server) => {
                    log::info!("MCP clients can connect on port {ASSISTANT_PORT}");
                    self.server = Some(server);
                }
                Err(message) => {
                    log::warn!("Could not start the MCP server: {message}");
                    store.update(cx, |s, cx| {
                        s.state.ui.assistant_enabled = false;
                        let notice = format!("MCP server did not start: {message}");
                        s.state.notify(Some(notice));
                        cx.notify();
                    });
                    return true;
                }
            }
        }
        let room = Room {
            gpu,
            runtime,
            size: projector_size,
        };
        let mut changed = false;
        while let Some(call) = self.server.as_ref().and_then(|s| s.calls.try_recv().ok()) {
            changed |= !is_read_only(&call.name);
            let result = answer(store, &room, &mut self.changes, &call.name, &call.args, cx);
            let _ = call.reply.send(result);
        }
        changed
    }
}

/// Runs one tool. Only the ones that change something notify the store, as that saves and redraws.
fn answer(
    store: &Entity<AppStoreEntity>,
    room: &Room<'_>,
    changes: &mut Changes,
    name: &str,
    args: &Args,
    cx: &mut App,
) -> ToolResult {
    let result = if is_read_only(name) {
        read(store.read(cx), room, name, args)
    } else {
        store.update(cx, |s, cx| {
            let result = run(s, room, changes, name, args);
            cx.notify();
            result
        })
    };
    let request = McpRequest {
        name: request_name(name, args),
        failed: result.is_err(),
        at: Instant::now(),
    };
    // No notify: the open panel notices the new line by itself.
    store.update(cx, |s, _| s.last_request = Some(request));
    result
}

fn instructions(has_scan: bool) -> &'static str {
    if has_scan { ROOM_FIRST } else { LOOKS_FIRST }
}

/// What the tools need besides the state.
struct Room<'a> {
    gpu: &'a RefCell<GpuEngine>,
    runtime: &'a RefCell<EngineRuntime>,
    /// Size of the projector picture.
    size: [u32; 2],
}

/// Keep the labels in the description paired with the exact values accepted by the app.
fn panel_choices<T: serde::Serialize>(
    help: &str,
    choices: impl IntoIterator<Item = (T, &'static str)>,
) -> Value {
    let (values, labels): (Vec<_>, Vec<_>) = (choices
        .into_iter()
        .map(|(value, label)| (json!(value), label)))
    .unzip();
    let labels = (labels.iter().zip(&values))
        .map(|(label, value)| format!("{label} = {value}"))
        .collect::<Vec<_>>()
        .join(", ");
    json!({"type": "string", "enum": values, "description": format!("{help} {labels}")})
}

fn tools() -> Vec<Value> {
    let ranges: Vec<String> = ALL_CONTROLS
        .iter()
        .filter(|c| !matches!(c.section, "animation" | "audio"))
        .map(|c| format!("{} {}..{} ({})", c.path(), c.min, c.max, c.label))
        .collect();
    let my_patterns: Vec<_> = file_patterns().iter().map(|p| p.name).collect();
    let my_patterns = if my_patterns.is_empty() {
        String::new()
    } else {
        format!(", or one that the user added: {}", my_patterns.join(", "))
    };
    let settings = json!({
        "type": "object",
        "description": format!(
            "Settings of the look by name, such as {{\"color.hue\": 0.6, \"generator.type\": \
             \"plasma\"}}. generator.type: none (picture or video), fibonacci, voronoi, grid, \
             liquid (Lava), plasma, fractal, gates, lightshow (Liquid Light), \
             ferrofluid, ferroink (Ink Channels), filament, icedye (Ice Dye), \
             bark (Under the Bark), poi (Poi Flowers), whip (Whip Dance){}. effects.invert flips the colors: 0 or 100. generator.param3 is Pattern Speed and generator.isAnimated lets the pattern \
             move. liquid (Lava) and plasma change color by themselves over time; for one steady \
             color use another, such as fractal. Ranges: {}. get_show lists the current values",
            my_patterns,
            ranges.join(", ")
        ),
        "properties": {
            "symmetry.enabled": {
                "type": "boolean",
                "description": "Mirror Off is false. Set true alongside symmetry.type to turn Mirror on."
            },
            "symmetry.type": panel_choices("Mirror needs symmetry.enabled true.",
                MIRROR_CHOICES.into_iter().filter_map(|(_, label, _, value)| Some((value?, label)))),
            "warp.type": panel_choices("Bend.",
                BEND_CHOICES.map(|(_, label, _, value)| (value, label))),
            "tiling.type": panel_choices("Repeat. It needs tiling.scale above 1 to show.",
                REPEAT_CHOICES.map(|(_, label, _, value)| (value, label)))
        },
        "additionalProperties": true
    });
    let look = "Name or id from get_show: a saved look, a ready-made look, or a picture or video";
    let movers = json!({
        "type": "object",
        "description": format!(
            "What moves by itself, by setting, such as {{\"transforms.scale\": {{\"type\": \
             \"hit\", \"part\": \"bass\", \"amount\": 30}}}}. A mover adds to the value and \
             never changes it. hit jumps with the music and rests between: part kick, bass, mids \
             or highs, amount 0..100. spin goes round, or up and back: speed -{MAX_SPIN}..\
             {MAX_SPIN} degrees a second. null takes a mover away. get_show lists the movers \
             and, in can_move, the settings that may move"
        ),
        "additionalProperties": true
    });
    let drift = json!({
        "type": "boolean",
        "description": "A slow spin of angle and sideways position, so it never stands still"
    });
    let shape_id = json!({"type": "string", "description": "Id from get_show"});
    let unit = json!({"type": "number", "minimum": 0, "maximum": 1});
    let reads = json!({"readOnlyHint": true, "openWorldHint": false});
    let edits = json!({"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false});
    let removes = json!({"readOnlyHint": false, "destructiveHint": true, "openWorldHint": false});
    let tool =
        |name: &str, title: &str, text: &str, props: Value, required: Value, hints: &Value| {
            json!({
                "name": name,
                "title": title,
                "description": text,
                "inputSchema": {
                    "type": "object",
                    "properties": props,
                    "required": required,
                    "additionalProperties": false
                },
                "annotations": hints,
            })
        };
    vec![
        tool(
            "get_show",
            "Read the show",
            "Everything about the current show: the main visual with what moves in it, the \
             looks and media you can choose from, music, shapes with their masks and looks, and \
             the scan. movers lists every mover a look has, and idle_movers says why some of them \
             move nothing now. While changing_look_beats_left has a number, the user is blending \
             to another look and most changes are refused.",
            json!({}),
            json!([]),
            &reads,
        ),
        tool(
            "describe_controls",
            "Describe controls",
            "Read the faders and buttons of the panels, with names, values and movers, without \
             loading a look. Give shape_id, \
             look (name or id from get_show), or neither for main. Use setting_value for \
             look settings. For a button, pass on what its send holds. Show-wide faders are outside the look. A candidate describes \
             the stored look before geometry lock or further edits.",
            json!({"shape_id": {"type": "string"}, "look": {"type": "string"}}),
            json!([]),
            &reads,
        ),
        tool(
            "see",
            "Look",
            "Returns a picture. look: the main visual by itself, as it is this moment, also while \
             the projector is dark. The other views need the user's permission to see the room. \
             room: the scanned room. dark_detail: the same, brighter, to see dark things. depth: \
             near is bright. show: the whole projector picture with its shapes. mask: what a \
             shape lights, marked in cyan on the room.",
            json!({
                "view": {
                    "type": "string",
                    "enum": ["look", "room", "dark_detail", "depth", "show", "mask"]
                },
                "shape_id": {"type": "string", "description": "For the mask view"},
                "area": {
                    "type": "array", "items": unit, "minItems": 4, "maxItems": 4,
                    "description": "Left, top, right, bottom of the part to see. Use it to look \
                                    closely; points stay relative to the whole picture"
                }
            }),
            json!(["view"]),
            &reads,
        ),
        tool(
            "add_shape",
            "Add a shape",
            "Adds a shape over the whole picture that lights nothing yet. Returns its id. Then \
             use edit_mask.",
            json!({"name": {"type": "string"}}),
            json!(["name"]),
            &edits,
        ),
        tool(
            "edit_mask",
            "Edit a mask",
            "Changes which pixels a shape lights. pick_object grows from each point over one \
             object to its edges; pick_color takes everything with the color at each point, \
             anywhere, so use it with keep_only after pick_object to get, say, only the gold on \
             a cabinet. paint draws a brush line through the points. area fills the polygon of \
             the points. everything, nothing and invert need no points. undo takes back the last \
             mask change of any shape. Returns how much is lit and where.",
            json!({
                "shape_id": shape_id,
                "action": {"type": "string", "enum": [
                    "pick_object", "pick_color", "paint", "area", "everything", "nothing",
                    "invert", "undo"
                ]},
                "points": {
                    "type": "array", "maxItems": MAX_POINTS,
                    "items": {"type": "array", "items": unit, "minItems": 2, "maxItems": 2}
                },
                "change": {
                    "type": "string", "enum": ["add", "remove", "keep_only"],
                    "description": "Default add"
                },
                "reach": {
                    "type": "number", "minimum": 0, "maximum": 1,
                    "description": "For picks: how different things may be and still be taken. \
                                    Default 0.45. Raise it if too little is lit, lower it if it \
                                    spills over"
                },
                "radius": {
                    "type": "number", "minimum": 0.0005, "maximum": 0.3,
                    "description": "For paint: part of the picture width. Default 0.01"
                }
            }),
            json!(["shape_id", "action"]),
            &edits,
        ),
        tool(
            "set_shape",
            "Change a shape",
            "Changes the given properties of a shape and leaves the rest. Settings give the \
             shape its own copy of its look if it shares one.",
            json!({
                "shape_id": shape_id,
                "name": {"type": "string"},
                "visible": {"type": "boolean"},
                "opacity": unit,
                "blend": {
                    "type": "string", "enum": ["screen", "normal", "add", "multiply"],
                    "description": "screen lightens, normal covers, add glows, multiply darkens"
                },
                "pulse": panel_choices(
                    "Brighten the shape with the music. Unlike Hit movers, shape pulse uses bass for Kick.",
                    [
                        (SurfacePulse::Off, "Off"),
                        (SurfacePulse::Bass, "Kick"),
                        (SurfacePulse::Mid, "Mids"),
                        (SurfacePulse::High, "Highs"),
                    ],
                ),
                "look": {
                    "type": "string",
                    "description": format!("\"main\" for the main visual, or: {look}")
                },
                "settings": settings,
                "movers": movers,
                "drift": drift
            }),
            json!(["shape_id"]),
            &edits,
        ),
        tool(
            "remove_shape",
            "Remove a shape",
            "Deletes a shape and its mask. Only the user can undo this, so ask first, or hide it \
             with set_shape instead.",
            json!({"shape_id": shape_id}),
            json!(["shape_id"]),
            &removes,
        ),
        tool(
            "set_main_visual",
            "Change the main visual",
            "Changes the main visual, which shapes with the look \"main\" show. Send look, \
             settings, drift and movers together for one undo step. The look loads first, \
             replacing its unlocked movers, then adjustments apply. dropped_movers in the \
             answer lists the movers that the new look took away or replaced: tell the user, and \
             bring one back only if they want it. Send only undo true to \
             take back your last main visual change. What the \
             user changed since is never undone. The user can undo your changes too.",
            json!({
                "look": {"type": "string", "description": look},
                "settings": settings,
                "movers": movers,
                "drift": drift,
                "undo": {"type": "boolean", "description": "Give nothing else with it"}
            }),
            json!([]),
            &edits,
        ),
        tool(
            "save_look",
            "Save or rename a look",
            "Saves the main visual as a new look in the Looks panel, with a picture. Save when \
             the user likes it. With rename, gives that saved look the name instead; ask before \
             renaming a look the user made. No look is ever replaced or deleted.",
            json!({
                "name": {"type": "string", "maxLength": LOOK_NAME_LENGTH},
                "rename": {"type": "string", "description": "Name or id of a saved look"}
            }),
            json!(["name"]),
            &edits,
        ),
        tool(
            "set_show",
            "Change music and blackout",
            "Turns reacting to the music on or off, sets its sensitivity and how hard bass, mids and highs push (1 is normal), or darkens the \
             projector. Turning it on listens to what this computer plays.",
            json!({
                "music": {"type": "boolean"},
                "sensitivity": {"type": "number", "minimum": 0, "maximum": 3},
                "bass": {"type": "number", "minimum": 0, "maximum": 2},
                "mids": {"type": "number", "minimum": 0, "maximum": 2},
                "highs": {"type": "number", "minimum": 0, "maximum": 2},
                "blackout": {"type": "boolean"}
            }),
            json!([]),
            &edits,
        ),
        tool(
            "add_media",
            "Add a picture or video",
            "Adds a picture or video file on this computer to the media you can use as a look. \
             Videos loop. For light that fits the room, make it with the size and layout of the \
             projector picture. Returns its id.",
            json!({"path": {"type": "string", "description": "Full path of the file"}}),
            json!(["path"]),
            &edits,
        ),
    ]
}

fn text(value: &Value) -> Vec<Value> {
    vec![json!({"type": "text", "text": value.to_string()})]
}

fn word<'a>(args: &'a Args, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

/// What the MCP panel calls a request. For pictures it says of what.
fn request_name(name: &str, args: &Args) -> String {
    let tools = tools();
    let Some(tool) = tools.iter().find(|tool| tool["name"] == name) else {
        return "Unknown tool".to_string();
    };
    if name == "see" {
        match word(args, "view") {
            Some("look") => return "View live output".to_string(),
            Some(view @ ("room" | "dark_detail" | "depth" | "show" | "mask")) => {
                return format!("View {}", view.replace('_', " "));
            }
            _ => {}
        }
    }
    tool["title"].as_str().unwrap_or(name).to_string()
}

/// Refuses names and values that the tool does not take, so that a mistake never looks like it
/// worked.
fn check_args(name: &str, args: &Args) -> Result<(), String> {
    let tools = tools();
    let tool = (tools.iter())
        .find(|tool| tool["name"] == name)
        .ok_or_else(|| format!("Unknown tool: {name}"))?;
    let known = tool["inputSchema"]["properties"].as_object();
    let Some(known) = known else {
        return Ok(());
    };
    for (key, value) in args {
        let Some(schema) = known.get(key) else {
            let known: Vec<&str> = known.keys().map(String::as_str).collect();
            return Err(format!(
                "{name} has no {key}. It takes: {}",
                known.join(", ")
            ));
        };
        check_value(key, schema, value)?;
    }
    Ok(())
}

fn check_value(key: &str, schema: &Value, value: &Value) -> Result<(), String> {
    let kind = schema["type"].as_str().unwrap_or_default();
    let fits = match kind {
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        _ => true,
    };
    if !fits {
        return Err(format!("{key} must be of type {kind}"));
    }
    if let Some(choices) = schema["enum"].as_array()
        && !choices.contains(value)
    {
        return Err(format!("{key} must be one of {}", schema["enum"]));
    }
    if let (Some(v), Some(least), Some(most)) = (
        value.as_f64(),
        schema["minimum"].as_f64(),
        schema["maximum"].as_f64(),
    ) && !(least..=most).contains(&v)
    {
        return Err(format!("{key} must be from {least} to {most}"));
    }
    Ok(())
}

/// Anything that adds a step of undo or changes the main visual would end a running blend, and
/// a look saved now would be half of each.
fn check_blend(s: &AppStoreEntity, name: &str) -> Result<(), String> {
    let harmless = matches!(name, "set_show" | "edit_mask" | "add_media");
    if s.look_transition_active() && !harmless {
        return Err(BLENDING.to_string());
    }
    Ok(())
}

/// These tools inspect the current show and must not pass through the mutating store update.
fn is_read_only(name: &str) -> bool {
    matches!(name, "get_show" | "describe_controls" | "see")
}

fn read(s: &AppStoreEntity, room: &Room<'_>, name: &str, args: &Args) -> ToolResult {
    match name {
        "get_show" => {
            check_args(name, args)?;
            Ok(text(&show(s, room.size)))
        }
        // Both helpers validate names themselves for direct callers.
        "describe_controls" => describe_controls(s, args),
        "see" => see(s, room, args),
        _ => Err(format!("Unknown tool: {name}")),
    }
}

fn run(
    s: &mut AppStoreEntity,
    room: &Room<'_>,
    changes: &mut Changes,
    name: &str,
    args: &Args,
) -> ToolResult {
    check_args(name, args)?;
    check_blend(s, name)?;
    match name {
        "add_shape" => {
            // Unlike the button, this leaves the user's canvas as it is.
            let editing = s.state.projection.editing_surfaces;
            let mode = s.state.projection.surface_edit_mode;
            let show_scan = s.scan.show;
            let id = s.add_mask_shape(word(args, "name").map(str::to_string));
            s.state.projection.editing_surfaces = editing;
            s.state.projection.surface_edit_mode = mode;
            s.scan.show = show_scan;
            Ok(text(&json!({"shape_id": id})))
        }
        "edit_mask" => edit_mask(s, room.size, args),
        "set_shape" => set_shape(s, room.size, args),
        "remove_shape" => {
            let id = shape(s, args)?.id.clone();
            s.state
                .edit_shapes(|state| state.remove_projection_surface(&id));
            Ok(text(&json!({"removed": id})))
        }
        "set_main_visual" => set_main_visual(s, changes, args),
        "save_look" => save_look(s, args),
        "set_show" => {
            let audio = &mut s.state.audio;
            if let Some(on) = args.get("music").and_then(Value::as_bool) {
                // Only the user may turn on the microphone.
                if on && !audio.enabled {
                    audio.source = AudioSource::System;
                }
                audio.enabled = on;
            }
            if let Some(v) = args.get("sensitivity").and_then(Value::as_f64) {
                audio.sensitivity = v.clamp(0.0, 3.0);
            }
            for (name, part) in [
                ("bass", &mut audio.reactivity.bass),
                ("mids", &mut audio.reactivity.mid),
                ("highs", &mut audio.reactivity.high),
            ] {
                if let Some(v) = args.get(name).and_then(Value::as_f64) {
                    *part = v.clamp(0.0, 2.0);
                }
            }
            if let Some(on) = args.get("blackout").and_then(Value::as_bool) {
                s.state.projection.blackout = on;
            }
            Ok(text(&output(s)))
        }
        "add_media" => add_media(s, args),
        _ => Err(format!("Unknown tool: {name}")),
    }
}

fn shape<'a>(s: &'a AppStoreEntity, args: &Args) -> Result<&'a ProjectionSurface, String> {
    let id = word(args, "shape_id").ok_or("shape_id is missing")?;
    s.state
        .projection
        .surfaces
        .iter()
        .find(|surface| surface.id == id)
        .ok_or_else(|| format!("There is no shape {id}. get_show lists them"))
}

fn sources(s: &AppStoreEntity) -> ProjectionSourceContext<'_> {
    ProjectionSourceContext {
        live_state: Some(s.state.live_scene_snapshot()),
        media_library: &s.state.media_library,
        scenes: &s.state.scenes,
        user_presets: &s.state.user_presets,
        builtin_presets: builtin_presets(),
        active_scene_id: s.state.active_authored_scene_id(),
        active_scene_draft_state: s.state.active_authored_scene_draft_state(),
    }
}

fn look_state(
    s: &AppStoreEntity,
    source_mode: SurfaceSourceMode,
    source_id: &str,
) -> Option<SceneStateSnapshot> {
    let surface = ProjectionSurface {
        source_mode,
        source_id: source_id.to_string(),
        ..ProjectionSurface::default()
    };
    get_projection_surface_scene_state(&surface, &sources(s))
}

/// Where a look comes from.
#[derive(Debug, PartialEq)]
enum Found {
    /// Saved in the Looks panel, by its id.
    Saved(String),
    Source(SurfaceSourceMode, String),
}

/// Finds a look by id, or by name in any case.
fn find_look(s: &AppStoreEntity, wanted: &str) -> Result<Found, String> {
    if wanted.eq_ignore_ascii_case("main") {
        return Ok(Found::Source(SurfaceSourceMode::Live, "live".to_string()));
    }
    let state = &s.state;
    let source = |mode, id: &str| Found::Source(mode, id.to_string());
    let saved = (state.snapshots.iter()).map(|l| (Found::Saved(l.id.clone()), &l.id, &l.name));
    let scenes =
        (state.scenes.iter()).map(|l| (source(SurfaceSourceMode::Scene, &l.id), &l.id, &l.name));
    let user = (state.user_presets.iter())
        .map(|l| (source(SurfaceSourceMode::User, &l.id), &l.id, &l.name));
    let media = (state.media_library.iter())
        .map(|l| (source(SurfaceSourceMode::Media, &l.id), &l.id, &l.name));
    let mut own: Vec<_> = saved.chain(scenes).chain(user).chain(media).collect();
    let found = (own.iter().position(|(_, id, _)| *id == wanted))
        .or_else(|| (own.iter()).position(|(_, _, name)| name.eq_ignore_ascii_case(wanted)));
    if let Some(index) = found {
        return Ok(own.swap_remove(index).0);
    }
    builtin_presets()
        .iter()
        .position(|preset| preset.name.eq_ignore_ascii_case(wanted))
        .map(|index| source(SurfaceSourceMode::Builtin, &index.to_string()))
        .ok_or_else(|| format!("There is no look {wanted}. get_show lists them"))
}

fn found_state(s: &AppStoreEntity, found: &Found) -> Option<SceneStateSnapshot> {
    match found {
        Found::Saved(id) => {
            let look = s.state.snapshots.iter().find(|look| look.id == *id);
            look.map(|look| look.to_scene_snapshot())
        }
        Found::Source(mode, id) => look_state(s, *mode, id),
    }
}

/// Describe the faders shown for a look, without changing the show.
fn describe_controls(s: &AppStoreEntity, args: &Args) -> ToolResult {
    check_args("describe_controls", args)?;
    if args.contains_key("shape_id") && args.contains_key("look") {
        return Err("Give shape_id or look, not both".into());
    }
    let (target, look) = if args.contains_key("shape_id") {
        let surface = shape(s, args)?;
        (
            format!("shape:{}", surface.id),
            get_projection_surface_scene_state(surface, &sources(s))
                .ok_or("The shape's look cannot be resolved")?,
        )
    } else if args.contains_key("look") {
        let name = word(args, "look").ok_or("look must be a string")?;
        let found = find_look(s, name)?;
        (
            format!("look:{name}"),
            found_state(s, &found).ok_or("The look cannot be resolved")?,
        )
    } else {
        ("main".to_string(), s.state.live_scene_snapshot())
    };
    let pattern = look.generator.generator_type;
    let mut controls = Vec::new();
    let faders = PanelId::CONSOLE.into_iter().flat_map(|panel| {
        panel
            .params_for_scene(&look)
            .map(move |(section, param)| (panel, section, param))
    });
    let music =
        ["sensitivity", "bass", "mid", "high"].map(|param| (PanelId::Music, "audio", param));
    for (panel, section, param) in faders.chain(music) {
        let Some(spec) = get_control_spec(section, param) else {
            continue;
        };
        let global = matches!(section, "animation" | "audio");
        let value = if global {
            s.state.get_numeric_param(section, param)
        } else {
            look.numeric_param(section, param)
        };
        let Some(value) = value else { continue };
        let path = spec.path();
        let help = get_help_for(&path, pattern);
        let idle = PanelId::idle_reason(&look, section, param);
        let mover = look.movers.get(&path);
        let mover_idle = mover_idle(&look, &path, s.state.audio.enabled);
        controls.push(json!({
            "panel": panel.name(), "path": path,
            "label": help.map_or(spec.label, |h| h.name),
            "tip": help.map(|h| h.tip),
            "raw_value": value, "setting_value": setting_value(spec, value),
            "displayed_value": format_control_value(section, param, value, spec.step),
            "min": spec.min, "max": spec.max, "step": spec.step,
            "scope": if global { "show" } else { "look" },
            "active": idle.is_none(), "idle_reason": idle,
            "mover": mover, "can_move": look.can_move(&path),
            "mover_active": mover.is_some() && mover_idle.is_none(),
            "mover_idle_reason": mover_idle
        }));
    }
    let mut other_movers = Vec::new();
    for (path, mover) in &look.movers.0 {
        if controls.iter().any(|c| c["path"] == path.as_str()) {
            continue;
        }
        other_movers.push(json!({
            "path": path, "mover": mover, "active": false,
            "idle_reason": mover_idle(&look, path, s.state.audio.enabled)
        }));
    }
    Ok(text(&json!({
        "target": target, "pattern": pattern_name(pattern),
        "pattern_hears_music": pattern.hears_music(), "music_enabled": s.state.audio.enabled,
        "controls": controls, "buttons": buttons(&look), "other_movers": other_movers
    })))
}

/// The buttons of the panels. `send` is what set_main_visual or set_shape needs to press one.
fn buttons(look: &SceneStateSnapshot) -> Value {
    fn row<T: Copy + PartialEq>(
        panel: PanelId,
        now: T,
        choices: &[(&str, &str, &str, T)],
        send: impl Fn(T) -> Value,
    ) -> Value {
        let options: Vec<_> = (choices.iter())
            .map(|&(_, label, help, value)| {
                json!({
                    "label": label, "tip": get_help(help).map(|h| h.tip),
                    "selected": value == now, "send": send(value)
                })
            })
            .collect();
        json!({"panel": panel.name(), "options": options})
    }
    let mirror = look.symmetry.enabled.then_some(look.symmetry.symmetry_type);
    let flip = [("", "Off", "", false), ("", "Flip", "effects.invert", true)];
    json!([
        row(
            PanelId::Mirror,
            mirror,
            &MIRROR_CHOICES,
            |kind| match kind {
                Some(kind) => {
                    json!({"settings": {"symmetry.enabled": true, "symmetry.type": kind}})
                }
                None => json!({"settings": {"symmetry.enabled": false}}),
            }
        ),
        row(PanelId::Bend, look.warp.warp_type, &BEND_CHOICES, |kind| {
            json!({"settings": {"warp.type": kind}})
        }),
        row(
            PanelId::Repeat,
            look.tiling.tiling_type,
            &REPEAT_CHOICES,
            |kind| {
                let mut settings = json!({"tiling.type": kind});
                // As the button does: a single copy looks the same as none.
                if kind != TilingType::None && look.tiling.scale <= 1.0 {
                    settings["tiling.scale"] = json!(2.0);
                }
                json!({"settings": settings})
            }
        ),
        row(PanelId::Color, look.effects.invert >= 50.0, &flip, |on| {
            json!({"settings": {"effects.invert": if on { 100.0 } else { 0.0 }}})
        }),
        row(
            PanelId::Motion,
            look.movers.drifts(),
            &DRIFT_CHOICES,
            |on| json!({"drift": on})
        ),
    ])
}

/// Why a mover on `path` moves nothing now, or `None` if it does.
fn mover_idle(look: &SceneStateSnapshot, path: &str, music: bool) -> Option<&'static str> {
    let (section, param) = path.split_once('.')?;
    let is_shown = PanelId::CONSOLE
        .into_iter()
        .any(|panel| panel.params_for_scene(look).any(|p| p == (section, param)));
    if !look.can_move(path) {
        Some("This control cannot move on this look")
    } else if !is_shown {
        Some("Control is not shown for this look")
    } else if let Some(reason) = PanelId::idle_reason(look, section, param) {
        Some(reason)
    } else if matches!(look.movers.get(path), Some(Mover::Hit { .. })) && !music {
        Some("Music is off")
    } else {
        None
    }
}

/// The movers of a look that move nothing now, each with the reason.
fn idle_movers(look: &SceneStateSnapshot, music: bool) -> Value {
    (look.movers.0.keys())
        .filter_map(|path| Some((path.clone(), json!(mover_idle(look, path, music)?))))
        .collect::<Map<_, _>>()
        .into()
}

/// The movers that loading a look took away or replaced, by the names they had before.
fn dropped_movers(before: &SceneStateSnapshot, after: &SceneStateSnapshot) -> Value {
    let pattern = before.generator.generator_type;
    (before.movers.0.iter())
        .filter(|(path, mover)| before.can_move(path) && after.movers.get(path) != Some(**mover))
        .map(|(path, mover)| {
            let label = get_help_for(path, pattern).map(|h| h.name);
            json!({"path": path, "label": label, "was": mover, "now": after.movers.get(path)})
        })
        .collect()
}

/// The settings that may have a mover in this look.
fn movable(look: &SceneStateSnapshot) -> Vec<String> {
    (ALL_CONTROLS.iter())
        .map(|spec| spec.path())
        .filter(|path| look.can_move(path))
        .collect()
}

/// The movers of the settings that can move in this look. See [`idle_movers`].
fn assigned_movers(look: &SceneStateSnapshot) -> Value {
    let movers = (look.movers.0.iter())
        .filter(|(path, _)| look.can_move(path))
        .map(|(path, mover)| (path.clone(), json!(mover)))
        .collect();
    Value::Object(movers)
}

/// Reads a mover, or `None` for null, which takes one away.
fn read_mover(path: &str, value: &Value) -> Result<Option<Mover>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let wrong = || {
        format!(
            "{path}: give null, {{\"type\": \"spin\", \"speed\": n}} or {{\"type\": \"hit\", \
             \"part\": \"kick\", \"bass\", \"mids\" or \"highs\", \"amount\": n}}"
        )
    };
    let fields = value.as_object().ok_or_else(wrong)?;
    let (names, mover): (&[&str], _) = match fields.get("type").and_then(Value::as_str) {
        Some("spin") => (&["type", "speed"], Mover::SPIN),
        Some("hit") => (&["type", "part", "amount"], Mover::HIT),
        _ => return Err(wrong()),
    };
    if fields.keys().any(|key| !names.contains(&key.as_str())) {
        return Err(wrong());
    }
    let number = |name: &str, default: f64, least: f64, most: f64| match fields.get(name) {
        None => Ok(default),
        Some(v) => (v.as_f64())
            .filter(|v| (least..=most).contains(v))
            .ok_or_else(|| format!("{path}: {name} must be from {least} to {most}")),
    };
    Ok(Some(match mover {
        Mover::Spin { speed } => Mover::Spin {
            speed: number("speed", speed, -MAX_SPIN, MAX_SPIN)?,
        },
        Mover::Hit { part, amount } => Mover::Hit {
            part: match fields.get("part") {
                None => part,
                Some(v) => serde_json::from_value::<HitPart>(v.clone()).map_err(|_| wrong())?,
            },
            amount: number("amount", amount, 0.0, 100.0)?,
        },
    }))
}

/// Whether the call changes settings or movers.
fn changes_look(args: &Args) -> bool {
    ["settings", "movers", "drift"]
        .iter()
        .any(|name| args.contains_key(*name))
}

/// The look with the settings, drift and movers of the call. A mistake changes nothing.
fn changed_look(look: &SceneStateSnapshot, args: &Args) -> Result<SceneStateSnapshot, String> {
    let mut look = match args.get("settings") {
        Some(settings) => change_look(look, settings)?,
        None => look.clone(),
    };
    if let Some(drift) = args.get("drift") {
        let drift = drift.as_bool().ok_or("drift must be true or false")?;
        look.movers.set_drift(drift);
    }
    if let Some(movers) = args.get("movers") {
        let movers = movers.as_object().ok_or("movers must be an object")?;
        for (path, value) in movers {
            let mover = read_mover(path, value)?;
            let known = mover.is_none() && look.movers.get(path).is_some();
            if !known && !look.can_move(path) {
                return Err(format!(
                    "{path} cannot move in this look. These can: {}",
                    movable(&look).join(", ")
                ));
            }
            look.movers.set(path, mover);
        }
    }
    Ok(look)
}

/// What the AI should know about the main visual as it is now.
fn main_look(s: &AppStoreEntity) -> Value {
    let look = s.state.live_scene_snapshot();
    let mut notes = Vec::new();
    let hits = (look.movers.0.iter())
        .any(|(path, m)| look.can_move(path) && matches!(m, Mover::Hit { .. }));
    if !s.state.audio.enabled && (hits || look.generator.generator_type.hears_music()) {
        notes.push("Music is off, so nothing moves with it. set_show with music true turns it on");
    }
    if !look.generator.is_animated {
        notes.push("The pattern stands still, as generator.isAnimated is false");
    }
    if s.look_transition_active() {
        notes
            .push("The user is blending to another look, so these values are only for this moment");
    }
    if s.state.ui.global_pause {
        notes.push("The user froze the picture");
    }
    if s.state.ui.lock_geometry {
        notes.push("Lock geometry is on, so transforms, symmetry, warp and tiling stay");
    }
    json!({
        "main_visual": look_settings(&look),
        "movers": assigned_movers(&look),
        "idle_movers": idle_movers(&look, s.state.audio.enabled),
        "can_move": movable(&look),
        "notes": notes,
    })
}

fn set_main_visual(s: &mut AppStoreEntity, changes: &mut Changes, args: &Args) -> ToolResult {
    let editing = s.state.scene_editor.draft_state.is_some();
    if let Some(undo) = args.get("undo") {
        if undo != &Value::Bool(true) || args.len() > 1 {
            return Err("For undo give only undo: true".to_string());
        }
        if editing {
            return Err(EDITING.to_string());
        }
        let (before, after) = changes.last().ok_or("You have no change to take back")?;
        if !s.state.take_back_main_look(before, after) {
            if s.state.live_scene_snapshot() == *before {
                changes.pop();
                return Err("Your last change was already taken back".to_string());
            }
            return Err(
                "The look was changed since your last change, so it stays. Only the \
                        user can undo from here"
                    .to_string(),
            );
        }
        changes.pop();
        return Ok(text(&main_look(s)));
    }

    let name = word(args, "look");
    if name.is_none() && !changes_look(args) {
        return Ok(text(&main_look(s)));
    }
    if editing {
        return Err(EDITING.to_string());
    }
    let mut look = s.state.live_scene_snapshot();
    let mut apply_media = false;
    if let Some(name) = name {
        let found = find_look(s, name)?;
        let loaded = found_state(s, &found).ok_or("That look cannot be loaded")?;
        apply_media = loaded.has_media();
        loaded.put_on(&mut look, apply_media, s.state.ui.lock_geometry);
    }
    let look = changed_look(&look, args)?;
    let mut dropped = json!([]);
    if let Some(change) = s.state.change_main_look(&look, apply_media) {
        if name.is_some() {
            dropped = dropped_movers(&change.0, &change.1);
        }
        changes.push(change);
        if changes.len() > MAX_TAKE_BACKS {
            changes.remove(0);
        }
    }
    let mut told = main_look(s);
    if name.is_some() {
        told["dropped_movers"] = dropped;
    }
    Ok(text(&told))
}

fn save_look(s: &mut AppStoreEntity, args: &Args) -> ToolResult {
    let name = word(args, "name").map(str::trim).unwrap_or_default();
    if name.is_empty() {
        return Err("name is missing".to_string());
    }
    if let Some(wanted) = word(args, "rename") {
        let Found::Saved(id) = find_look(s, wanted)? else {
            return Err("Only looks saved in the Looks panel can be renamed".to_string());
        };
        let name: String = name.chars().take(LOOK_NAME_LENGTH).collect();
        let name = name.trim_end();
        let is_taken = (s.state.snapshots.iter())
            .any(|l| l.id != id && l.name.eq_ignore_ascii_case(name))
            || (builtin_presets().iter()).any(|p| p.name.eq_ignore_ascii_case(name));
        if is_taken {
            return Err(format!("There is already a look called {name}"));
        }
        s.state.rename_snapshot(&id, name);
        return Ok(text(&json!({"id": id, "name": name})));
    }
    if s.state.scene_editor.draft_state.is_some() {
        return Err(EDITING.to_string());
    }
    // As the S key does, so it gets its picture and pad like any other.
    s.save_look();
    let id = (s.state.snapshots.last())
        .map(|look| look.id.clone())
        .ok_or("The look was not saved")?;
    let name = (s.state.name_new_look(&id, name)).ok_or("The look was not saved")?;
    s.state.notify(Some(format!("Saved {name}")));
    Ok(text(&json!({"id": id, "name": name})))
}

/// Old looks can store Off as 256 and Surprise me can turn past half a revolution.
/// Use the same wrapping as the fader. Its angle limits are slightly inside ±π.
fn setting_value(spec: &lumenlab_core::ControlSpec, stored: f64) -> f64 {
    lumenlab_core::on_slider(spec, stored).clamp(spec.min, spec.max)
}

/// The name of a pattern in the settings. One from a file has the name that its file gives it.
fn pattern_name(pattern: GeneratorType) -> Value {
    match pattern {
        GeneratorType::File(_) => json!(pattern.name()),
        _ => json!(pattern),
    }
}

/// The pattern from a file with this name or id, unless the app has one of that name itself.
fn named_file_pattern(name: &Value, current: GeneratorType) -> Option<GeneratorType> {
    if serde_json::from_value::<GeneratorType>(name.clone()).is_ok() {
        return None;
    }
    let name = name.as_str()?.trim();
    // The current one also if its file is missing, so that what was read can be sent back.
    (current.file().into_iter().chain(file_patterns()))
        .find(|p| p.name.eq_ignore_ascii_case(name) || p.id.to_string() == name)
        .map(|p| GeneratorType::File(p.id))
}

/// All settings of a look by name, such as `color.hue`.
fn look_settings(look: &SceneStateSnapshot) -> Value {
    let mut settings = Map::new();
    if let Ok(Value::Object(sections)) = serde_json::to_value(look) {
        for (section, params) in sections {
            if section == "media" || section == "movers" {
                continue;
            }
            if let Value::Object(params) = params {
                for (param, mut value) in params {
                    if matches!(param.as_str(), "own" | "patternFile") {
                        continue;
                    }
                    if value.is_f64()
                        && let Some(spec) = get_control_spec(&section, &param)
                    {
                        value = json!(setting_value(spec, value.as_f64().unwrap()));
                    }
                    settings.insert(format!("{section}.{param}"), value);
                }
            }
        }
    }
    let pattern = look.generator.generator_type;
    settings.insert("generator.type".into(), pattern_name(pattern));
    let own = pattern.file().map_or(0, |file| file.fader_count());
    for (param, value) in OWN_PARAMS.iter().zip(look.generator.own).take(own) {
        settings.insert(format!("generator.{param}"), json!(value));
    }
    Value::Object(settings)
}

fn change_look(look: &SceneStateSnapshot, settings: &Value) -> Result<SceneStateSnapshot, String> {
    let settings = settings.as_object().ok_or("settings must be an object")?;
    let mut look = look.clone();
    let pattern = settings.get("generator.type");
    let file = pattern.and_then(|p| named_file_pattern(p, look.generator.generator_type));
    if let Some(file) = file {
        look.generator.choose(file);
    }
    let mut json = serde_json::to_value(&look).map_err(|err| err.to_string())?;
    if let (Some(_), None, Some(generator)) = (pattern, file, json["generator"].as_object_mut()) {
        generator.remove("patternFile");
    }
    let mut own = look.generator.own;
    for (path, value) in settings {
        if path == "generator.type" && file.is_some() {
            continue;
        }
        if let Some(at) = path.strip_prefix("generator.").and_then(own_fader) {
            own[at] = (value.as_f64().filter(|v| (0.0..=100.0).contains(v)))
                .ok_or_else(|| format!("{path} must be from 0 to 100"))?;
            continue;
        }
        let unknown = || format!("There is no setting {path}. get_show lists them");
        let (section, param) = path.split_once('.').ok_or_else(unknown)?;
        let old = json
            .get_mut(section)
            .filter(|_| section != "media" && section != "movers")
            .and_then(|s| s.get_mut(param))
            .ok_or_else(unknown)?;
        *old = match (value.as_f64(), get_control_spec(section, param)) {
            (Some(v), Some(spec)) if !(spec.min..=spec.max).contains(&v) => {
                return Err(format!("{path} must be from {} to {}", spec.min, spec.max));
            }
            (Some(v), Some(_)) if !old.is_f64() => json!(v.round() as i64),
            (Some(v), Some(spec)) => {
                // Reapplying a read must preserve the original transition endpoints
                // and undo history, even after a JSON decimal round trip.
                let shown = setting_value(spec, old.as_f64().unwrap());
                if (shown - v).abs() <= 4.0 * f64::EPSILON * shown.abs().max(1.0) {
                    continue;
                }
                value.clone()
            }
            _ => value.clone(),
        };
    }
    let mut changed: SceneStateSnapshot = serde_json::from_value(json)
        .map_err(|err| format!("A setting has a wrong value: {err}"))?;
    changed.generator.own = own;
    Ok(changed)
}

fn output(s: &AppStoreEntity) -> Value {
    let audio = &s.state.audio;
    let projection = &s.state.projection;
    json!({
        "music": audio.enabled,
        "listens_to": audio.source,
        "sensitivity": audio.sensitivity,
        "bass": audio.reactivity.bass,
        "mids": audio.reactivity.mid,
        "highs": audio.reactivity.high,
        "blackout": projection.blackout,
        "projector_window_open": projection.output_window_open,
    })
}

/// Turns points of the shape into points of the projector picture.
fn shape_to_picture(
    s: &AppStoreEntity,
    size: [u32; 2],
    surface: &ProjectionSurface,
) -> [[f64; 3]; 3] {
    let unit_quad = ProjectionSurface::default().points;
    let size = s
        .scene
        .as_ref()
        .map_or(size, |scene| [scene.picture.width, scene.picture.height]);
    mul_3x3(
        stage_to_projector(&s.state, size),
        compute_homography(unit_quad, surface.points),
    )
}

fn describe_mask(s: &AppStoreEntity, size: [u32; 2], surface: &ProjectionSurface) -> Value {
    let to_picture = shape_to_picture(s, size, surface);
    let (lit, bounds) = match &surface.mask {
        Some(mask) => (mask.coverage(), mask.bounds()),
        None => (1.0, Some([0.0, 0.0, 1.0, 1.0])),
    };
    let area = bounds.map(|[l, t, r, b]| {
        let corners =
            [(l, t), (r, t), (r, b), (l, b)].map(|(x, y)| apply_homography(to_picture, x, y));
        let xs = corners.map(|p| p.x);
        let ys = corners.map(|p| p.y);
        let least = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
        let most = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
        [least(xs), least(ys), most(xs), most(ys)].map(|v| (v * 1000.0).round() / 1000.0)
    });
    json!({
        "lit_percent_of_shape": (lit * 10_000.0).round() / 100.0,
        "area": area,
        "has_pixel_mask": surface.mask.is_some(),
    })
}

fn describe_shape(
    s: &AppStoreEntity,
    size: [u32; 2],
    surface: &ProjectionSurface,
    ctx: &ProjectionSourceContext<'_>,
) -> Value {
    let mut shape = json!({
        "id": surface.id,
        "name": surface.name,
        "visible": surface.visible,
        "opacity": surface.opacity,
        "blend": surface.blend_mode,
        "pulse": surface.pulse,
        "look": "main",
        "mask": describe_mask(s, size, surface),
    });
    if surface.source_mode != SurfaceSourceMode::Live {
        shape["look"] = json!(get_projection_surface_source_meta(surface, ctx).label);
        if let Some(look) = get_projection_surface_scene_state(surface, ctx) {
            shape["settings"] = look_settings(&look);
            shape["movers"] = assigned_movers(&look);
            shape["idle_movers"] = idle_movers(&look, s.state.audio.enabled);
        }
    }
    shape
}

fn show(s: &AppStoreEntity, size: [u32; 2]) -> Value {
    let state = &s.state;
    let ctx = sources(s);
    let shapes: Vec<Value> = (state.projection.surfaces.iter())
        .map(|surface| describe_shape(s, size, surface, &ctx))
        .collect();
    let ready_made: Vec<&str> = ctx.builtin_presets.iter().map(|p| p.name).collect();
    let named = |id: &str, name: &str| json!({"id": id, "name": name});
    let saved: Vec<Value> = (state.snapshots.iter())
        .map(|l| {
            let mut look = named(&l.id, &l.name);
            // As the pads do: during a blend this is the look it goes to.
            if s.is_showing_look(&l.to_scene_snapshot()) {
                look["showing"] = json!(true);
            }
            look
        })
        .collect();
    let shape_looks: Vec<Value> = (state.scenes.iter())
        .map(|l| named(&l.id, &l.name))
        .collect();
    let presets: Vec<Value> = (state.user_presets.iter())
        .map(|l| named(&l.id, &l.name))
        .collect();
    let media: Vec<Value> = (state.media_library.iter())
        .map(|m| named(&m.id, &m.name))
        .collect();
    let scan = match &s.scene {
        Some(scene) => json!({
            "loaded": true,
            "has_depth": scene.depth.is_some(),
            "has_dark_detail": scene.dark_detail.is_some(),
        }),
        None => json!({
            "loaded": false,
            "note": "Without a scan only paint and area work. Ask the user to press Scan scene \
                     with camera, or Load saved scan, in the Output panel",
        }),
    };
    let mut show = main_look(s);
    let rest = json!({
        "output": output(s),
        "changing_look_beats_left": s.look_transition_beats_left().map(f64::ceil),
        "projector_picture_size": size,
        "you_may_see": {"look": s.share_look, "room": s.share_pictures},
        "user_is_editing_a_shape_look": state.scene_editor.draft_state.is_some(),
        "scan": scan,
        "shapes_bottom_to_top": shapes,
        "looks": {
            "saved": saved,
            "ready_made": ready_made,
            "on_shapes": shape_looks,
            "presets": presets,
            "media": media,
        },
    });
    if let (Value::Object(show), Value::Object(rest)) = (&mut show, rest) {
        show.extend(rest);
    }
    show
}

fn points(args: &Args) -> Result<Vec<Point2D>, String> {
    let list = match args.get("points") {
        None => return Ok(Vec::new()),
        Some(Value::Array(list)) if list.len() <= MAX_POINTS => list,
        Some(_) => {
            return Err(format!(
                "points must be a list of up to {MAX_POINTS} points"
            ));
        }
    };
    list.iter()
        .map(|p| match (p[0].as_f64(), p[1].as_f64()) {
            (Some(x), Some(y)) => Ok(Point2D::new(x, y)),
            _ => Err("Each point must be [x, y]".to_string()),
        })
        .collect()
}

fn edit_mask(s: &mut AppStoreEntity, size: [u32; 2], args: &Args) -> ToolResult {
    let surface = shape(s, args)?.clone();
    let action = word(args, "action").ok_or("action is missing")?;
    if action == "undo" {
        if !s.undo_mask() {
            return Err("There is no mask change to undo".to_string());
        }
        return Ok(text(&describe_mask(s, size, shape(s, args)?)));
    }

    let to_picture = shape_to_picture(s, size, &surface);
    let to_shape = invert_3x3(to_picture).ok_or("That shape is flat")?;
    let path: Vec<Point2D> = points(args)?
        .iter()
        .map(|p| apply_homography(to_shape, p.x, p.y))
        .collect();
    let op = match word(args, "change").unwrap_or("add") {
        "add" => MaskOp::Add,
        "remove" => MaskOp::Remove,
        "keep_only" => MaskOp::Keep,
        other => return Err(format!("Unknown change: {other}")),
    };
    let number = |name: &str, default: f64| {
        args.get(name)
            .and_then(Value::as_f64)
            .unwrap_or(default)
            .clamp(0.0, 1.0)
    };
    let needed = match action {
        "pick_object" | "pick_color" | "paint" => 1,
        "area" => 3,
        _ => 0,
    };
    if path.len() < needed {
        return Err(format!("{action} needs at least {needed} point(s)"));
    }

    let mask = match action {
        "everything" => PixelMask::empty().inverted(),
        "nothing" => PixelMask::empty(),
        "invert" => (surface.mask.as_ref()).map_or_else(PixelMask::empty, PixelMask::inverted),
        _ => {
            let selection = match action {
                "pick_object" => select(
                    s,
                    &surface.id,
                    &path,
                    PickKind::Object,
                    number("reach", 0.45),
                )?,
                "pick_color" => select(
                    s,
                    &surface.id,
                    &path,
                    PickKind::Color,
                    number("reach", 0.45),
                )?,
                "paint" => {
                    let start = apply_homography(to_picture, path[0].x, path[0].y);
                    let edge =
                        apply_homography(to_shape, start.x + number("radius", 0.01), start.y);
                    let radius = (edge.x - path[0].x).hypot(edge.y - path[0].y);
                    let mut selection = PixelMask::empty();
                    selection.paint(&path, radius.clamp(0.0005, 1.0), true);
                    selection
                }
                "area" => PixelMask::from_fn(|p| point_in_polygon(&path, p)),
                other => return Err(format!("Unknown action: {other}")),
            };
            PixelMask::combine(surface.mask.as_ref(), op, &selection)
        }
    };
    s.set_mask(&surface.id, Some(mask));
    Ok(text(&describe_mask(s, size, shape(s, args)?)))
}

/// Everything picked from any of the points.
fn select(
    s: &AppStoreEntity,
    surface_id: &str,
    path: &[Point2D],
    kind: PickKind,
    reach: f64,
) -> Result<PixelMask, String> {
    let mut selection = PixelMask::empty();
    for &at in path {
        let pick = Pick {
            surface_id: surface_id.to_string(),
            at,
            kind,
            op: MaskOp::Add,
        };
        selection = PixelMask::combine(Some(&selection), MaskOp::Add, &s.select(&pick, reach)?);
    }
    Ok(selection)
}

/// Reads one of the names that the app also uses when saving.
fn choice<T: serde::de::DeserializeOwned>(args: &Args, name: &str) -> Result<Option<T>, String> {
    args.get(name)
        .map(|v| serde_json::from_value(v.clone()).map_err(|err| format!("{name}: {err}")))
        .transpose()
}

fn set_shape(s: &mut AppStoreEntity, size: [u32; 2], args: &Args) -> ToolResult {
    let id = shape(s, args)?.id.clone();
    let name: Option<String> = choice(args, "name")?;
    let visible: Option<bool> = choice(args, "visible")?;
    let opacity: Option<f64> = choice(args, "opacity")?;
    let blend: Option<BlendMode> = choice(args, "blend")?;
    let pulse: Option<SurfacePulse> = choice(args, "pulse")?;
    if opacity.is_some_and(|value| !(0.0..=1.0).contains(&value)) {
        return Err("opacity must be from 0 to 1".to_string());
    }
    let update = |surface: &mut ProjectionSurface| {
        if let Some(name) = name {
            surface.name = name;
        }
        if let Some(visible) = visible {
            surface.visible = visible;
        }
        if let Some(opacity) = opacity {
            surface.opacity = opacity;
        }
        if let Some(blend) = blend {
            surface.blend_mode = blend;
        }
        if let Some(pulse) = pulse {
            surface.pulse = pulse;
        }
    };
    edit_shape(s, &id, args, update)?;
    Ok(text(&describe_shape(s, size, shape(s, args)?, &sources(s))))
}

#[cfg(test)]
fn set_shape_look(s: &mut AppStoreEntity, id: &str, args: &Args) -> Result<(), String> {
    edit_shape(s, id, args, |_| {})
}

fn edit_shape(
    s: &mut AppStoreEntity,
    id: &str,
    args: &Args,
    update: impl FnOnce(&mut ProjectionSurface),
) -> Result<(), String> {
    let source = choice::<String>(args, "look")?
        .map(|name| find_look(s, &name))
        .transpose()?;
    // Assigning a source can create a scene and change the selection and history.
    // Check the whole patch against its destination before any of that happens.
    let edited = if changes_look(args) {
        let base = match &source {
            Some(found) => found_state(s, found).ok_or("That look cannot be loaded")?,
            None => {
                let surface = s.state.projection.surfaces.iter().find(|o| o.id == id);
                get_projection_surface_scene_state(
                    surface.ok_or("That shape is gone")?,
                    &sources(s),
                )
                .ok_or("This shape has no look to change. Set look first")?
            }
        };
        let changed = changed_look(&base, args)?;
        (changed != base).then_some(changed)
    } else {
        None
    };
    s.state.edit_shape_look(
        id,
        |state| match &source {
            None => true,
            Some(Found::Saved(look)) => state.put_saved_look_on_shape(look, id),
            Some(Found::Source(mode, source)) => {
                state.assign_projection_surface_source(Some(id), *mode, source, None)
            }
        },
        edited,
        update,
    )
}

fn add_media(s: &mut AppStoreEntity, args: &Args) -> ToolResult {
    let path = word(args, "path").ok_or("path is missing")?;
    // Opening a network path would send the user's Windows sign-in to that computer.
    let is_network = path.replace('/', "\\").starts_with(r"\\");
    let path = Path::new(path);
    if !path.is_absolute() || is_network {
        return Err("Give the full path of a file on this computer".to_string());
    }
    if !path.is_file() {
        return Err("There is no such file".to_string());
    }
    let kind = match classify_media_path(path) {
        Some(lumenlab_io::MediaKind::Image) => MediaKind::Image,
        Some(lumenlab_io::MediaKind::Video) => MediaKind::Video,
        None => return Err("That is not a picture or video Lumen Lab can play".to_string()),
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let id = crate::new_media_id();
    let mut asset = MediaAsset::new(id.clone(), kind, path_to_file_url(path), name.clone());
    asset.persist_mode = Some("file".to_string());
    asset.added_by_ai = true;
    s.state.add_media_asset(asset, false);
    Ok(text(&json!({"id": id, "name": name})))
}

/// Whether the user allows this view. The main visual and the room are two permissions.
fn may_see(s: &AppStoreEntity, view: &str) -> Result<(), String> {
    if view != "look" {
        return (s.share_pictures.then_some(())).ok_or_else(|| NO_ROOM.to_string());
    }
    if !s.share_look {
        return Err(NO_LOOK.to_string());
    }
    let look = s.state.live_scene_snapshot();
    if s.state.scene_editor.draft_state.is_some() {
        return Err(EDITING.to_string());
    }
    if look.generator.generator_type == GeneratorType::None && !s.share_pictures {
        let id = (look.media.as_ref().map(|m| &m.id)).or(look.active_media_id.as_ref());
        let by_ai = look.media.as_ref().is_some_and(|m| m.added_by_ai)
            || (s.state.media_library.iter()).any(|m| Some(&m.id) == id && m.added_by_ai);
        if by_ai {
            return Err(AI_MEDIA.to_string());
        }
    }
    Ok(())
}

fn see(s: &AppStoreEntity, room: &Room<'_>, args: &Args) -> ToolResult {
    check_args("see", args)?;
    let view = word(args, "view").ok_or("view is missing")?;
    may_see(s, view)?;
    let area = match args.get("area") {
        None => [0.0, 0.0, 1.0, 1.0],
        Some(v) => {
            let area = [0, 1, 2, 3].map(|i| v[i].as_f64().unwrap_or(f64::NAN));
            let ok = area.iter().all(|a| (0.0..=1.0).contains(a));
            if !ok || area[2] - area[0] < 0.01 || area[3] - area[1] < 0.01 {
                return Err("area must be [left, top, right, bottom] from 0 to 1".to_string());
            }
            area
        }
    };
    let encode = |view: &ProjectorView| {
        encode_jpeg_base64(view.width, view.height, &view.rgba8, area)
            .map_err(|err| format!("No picture: {err}"))
    };
    let scanned = |view: Option<&ProjectorView>| {
        encode(view.ok_or("There is no such picture. get_show tells what the scan has")?)
    };
    let scene = s.scene.as_ref();
    let data = match view {
        "look" => encode(&render_look(s, room)?)?,
        "room" => scanned(scene.map(|s| &s.picture))?,
        "dark_detail" => scanned(scene.and_then(|s| s.dark_detail.as_ref()))?,
        "depth" => scanned(scene.and_then(|s| s.depth.as_ref()))?,
        "show" => encode(&render(s, room, None)?)?,
        "mask" => encode(&render(s, room, Some(shape(s, args)?))?)?,
        other => {
            return Err(format!(
                "Unknown view: {other}. Views: look, room, dark_detail, depth, show, mask"
            ));
        }
    };
    Ok(vec![
        json!({"type": "image", "data": data, "mimeType": "image/jpeg"}),
    ])
}

/// Draws the main visual by itself, without shapes, line up or anything of the room.
fn render_look(s: &AppStoreEntity, room: &Room<'_>) -> Result<ProjectorView, String> {
    let canvas = &s.state.canvas;
    let [w, h] = [canvas.width.max(1), canvas.height.max(1)];
    let (width, height) = (VIEW_WIDTH, (VIEW_WIDTH * h / w).max(1));
    let mut gpu = room.gpu.borrow_mut();
    let mut runtime = room.runtime.borrow_mut();
    runtime.sync_media_textures(&s.state, &mut gpu);
    let (sources, surfaces, _) = bridge::build_export_frame(
        &s.state,
        runtime.time_sec,
        &runtime.gen_clocks.live.settled(),
    );
    let stage = GpuStageConfig::full_viewport(width, height);
    let rgba8 = gpu
        .render_headless_rgba8(&sources, [width, height], &surfaces, &stage)
        .map_err(|err| err.to_string())?;
    Ok(ProjectorView {
        width,
        height,
        rgba8,
    })
}

/// Draws the projector picture, or the room with what `marked` lights.
fn render(
    s: &AppStoreEntity,
    room: &Room<'_>,
    marked: Option<&ProjectionSurface>,
) -> Result<ProjectorView, String> {
    let [w, h] = room.size.map(|v| v.max(1));
    let (width, height) = (VIEW_WIDTH, (VIEW_WIDTH * h / w).max(1));
    let size = [width, height];
    let mut gpu = room.gpu.borrow_mut();
    let mut runtime = room.runtime.borrow_mut();
    // The last call may have changed a mask or added a picture.
    runtime.sync_media_textures(&s.state, &mut gpu);
    let mut frame = bridge::build_frame(
        &s.state,
        &runtime.pulse,
        runtime.time_sec,
        // The assistant judges what it chose, not a picture partway there.
        &runtime.gen_clocks.settled(),
        size,
        Some(size),
    );
    if let Some(surface) = marked {
        let stage = &mut frame.projector_stage;
        stage.blackout = false;
        stage.pattern_mode = GpuPatternMode::Off;
        if s.scene.is_some() {
            stage.backdrop_inv_homography = Some(GpuStageConfig::unwarped_rect_inv_homography(
                size,
                [0.0, 0.0, width as f32, height as f32],
            ));
        }
        frame.projector_surfaces = bridge::mask_highlight(&frame, surface)
            .into_iter()
            .collect();
    }
    let rgba8 = gpu
        .render_headless_rgba8(
            &frame.sources,
            frame.source_size,
            &frame.projector_surfaces,
            &frame.projector_stage,
        )
        .map_err(|err| err.to_string())?;
    Ok(ProjectorView {
        width,
        height,
        rgba8,
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};
    use lumenlab_core::{AppState, SymmetryType};

    use super::*;

    const SIZE: [u32; 2] = [1920, 1080];

    fn args(value: Value) -> Args {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn mirror_discovery_tracks_visible_fader_and_hidden_spin() {
        let mut s = AppStoreEntity::new(AppState::default());
        s.state.symmetry.enabled = true;
        s.state.movers.set("symmetry.offset", Some(Mover::SPIN));
        for kind in [
            SymmetryType::MirrorX,
            SymmetryType::MirrorY,
            SymmetryType::Radial,
        ] {
            s.state.symmetry.symmetry_type = kind;
            let reply = describe_controls(&s, &Args::new()).unwrap();
            let report: Value = serde_json::from_str(reply[0]["text"].as_str().unwrap()).unwrap();
            let mirror: Vec<_> = report["controls"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|control| control["panel"] == "Mirror")
                .collect();
            assert_eq!(mirror.len(), 1);
            if kind == SymmetryType::Radial {
                assert_eq!(mirror[0]["path"], "symmetry.slices");
                assert!(
                    report["other_movers"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|m| m["path"] == "symmetry.offset" && m["active"] == false)
                );
            } else {
                assert_eq!(mirror[0]["label"], "Center offset");
                assert_eq!(mirror[0]["mover_active"], true);
            }
        }
    }

    #[test]
    fn discovery_uses_pattern_names_and_distinguishes_ripples() {
        let mut s = AppStoreEntity::new(AppState::default());
        use GeneratorType::*;
        for (pattern, name) in [
            (Fibonacci, "Thickness"),
            (Voronoi, "Softness"),
            (Grid, "Thickness"),
            (Liquid, "Softness"),
            (Fractal, "Swirl"),
            (Gates, "Twist"),
            (Ferrofluid, "Maze"),
            (FerroInk, "Maze"),
            (Filament, "Silk"),
            (IceDye, "Melt"),
            (Bark, "Ruffles"),
            (Poi, "Trail"),
            (Whip, "Trail"),
            (LightShow, "Bubbles"),
            (Plasma, "Ripples"),
        ] {
            s.state.generator.generator_type = pattern;
            let result = describe_controls(&s, &args(json!({}))).unwrap();
            let result: Value = serde_json::from_str(result[0]["text"].as_str().unwrap()).unwrap();
            let controls = result["controls"].as_array().unwrap();
            assert!(
                controls
                    .iter()
                    .any(|c| c["path"] == "generator.param2" && c["label"] == name)
            );
            assert!(
                controls
                    .iter()
                    .any(|c| c["path"] == "displacement.freq" && c["label"] == "Ripples")
            );
        }
        s.state.generator.generator_type = GeneratorType::None;
        let result = describe_controls(&s, &args(json!({}))).unwrap();
        let result: Value = serde_json::from_str(result[0]["text"].as_str().unwrap()).unwrap();
        assert!(
            !result["controls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["panel"] == "Pattern")
        );
    }

    #[test]
    fn discovery_reads_shapes_and_candidates_without_loading_or_recording_edits() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        set_shape(
            &mut s,
            SIZE,
            &args(json!({"shape_id":id,"look":"Black Crown"})),
        )
        .unwrap();
        let before = show(&s, SIZE);
        let history = s.state.history.clone();
        let query = |request| {
            let result = describe_controls(&s, &args(request)).unwrap();
            serde_json::from_str::<Value>(result[0]["text"].as_str().unwrap()).unwrap()
        };
        let oil = query(json!({"look":"Oil Lamp"}));
        assert_eq!(oil["pattern"], "lightshow");
        let shape = query(json!({"shape_id":id}));
        assert_eq!(shape["pattern"], "ferrofluid");
        let fader = |path: &str| {
            shape["controls"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["path"] == path)
                .unwrap()
        };
        assert_eq!(
            fader("transforms.scale")["mover_idle_reason"],
            "Music is off"
        );
        assert_eq!(fader("color.posterize")["displayed_value"], "Off");
        assert_eq!(fader("color.posterize")["setting_value"], 33.0);
        assert_eq!(fader("animation.bpm")["scope"], "show");
        assert!(describe_controls(&s, &args(json!({"shape_id":id,"look":"Oil Lamp"}))).is_err());
        assert_eq!(show(&s, SIZE), before);
        assert_eq!(s.state.history, history);
        s.state.generator.generator_type = GeneratorType::Filament;
        s.state
            .movers
            .set("generator.spikes", Some(Mover::Spin { speed: 1.0 }));
        let result = describe_controls(&s, &Args::new()).unwrap();
        let result: Value = serde_json::from_str(result[0]["text"].as_str().unwrap()).unwrap();
        assert!(
            result["other_movers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["path"] == "generator.spikes" && m["active"] == false)
        );
    }

    fn hue(s: &AppStoreEntity, scene: usize) -> Option<f64> {
        look_settings(&s.state.scenes[scene].state)["color.hue"].as_f64()
    }

    mod numeric_replay {
        use super::*;

        #[test]
        fn replaying_main_and_shape_settings_preserves_stored_values_and_history() {
            for randomize in [false, true] {
                let mut s = AppStoreEntity::new(AppState::default());
                if randomize {
                    s.state.randomize_with_seed(1);
                }
                let before = s.state.live_scene_snapshot();
                let depth = s.state.history.undo_len();
                let mut changes = Changes::new();
                let read = main(&mut s, &mut changes, json!({})).unwrap();
                let settings = &read["main_visual"];
                if randomize {
                    let angle = settings["transforms.rotation"].as_f64().unwrap();
                    let wrapped = before.transforms.rotation - std::f64::consts::TAU;
                    assert!((angle - wrapped).abs() < 1e-12);
                } else {
                    assert_eq!(settings["color.posterize"], 33.0);
                }
                main(&mut s, &mut changes, json!({"settings": settings})).unwrap();
                assert_eq!(s.state.live_scene_snapshot(), before);
                assert_eq!(s.state.history.undo_len(), depth);
                assert!(changes.is_empty());

                let id = s.add_mask_shape(None);
                let edit = args(json!({"shape_id": id, "settings": {"color.hue": 0.4}}));
                set_shape(&mut s, SIZE, &edit).unwrap();
                let original = s.state.scenes[0].state.clone();
                let shape = &show(&s, SIZE)["shapes_bottom_to_top"][0];
                let replay = args(json!({"shape_id": id, "settings": shape["settings"]}));
                set_shape(&mut s, SIZE, &replay).unwrap();
                assert_eq!(s.state.scenes[0].state, original);
            }
        }

        #[test]
        fn angle_boundaries_replay_but_out_of_range_edits_are_rejected() {
            let mut look = AppState::default().live_scene_snapshot();
            for angle in [std::f64::consts::PI, -std::f64::consts::PI] {
                look.transforms.rotation = angle;
                assert_eq!(change_look(&look, &look_settings(&look)).unwrap(), look);
            }
            for bad in [
                json!({"color.posterize": 34}),
                json!({"transforms.rotation": 7}),
            ] {
                assert!(change_look(&look, &bad).is_err());
            }
            let edits = json!({"color.posterize": 8, "transforms.rotation": 1.0});
            let changed = change_look(&look, &edits).unwrap();
            assert_eq!(changed.color.posterize, 8.0);
            assert_eq!(changed.transforms.rotation, 1.0);
        }
    }

    #[test]
    fn changes_settings_and_refuses_wrong_ones() {
        let look = AppState::default().live_scene_snapshot();
        let changes = json!({"color.hue": 0.6, "generator.type": "plasma", "symmetry.slices": 6});
        let settings = look_settings(&change_look(&look, &changes).unwrap());
        assert_eq!(settings["color.hue"], 0.6);
        assert_eq!(settings["generator.type"], "plasma");
        assert_eq!(settings["symmetry.slices"].as_f64(), Some(6.0));

        for bad in [
            json!({"color.nothing": 1}),
            json!({"media.src": "file"}),
            json!({"generator.type": "lasers"}),
            json!({"color.hue": "red"}),
            json!({"color.hue": 40}),
        ] {
            assert!(change_look(&look, &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_pattern_from_a_file_is_picked_by_its_name() {
        let text = r#"/*{"lumenPattern": 1, "id": "00000000000c0001", "name": "Tool Rings",
            "faders": [{"name": "Tilt", "default": 20}]}*/
            fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(p, 0.0); }"#;
        let pattern = lumenlab_core::FilePattern::read(text).unwrap();
        let pattern = lumenlab_core::add_file_pattern(pattern);
        let look = SceneStateSnapshot::default();
        let pick = json!({"generator.type": "tool rings"});
        let picked = change_look(&look, &pick).unwrap();
        assert_eq!(
            picked.generator.generator_type,
            GeneratorType::File(pattern.id)
        );
        assert_eq!(picked.generator.own[0], 20.0);
        let settings = look_settings(&picked);
        assert_eq!(settings["generator.type"], "Tool Rings");
        assert_eq!(settings["generator.own1"], 20.0);
        assert!(settings.get("generator.own2").is_none());
        assert_eq!(change_look(&picked, &settings).unwrap(), picked);

        let tilted = change_look(&picked, &json!({"generator.own1": 70})).unwrap();
        assert_eq!(tilted.generator.own[0], 70.0);
        assert!(change_look(&picked, &json!({"generator.own1": 101})).is_err());
        assert!(change_look(&look, &json!({"generator.type": "Unknown"})).is_err());
        for other in ["plasma", "none"] {
            let left = change_look(&picked, &json!({"generator.type": other})).unwrap();
            assert_eq!(json!(left.generator.generator_type), other);
        }
    }

    #[test]
    fn a_shape_gets_its_own_look_before_it_changes() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(Some("Gold".to_string()));
        let main = s.state.live_scene_snapshot();
        set_shape_look(&mut s, &id, &args(json!({"settings": {"color.hue": 0.4}}))).unwrap();
        assert_eq!(s.state.live_scene_snapshot(), main);
        assert_eq!(s.state.scenes.len(), 1);
        assert_eq!(hue(&s, 0), Some(0.4));

        let look = s.state.scenes[0].id.clone();
        let other = s.add_mask_shape(None);
        assert!(s.state.assign_scene_to_surface(&look, Some(&other)));
        set_shape_look(
            &mut s,
            &other,
            &args(json!({"settings": {"color.hue": 0.8}})),
        )
        .unwrap();
        assert_eq!(s.state.scenes.len(), 2);
        assert_eq!((hue(&s, 0), hue(&s, 1)), (Some(0.4), Some(0.8)));
    }

    #[test]
    fn finds_looks_by_name() {
        let s = AppStoreEntity::new(AppState::default());
        let found = find_look(&s, "black crown").unwrap();
        assert_eq!(
            found,
            Found::Source(SurfaceSourceMode::Builtin, "1".to_string())
        );
        assert!(found_state(&s, &found).is_some());
        assert!(find_look(&s, "0").is_err());
    }

    fn main(s: &mut AppStoreEntity, changes: &mut Changes, call: Value) -> Result<Value, String> {
        let content = set_main_visual(s, changes, &args(call))?;
        Ok(serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap())
    }

    fn save(s: &mut AppStoreEntity, call: Value) -> Result<Value, String> {
        let content = save_look(s, &args(call))?;
        Ok(serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap())
    }

    #[test]
    fn makes_settings_move_and_reads_what_moves() {
        let mut s = AppStoreEntity::new(AppState::default());
        let mut changes = Changes::new();
        let call = json!({"drift": true, "movers": {
            "transforms.scale": {"type": "hit", "part": "bass", "amount": 30},
            "color.hue": {"type": "spin", "speed": 4},
            "effects.solarize": null
        }});
        let told = main(&mut s, &mut changes, call).unwrap();
        assert_eq!(told["movers"]["transforms.scale"]["part"], "bass");
        assert_eq!(told["movers"]["color.hue"]["speed"].as_f64(), Some(4.0));
        assert_eq!(told["movers"]["transforms.x"]["type"], "spin");
        assert!(told["movers"].get("effects.solarize").is_none());
        let can_move = told["can_move"].as_array().unwrap();
        assert!(can_move.contains(&json!("effects.bloom")));
        assert!(!can_move.contains(&json!("generator.spikes")));
        assert!(told["notes"].to_string().contains("Music is off"));
        assert_eq!(
            s.state.movers.get("transforms.scale").unwrap(),
            Mover::Hit {
                part: HitPart::Bass,
                amount: 30.0
            }
        );

        let take_away = json!({"drift": false, "movers": {"color.hue": null}});
        let told = main(&mut s, &mut changes, take_away).unwrap();
        assert!(told["movers"].get("transforms.x").is_none());
        assert!(told["movers"].get("color.hue").is_none());

        let before = s.state.live_scene_snapshot();
        for (bad, says) in [
            (
                json!({"movers": {"generator.spikes": {"type": "spin"}}}),
                "These can",
            ),
            (
                json!({"movers": {"animation.bpm": {"type": "spin"}}}),
                "These can",
            ),
            (
                json!({"movers": {"color.hue": {"type": "wobble"}}}),
                "give null",
            ),
            (
                json!({"movers": {"color.hue": {"type": "hit", "part": "snare"}}}),
                "highs",
            ),
            (
                json!({"movers": {"color.hue": {"type": "spin", "speed": 900}}}),
                "from -50 to 50",
            ),
            (
                json!({"movers": {"color.hue": {"type": "hit", "amount": -1}}}),
                "from 0 to 100",
            ),
            (
                json!({"settings": {"color.hue": 0.2}, "drift": "yes"}),
                "true or false",
            ),
        ] {
            let error = main(&mut s, &mut changes, bad.clone()).unwrap_err();
            assert!(error.contains(says), "{bad}: {error}");
        }
        assert_eq!(
            s.state.live_scene_snapshot(),
            before,
            "a mistake changes nothing"
        );
        assert!(check_args("set_main_visual", &args(json!({"mover": {}}))).is_err());

        // A shape gets movers in the same way.
        let id = s.add_mask_shape(None);
        let call = args(json!({"movers": {"transforms.x": {"type": "spin"}}}));
        set_shape_look(&mut s, &id, &call).unwrap();
        assert!(s.state.scenes[0].state.movers.get("transforms.x").is_some());
        assert_eq!(s.state.live_scene_snapshot(), before);
    }

    #[test]
    fn saves_lists_loads_and_renames_looks_without_losing_any() {
        let mut s = AppStoreEntity::new(AppState::default());
        let mut changes = Changes::new();
        s.state.add_snapshot();
        let pressed_s = s.state.snapshots[0].clone();
        main(
            &mut s,
            &mut changes,
            json!({"settings": {"color.hue": 0.6}}),
        )
        .unwrap();
        let undo_steps = s.state.history.undo_len();
        let saved = save(&mut s, json!({"name": "Deep water"})).unwrap();
        assert_eq!(saved["name"], "Deep water");
        assert_eq!(s.state.history.undo_len(), undo_steps);
        let again = save(&mut s, json!({"name": "Deep water"})).unwrap();
        assert_eq!(again["name"], "Deep water (2)");
        let ready = save(&mut s, json!({"name": "Black Crown"})).unwrap();
        assert_eq!(ready["name"], "Black Crown (2)");
        // Looks are found by name in any case, so capitals do not make a name free.
        for (name, expected) in [
            ("deep water", "deep water (3)"),
            ("DEEP WATER (2)", "DEEP WATER (2) (2)"),
            ("black crown", "black crown (3)"),
        ] {
            let other = save(&mut s, json!({"name": name})).unwrap();
            assert_eq!(other["name"], expected);
            let id = other["id"].as_str().unwrap().to_string();
            assert_eq!(find_look(&s, expected), Ok(Found::Saved(id.clone())));
            s.state.snapshots.retain(|look| look.id != id);
        }
        // They are looks like any other, so they get pads and pictures.
        assert!(s.looks().iter().any(|l| l.name == "Deep water"));

        let listed = show(&s, SIZE)["looks"]["saved"].clone();
        assert_eq!(listed.as_array().unwrap().len(), 4);
        assert_eq!(listed[0]["name"], pressed_s.name.as_str());
        assert_eq!(listed[1]["showing"], true);

        main(&mut s, &mut changes, json!({"look": "Black Crown"})).unwrap();
        assert_ne!(s.state.color.hue, 0.6);
        main(&mut s, &mut changes, json!({"look": "deep WATER"})).unwrap();
        assert_eq!(s.state.color.hue, 0.6);

        assert!(save(&mut s, json!({"name": " "})).is_err());
        let taken = json!({"name": "deep water", "rename": pressed_s.name});
        assert!(save(&mut s, taken).is_err());
        assert!(save(&mut s, json!({"name": "Mine", "rename": "Black Crown"})).is_err());
        save(&mut s, json!({"name": "Low tide", "rename": "Deep water"})).unwrap();
        assert_eq!(s.state.snapshots[1].name, "Low tide");
        assert_eq!(s.state.snapshots.len(), 4);
        assert_eq!(s.state.snapshots[0], pressed_s);

        // A saved look also goes on a shape.
        let id = s.add_mask_shape(None);
        let on_shape = args(json!({"shape_id": id, "look": "Low tide"}));
        set_shape(&mut s, SIZE, &on_shape).unwrap();
        assert_eq!(hue(&s, 0), Some(0.6));
    }

    #[test]
    fn takes_back_its_own_changes_and_nothing_of_the_user() {
        let mut s = AppStoreEntity::new(AppState::default());
        let mut changes = Changes::new();
        let undo = json!({"undo": true});
        assert!(main(&mut s, &mut changes, undo.clone()).is_err());
        let start = s.state.live_scene_snapshot();

        // Right after the user's own change, and still a step of its own.
        s.state.set_color(|c| c.sat = 20.0);
        let users = s.state.live_scene_snapshot();
        main(
            &mut s,
            &mut changes,
            json!({"settings": {"color.hue": 0.3}}),
        )
        .unwrap();
        let first = s.state.live_scene_snapshot();
        main(&mut s, &mut changes, json!({"drift": true})).unwrap();
        main(&mut s, &mut changes, undo.clone()).unwrap();
        assert_eq!(s.state.live_scene_snapshot(), first);
        main(&mut s, &mut changes, undo.clone()).unwrap();
        assert_eq!(s.state.live_scene_snapshot(), users);
        assert!(main(&mut s, &mut changes, undo.clone()).is_err());
        assert!(s.state.undo());
        assert_eq!(s.state.live_scene_snapshot(), start);

        // The normal Undo takes back a change of the AI, and the next edit is apart from it.
        main(
            &mut s,
            &mut changes,
            json!({"settings": {"color.hue": 0.3}}),
        )
        .unwrap();
        s.state.set_color(|c| c.sat = 30.0);
        assert!(s.state.undo());
        assert_eq!(s.state.color.hue, 0.3);
        assert!(s.state.undo());
        assert_eq!(s.state.live_scene_snapshot(), start);
        let error = main(&mut s, &mut changes, undo.clone()).unwrap_err();
        assert!(error.contains("already"), "{error}");

        // What the user changed since stays.
        main(
            &mut s,
            &mut changes,
            json!({"settings": {"color.hue": 0.3}}),
        )
        .unwrap();
        s.state.set_color(|c| c.sat = 40.0);
        let users = s.state.live_scene_snapshot();
        assert!(main(&mut s, &mut changes, undo.clone()).is_err());
        assert_eq!(s.state.live_scene_snapshot(), users);
        // Also a change that left no step of undo, such as from a MIDI knob.
        main(
            &mut s,
            &mut changes,
            json!({"settings": {"color.light": 1.4}}),
        )
        .unwrap();
        s.state.set_numeric_param("color", "sat", 45.0, false);
        assert!(main(&mut s, &mut changes, undo.clone()).is_err());
        assert_eq!(s.state.color.sat, 45.0);
        s.state.set_numeric_param("color", "sat", 40.0, false);

        // Something else done since does not get undone with it.
        s.add_mask_shape(None);
        main(&mut s, &mut changes, undo).unwrap();
        assert_eq!(s.state.live_scene_snapshot(), users);
        assert_eq!(s.state.projection.surfaces.len(), 1);
    }

    #[test]
    fn undo_also_brings_back_a_picture() {
        let mut s = AppStoreEntity::new(AppState::default());
        let mut changes = Changes::new();
        let asset = MediaAsset::new("1", MediaKind::Image, "a.png", "a.png");
        s.state.add_media_asset(asset, true);
        s.state.generator.generator_type = GeneratorType::None;
        let start = s.state.live_scene_snapshot();
        let other = MediaAsset::new("2", MediaKind::Image, "b.png", "b.png");
        s.state.add_media_asset(other, false);
        main(&mut s, &mut changes, json!({"look": "b.png"})).unwrap();
        assert_eq!(s.state.active_media_id.as_deref(), Some("2"));
        assert!(s.state.undo());
        assert_eq!(s.state.live_scene_snapshot(), start);
        assert!(s.state.redo());
        assert_eq!(s.state.active_media_id.as_deref(), Some("2"));
    }

    #[test]
    fn the_room_stays_private_when_only_the_picture_is_allowed() {
        let mut s = AppStoreEntity::new(AppState::default());
        let views = ["room", "dark_detail", "depth", "show", "mask"];
        for view in views.into_iter().chain(["look"]) {
            assert!(may_see(&s, view).is_err(), "{view}");
        }
        s.share_look = true;
        assert!(may_see(&s, "look").is_ok());
        for view in views {
            assert_eq!(may_see(&s, view), Err(NO_ROOM.to_string()), "{view}");
        }
        s.share_look = false;
        s.share_pictures = true;
        assert!(may_see(&s, "look").is_err());
        assert!(may_see(&s, "show").is_ok());

        // A file that the AI chose itself could be a saved scan.
        s.share_look = true;
        s.share_pictures = false;
        let file = std::env::temp_dir().join(format!("lumen-ai-{}.png", std::process::id()));
        std::fs::write(&file, b"png").unwrap();
        let mut changes = Changes::new();
        add_media(&mut s, &args(json!({"path": file}))).unwrap();
        let name = s.state.media_library[0].name.clone();
        let call = json!({"look": name, "settings": {"generator.type": "none"}});
        main(&mut s, &mut changes, call).unwrap();
        assert_eq!(may_see(&s, "look"), Err(AI_MEDIA.to_string()));
        // Also after it was saved and loaded again.
        let saved = serde_json::to_string(&s.state.media_library).unwrap();
        s.state.media_library = serde_json::from_str(&saved).unwrap();
        assert_eq!(may_see(&s, "look"), Err(AI_MEDIA.to_string()));
        s.share_pictures = true;
        assert!(may_see(&s, "look").is_ok());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_look_on_a_shape_that_is_being_edited_is_left_alone() {
        let mut s = AppStoreEntity::new(AppState::default());
        let mut changes = Changes::new();
        let id = s.add_mask_shape(None);
        set_shape_look(&mut s, &id, &args(json!({"settings": {"color.hue": 0.4}}))).unwrap();
        s.state.scene_editor.draft_state = Some(s.state.scenes[0].state.clone());
        let change = json!({"settings": {"color.hue": 0.9}});
        assert_eq!(main(&mut s, &mut changes, change), Err(EDITING.to_string()));
        assert!(save(&mut s, json!({"name": "No"})).is_err());
        assert_eq!(hue(&s, 0), Some(0.4));
    }

    #[test]
    fn names_requests_for_the_user() {
        let name = |tool: &str, call: Value| request_name(tool, &args(call));
        assert_eq!(name("save_look", json!({})), "Save or rename a look");
        assert_eq!(name("see", json!({"view": "look"})), "View live output");
        assert_eq!(
            name("see", json!({"view": "dark_detail"})),
            "View dark detail"
        );
        // Nothing that a client made up reaches the panel.
        assert_eq!(name("see", json!({"view": "made up"})), "Look");
        assert_eq!(name("made up", json!({})), "Unknown tool");
    }

    #[test]
    fn show_queries_use_the_read_only_dispatch_path() {
        for tool in tools() {
            let name = tool["name"].as_str().unwrap();
            let annotated_read_only = tool["annotations"]["readOnlyHint"] == true;
            assert_eq!(is_read_only(name), annotated_read_only, "{name}");
        }
    }

    #[gpui_kit::test]
    fn repeated_reads_do_not_schedule_store_notifications(cx: &mut TestAppContext) {
        use lumenlab_gpu::GpuBackendPreference;
        let store = cx.new(|_| AppStoreEntity::new(AppState::default()));
        let file = std::env::temp_dir().join("lumenlab-quiet-reads.json");
        let runtime = RefCell::new(EngineRuntime::new(file));
        let gpu = RefCell::new(GpuEngine::new(GpuBackendPreference::Auto).unwrap());
        // Saving and redrawing both hang on this notification.
        let told = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = told.clone();
        let _seen = cx.update(|cx| cx.observe(&store, move |_, _| count.set(count.get() + 1)));
        let ask = |cx: &mut TestAppContext, name: &str, call: Value| {
            let room = Room {
                gpu: &gpu,
                runtime: &runtime,
                size: SIZE,
            };
            let result = cx.update(|cx| {
                let mut changes = Changes::new();
                answer(&store, &room, &mut changes, name, &args(call), cx)
            });
            cx.run_until_parked();
            let last = cx.update(|cx| store.read(cx).last_request.clone()).unwrap();
            assert_eq!(last.failed, result.is_err());
            assert_eq!(last.name, request_name(name, &Args::new()));
        };
        for _ in 0..20 {
            ask(cx, "get_show", json!({}));
            ask(cx, "describe_controls", json!({"look": "Oil Lamp"}));
        }
        assert_eq!(told.get(), 0);
        ask(cx, "set_main_visual", json!({"look": "Oil Lamp"}));
        assert_eq!(told.get(), 1);
    }

    #[test]
    fn wrong_values_are_refused_and_not_passed_over() {
        for (name, call) in [
            ("set_show", json!({"blackout": "no"})),
            ("set_show", json!({"music": "yes"})),
            ("set_show", json!({"sensitivity": 99})),
            ("set_main_visual", json!({"look": 5})),
            ("save_look", json!({"name": "A", "rename": 5})),
            ("edit_mask", json!({"shape_id": "a", "action": "melt"})),
        ] {
            assert!(check_args(name, &args(call.clone())).is_err(), "{call}");
        }
        let good = json!({"blackout": true, "music": false, "sensitivity": 3});
        assert!(check_args("set_show", &args(good)).is_ok());
    }

    #[test]
    fn buttons_send_what_the_tools_take() {
        let mut s = AppStoreEntity::new(AppState::default());
        let mut changes = Changes::new();
        let read = |s: &AppStoreEntity| {
            let reply = describe_controls(s, &Args::new()).unwrap();
            serde_json::from_str::<Value>(reply[0]["text"].as_str().unwrap()).unwrap()["buttons"]
                .clone()
        };
        let rows = read(&s).as_array().unwrap().len();
        assert_eq!(rows, 5);
        for row in 0..rows {
            for option in 0..read(&s)[row]["options"].as_array().unwrap().len() {
                let button = read(&s)[row]["options"][option].clone();
                assert!(button["label"].is_string(), "{button}");
                check_args("set_main_visual", &args(button["send"].clone())).unwrap();
                main(&mut s, &mut changes, button["send"].clone()).unwrap();
                let now = read(&s)[row]["options"].clone();
                let selected = |o: &Value| o["selected"] == true;
                assert!(selected(&now[option]), "{button}");
                assert_eq!(
                    now.as_array()
                        .unwrap()
                        .iter()
                        .filter(|o| selected(o))
                        .count(),
                    1
                );
            }
        }
        assert_eq!(s.state.tiling.scale, 2.0);
    }

    #[test]
    fn the_show_and_the_controls_agree_on_idle_movers() {
        let mut s = AppStoreEntity::new(AppState::default());
        s.state.symmetry.enabled = true;
        s.state.symmetry.symmetry_type = SymmetryType::Radial;
        s.state.movers.set("symmetry.offset", Some(Mover::SPIN));
        s.state.movers.set("color.hue", Some(Mover::SPIN));
        s.state.movers.set("transforms.scale", Some(Mover::HIT));
        for music in [false, true] {
            s.state.audio.enabled = music;
            let idle = show(&s, SIZE)["idle_movers"].clone();
            assert!(idle["symmetry.offset"].is_string());
            assert!(idle["color.hue"].is_null());
            assert_eq!(idle["transforms.scale"].is_string(), !music);
            let reply = describe_controls(&s, &Args::new()).unwrap();
            let told: Value = serde_json::from_str(reply[0]["text"].as_str().unwrap()).unwrap();
            for control in told["controls"].as_array().unwrap() {
                let path = control["path"].as_str().unwrap();
                if !control["mover"].is_null() {
                    assert_eq!(control["mover_idle_reason"], idle[path], "{path}");
                }
            }
            for other in told["other_movers"].as_array().unwrap() {
                assert_eq!(other["idle_reason"], idle[other["path"].as_str().unwrap()]);
            }
        }
    }

    #[test]
    fn loading_a_look_tells_which_movers_it_dropped() {
        let mut s = AppStoreEntity::new(AppState::default());
        s.state.generator.generator_type = GeneratorType::Filament;
        s.state.movers = lumenlab_core::Movers::only([]);
        s.state.movers.set("generator.param2", Some(Mover::SPIN));
        s.state.movers.set("color.hue", Some(Mover::SPIN));
        let mut changes = Changes::new();
        let keep = json!({"look": "Oil Lamp", "movers": {"color.hue": Mover::SPIN}});
        let told = main(&mut s, &mut changes, keep).unwrap();
        let dropped = told["dropped_movers"].as_array().unwrap();
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0]["label"], "Silk");
        assert!(dropped[0]["now"].is_null());
        let told = main(
            &mut s,
            &mut changes,
            json!({"settings": {"color.hue": 0.1}}),
        )
        .unwrap();
        assert!(told.get("dropped_movers").is_none());
    }

    #[test]
    fn loading_a_look_again_adds_no_copy_and_spares_the_library() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        let put = |s: &mut AppStoreEntity, call: Value| {
            let mut call = args(call);
            call.insert("shape_id".into(), json!(id));
            set_shape(s, SIZE, &call).unwrap();
        };
        for _ in 0..3 {
            put(&mut s, json!({"look": "Oil Lamp"}));
            put(&mut s, json!({"look": "Black Crown"}));
        }
        assert_eq!(s.state.scenes.len(), 2);
        // Oil Lamp is in the library but on no shape now, so an edit of it makes a copy.
        let library = s.state.scenes.clone();
        put(
            &mut s,
            json!({"look": "Oil Lamp", "settings": {"color.hue": 0.4}}),
        );
        assert_eq!(s.state.scenes[..2], library);
        assert_eq!(s.state.scenes.len(), 3);
        assert!(s.state.undo());
        assert_eq!(s.state.scenes, library);
    }

    #[test]
    fn advertised_mirror_and_bend_choices_work_on_main_and_shapes() {
        let tools = tools();
        let properties = |name: &str| {
            let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
            &tool["inputSchema"]["properties"]
        };
        let shape = properties("set_shape");
        let settings = &properties("set_main_visual")["settings"];
        assert_eq!(settings, &shape["settings"]);
        let fields = &settings["properties"];
        assert_eq!(fields["symmetry.enabled"]["type"], "boolean");
        assert_eq!(
            shape["pulse"]["enum"],
            json!(["off", "bass", "mid", "high"])
        );

        let mut s = AppStoreEntity::new(AppState::default());
        let mut changes = Changes::new();
        let id = s.add_mask_shape(None);
        // Give the shape an independent source. Echoing main leaves it linked.
        set_shape(
            &mut s,
            SIZE,
            &args(json!({"shape_id": id, "look": "Oil Lamp"})),
        )
        .unwrap();
        for (path, expected) in [
            ("symmetry.type", json!(["radial", "mirrorX", "mirrorY"])),
            ("warp.type", json!(["none", "polar", "log-polar"])),
        ] {
            assert_eq!(fields[path]["enum"], expected);
            for value in fields[path]["enum"].as_array().unwrap() {
                let patch = json!({"symmetry.enabled": true, (path): value});
                let result = main(&mut s, &mut changes, json!({"settings": patch})).unwrap();
                assert_eq!(&result["main_visual"][path], value);
                let call = args(json!({"shape_id": id, "settings": patch}));
                let content = set_shape(&mut s, SIZE, &call).unwrap();
                let result: Value =
                    serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                assert_eq!(&result["settings"][path], value);
            }
        }
    }

    #[test]
    fn starts_with_looks_unless_there_is_a_scan() {
        assert!(instructions(false).contains("save_look"));
        assert!(instructions(false).find("looks") < instructions(false).find("shapes"));
        assert!(instructions(true).find("shape") < instructions(true).find("set_main_visual"));
        for text in [instructions(false), instructions(true)] {
            assert!(text.contains("strobing"));
        }
    }

    #[test]
    fn masks_areas_of_the_picture() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        let square = json!([[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]]);
        let area = args(json!({"shape_id": id, "action": "area", "points": square}));
        edit_mask(&mut s, SIZE, &area).unwrap();
        let mask = describe_mask(&s, SIZE, shape(&s, &area).unwrap());
        let lit = mask["lit_percent_of_shape"].as_f64().unwrap();
        assert!((lit - 25.0).abs() < 0.2, "{mask}");
        assert!((mask["area"][0].as_f64().unwrap() - 0.25).abs() < 0.002);

        let pick = json!({"shape_id": id, "action": "pick_object", "points": [[0.5, 0.5]]});
        assert!(edit_mask(&mut s, SIZE, &args(pick)).is_err());
        let undo = args(json!({"shape_id": id, "action": "undo"}));
        edit_mask(&mut s, SIZE, &undo).unwrap();
        assert!(edit_mask(&mut s, SIZE, &undo).is_err());
    }
}

#[cfg(test)]
mod shape_edit_tests {
    use super::*;
    use lumenlab_core::AppState;

    const SIZE: [u32; 2] = [1920, 1080];

    #[test]
    fn rejected_shape_edits_never_assign_the_requested_look() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        let other = s.add_mask_shape(None);
        let scene = s
            .state
            .capture_projection_surface_as_scene(Some(&other), None)
            .unwrap();
        s.state.scene_editor.active_scene_id = Some(scene);
        s.state.scene_editor.draft_state = Some(s.state.scenes[0].state.clone());
        let projection = s.state.projection.clone();
        let scenes = s.state.scenes.clone();
        let editor = s.state.scene_editor.clone();
        let undo = s.state.history.undo_len();
        let redo = s.state.history.redo_len();
        for mut request in [
            json!({"settings": {"warp.type": "logpolar"}}),
            json!({"movers": {"generator.spikes": {"type": "spin", "speed": 3}}}),
            json!({"settings": {"color.hue": 0.2}, "opacity": 2}),
            json!({"drift": "yes"}),
        ] {
            request["shape_id"] = json!(id);
            request["look"] = json!("Oil Lamp");
            assert!(set_shape(&mut s, SIZE, request.as_object().unwrap()).is_err());
            assert_eq!(s.state.projection, projection);
            assert_eq!(s.state.scenes, scenes);
            assert_eq!(s.state.scene_editor, editor);
            assert_eq!(s.state.history.undo_len(), undo);
            assert_eq!(s.state.history.redo_len(), redo);
        }
    }

    #[test]
    fn combined_shape_edit_checks_movers_against_the_destination() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        let before = s.state.live_scene_snapshot();
        let projection = s.state.projection.clone();
        let scenes = s.state.scenes.clone();
        let depth = s.state.history.undo_len();
        let request = json!({
            "shape_id": id, "look": "Black Crown", "opacity": 0.6,
            "settings": {"color.hue": 0.2},
            "movers": {"generator.spikes": {"type": "spin", "speed": 3}}
        });
        let args = request.as_object().unwrap();
        set_shape(&mut s, SIZE, args).unwrap();
        let surface = shape(&s, args).unwrap();
        let look = get_projection_surface_scene_state(surface, &sources(&s)).unwrap();
        assert_eq!(surface.opacity, 0.6);
        assert_eq!(look.color.hue, 0.2);
        assert!(look.mover("generator.spikes").is_some());
        assert_eq!(s.state.live_scene_snapshot(), before);
        let after = s.state.projection.clone();
        let edited = s.state.scenes.clone();
        assert_eq!(s.state.history.undo_len(), depth + 1);
        assert!(s.state.undo());
        assert_eq!(s.state.projection, projection);
        assert_eq!(s.state.scenes, scenes);
        assert!(s.state.redo());
        assert_eq!(s.state.projection, after);
        assert_eq!(s.state.scenes, edited);
        assert_eq!(s.state.live_scene_snapshot(), before);
    }

    #[test]
    fn shared_copy_and_private_hue_each_have_one_step_and_keep_mask_edits() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        let other = s.add_mask_shape(None);
        let shared = s
            .state
            .capture_projection_surface_as_scene(Some(&id), None)
            .unwrap();
        assert!(s.state.assign_scene_to_surface(&shared, Some(&other)));
        let before = s.state.projection.clone();
        let scenes = s.state.scenes.clone();
        let depth = s.state.history.undo_len();
        let request = json!({"shape_id": id, "settings": {"color.hue": 0.4}, "opacity": 0.6});
        set_shape(&mut s, SIZE, request.as_object().unwrap()).unwrap();
        let copy = s.state.projection.clone();
        let copied = s.state.scenes.clone();
        assert_eq!(copied.len(), scenes.len() + 1);
        assert_eq!(copied[0], scenes[0]);
        assert_eq!(s.state.history.undo_len(), depth + 1);
        let hue = json!({"shape_id": id, "settings": {"color.hue": 0.8}});
        let args = hue.as_object().unwrap();
        set_shape(&mut s, SIZE, args).unwrap();
        let edited = s.state.scenes.clone();
        assert_eq!(s.state.history.undo_len(), depth + 2);
        let mask = PixelMask::empty().inverted();
        s.set_mask(&id, Some(mask.clone()));
        assert!(s.state.undo());
        assert_eq!(s.state.scenes, copied);
        assert_eq!(shape(&s, args).unwrap().mask.as_ref(), Some(&mask));
        assert!(s.state.undo());
        assert_eq!(s.state.scenes, scenes);
        assert_eq!(shape(&s, args).unwrap().mask.as_ref(), Some(&mask));
        assert_eq!(
            s.state.projection.selected_surface_id,
            before.selected_surface_id
        );
        assert_eq!(shape(&s, args).unwrap().source_id, shared);
        assert!(s.state.redo());
        assert_eq!(s.state.scenes, copied);
        assert_eq!(
            s.state.projection.selected_surface_id,
            copy.selected_surface_id
        );
        assert!(s.state.redo());
        assert_eq!(s.state.scenes, edited);
        assert_eq!(shape(&s, args).unwrap().mask.as_ref(), Some(&mask));
        set_shape(&mut s, SIZE, args).unwrap();
        assert_eq!(s.state.history.undo_len(), depth + 2);
        assert!(s.undo_mask());
        assert_eq!(shape(&s, args).unwrap().mask, Some(PixelMask::empty()));
        assert_eq!(s.state.scenes, edited);
    }

    #[test]
    fn echoing_main_keeps_the_shape_linked_and_selection_intact() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        s.add_mask_shape(None);
        let before = s.state.projection.clone();
        let history = s.state.history.clone();
        let hue = s.state.live_scene_snapshot().color.hue;
        let request = json!({"shape_id": id, "look": "main", "settings": {"color.hue": hue}});
        set_shape(&mut s, SIZE, request.as_object().unwrap()).unwrap();
        assert_eq!(s.state.projection, before);
        assert!(s.state.scenes.is_empty());
        assert_eq!(s.state.history, history);
    }

    #[test]
    fn an_open_human_draft_blocks_edits_to_its_look() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(None);
        let scene = s
            .state
            .capture_projection_surface_as_scene(Some(&id), None)
            .unwrap();
        assert!(s.state.start_scene_edit(&scene));
        s.state
            .with_active_scene_snapshot(|draft| draft.color.hue = 0.3);
        let before = s.state.clone();
        for request in [
            json!({"shape_id": id, "settings": {"color.hue": 0.8}, "opacity": 0.5}),
            json!({"shape_id": id, "look": "Oil Lamp"}),
        ] {
            assert!(set_shape(&mut s, SIZE, request.as_object().unwrap()).is_err());
            assert_eq!(s.state.scene_editor, before.scene_editor);
            assert_eq!(s.state.projection, before.projection);
            assert_eq!(s.state.scenes, before.scenes);
            assert_eq!(s.state.history, before.history);
        }
    }
}
