//! The tools an AI app can use through [`crate::mcp`]. They run on the UI thread and change the
//! same state as the panels, so the user sees every change and can undo mask edits.
//!
//! Points and areas are given in the projector picture, from 0 to 1, whatever the shape.

use std::cell::RefCell;
use std::path::Path;

use gpui_kit::{App, Entity};
use lumenlab_core::{
    ALL_CONTROLS, AudioSource, BlendMode, MaskOp, MediaAsset, MediaKind, PickKind, PixelMask,
    Point2D, ProjectionSourceContext, ProjectionSurface, ProjectorView, SceneStateSnapshot,
    SurfacePulse, SurfaceSourceMode, apply_homography, builtin_presets, compute_homography,
    get_control_spec, get_projection_surface_scene_state, get_projection_surface_source_meta,
    invert_3x3, mul_3x3, stage_to_projector,
};
use lumenlab_gpu::{GpuEngine, GpuPatternMode, GpuStageConfig};
use lumenlab_io::{classify_media_path, encode_jpeg_base64, path_to_file_url};
use lumenlab_ui::{ASSISTANT_PORT, AppStoreEntity, Pick};
use serde_json::{Map, Value, json};

use crate::bridge;
use crate::mcp::{Description, McpServer, ToolResult};
use crate::runtime::EngineRuntime;

const NO_PICTURES: &str = "The user has not allowed pictures. If you need to look, ask them to \
    turn on \"Let it see the room\" in the Output panel";
const VIEW_WIDTH: u32 = 1920;
const MAX_POINTS: usize = 200;

const INSTRUCTIONS: &str = "Lumen Lab projects moving light onto real objects in a room. A shape \
    lights part of the projector picture; its mask says which pixels. Start with get_show. To \
    light an object: look at the room with see, add_shape, edit_mask with pick_object on a point \
    of the object, look at the result with see (view mask), then fix it by changing reach or \
    adding and removing more points. Give it a look with set_shape. All points are x, y from 0 \
    to 1 in the projector picture, from the top left. The room picture comes from the last \
    camera scan; only the user can scan. The light is live in a real room: avoid strobing.";

type Args = Map<String, Value>;

/// Keeps the server running while the user allows it, and answers its calls.
#[derive(Default)]
pub struct Assistant {
    server: Option<McpServer>,
}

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
            return false;
        }
        if self.server.is_none() {
            let description = Description {
                instructions: INSTRUCTIONS,
                tools: tools(),
            };
            match McpServer::start(ASSISTANT_PORT, description) {
                Ok(server) => {
                    log::info!("AI apps can connect on port {ASSISTANT_PORT}");
                    self.server = Some(server);
                }
                Err(message) => {
                    log::warn!("Could not let AI apps connect: {message}");
                    store.update(cx, |s, cx| {
                        s.state.ui.assistant_enabled = false;
                        let notice = format!("AI apps cannot connect: {message}");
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
            let result = if call.name == "see" {
                see(store.read(cx), &room, &call.args)
            } else {
                changed = true;
                store.update(cx, |s, cx| {
                    let result = run(s, &room, &call.name, &call.args);
                    cx.notify();
                    result
                })
            };
            let _ = call.reply.send(result);
        }
        changed
    }
}

/// What the tools need besides the state.
struct Room<'a> {
    gpu: &'a RefCell<GpuEngine>,
    runtime: &'a RefCell<EngineRuntime>,
    /// Size of the projector picture.
    size: [u32; 2],
}

fn tools() -> Vec<Value> {
    let ranges: Vec<String> = ALL_CONTROLS
        .iter()
        .filter(|c| !matches!(c.section, "animation" | "audio"))
        .map(|c| format!("{} {}..{} ({})", c.path(), c.min, c.max, c.label))
        .collect();
    let settings = json!({
        "type": "object",
        "description": format!(
            "Settings of the look by name, such as {{\"color.hue\": 0.6, \"generator.type\": \
             \"plasma\"}}. generator.type: none (picture or video), fibonacci, voronoi, grid, \
             liquid (Lava), plasma, fractal, gates, lightshow (Liquid Light). Ranges: {}. get_show lists the current values",
            ranges.join(", ")
        ),
        "additionalProperties": true
    });
    let look = "Name or id from get_show: a ready-made look, a saved look, or a picture or video";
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
            "Everything about the current show: shapes with their masks and looks, the main \
             visual, music, the scan, and the looks and media you can choose from.",
            json!({}),
            json!([]),
            &reads,
        ),
        tool(
            "see",
            "Look",
            "Returns a picture. room: the scanned room. dark_detail: the same, brighter, to see \
             dark things. depth: near is bright. show: what is projected right now. mask: what \
             a shape lights, marked in cyan on the room.",
            json!({
                "view": {
                    "type": "string",
                    "enum": ["room", "dark_detail", "depth", "show", "mask"]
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
                "pulse": {
                    "type": "string", "enum": ["off", "bass", "mid", "high"],
                    "description": "Brighten with this part of the music. The shape is dim while it is quiet"
                },
                "look": {
                    "type": "string",
                    "description": format!("\"main\" for the main visual, or: {look}")
                },
                "settings": settings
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
            "Changes the main visual, which shapes with the look \"main\" show.",
            json!({"look": {"type": "string", "description": look}, "settings": settings}),
            json!([]),
            &edits,
        ),
        tool(
            "set_show",
            "Change music and blackout",
            "Turns reacting to the music on or off, sets its sensitivity, or darkens the \
             projector. Turning it on listens to what this computer plays.",
            json!({
                "music": {"type": "boolean"},
                "sensitivity": {"type": "number", "minimum": 0, "maximum": 3},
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

fn run(s: &mut AppStoreEntity, room: &Room<'_>, name: &str, args: &Args) -> ToolResult {
    match name {
        "get_show" => Ok(text(&show(s, room.size))),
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
        "set_main_visual" => {
            let mut look = s.state.effective_authored_scene_state();
            if let Some(name) = word(args, "look") {
                let (mode, id) = find_look(s, name)?;
                look = look_state(s, mode, &id).ok_or("That look cannot be loaded")?;
            }
            if let Some(settings) = args.get("settings") {
                look = change_look(&look, settings)?;
            }
            s.state.apply_scene_state_snapshot(&look, true, true);
            let look = s.state.effective_authored_scene_state();
            Ok(text(&json!({"main_visual": look_settings(&look)})))
        }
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

/// Finds a look by id, or by name in any case.
fn find_look(s: &AppStoreEntity, wanted: &str) -> Result<(SurfaceSourceMode, String), String> {
    if wanted.eq_ignore_ascii_case("main") {
        return Ok((SurfaceSourceMode::Live, "live".to_string()));
    }
    let state = &s.state;
    let scenes = (state.scenes.iter()).map(|l| (SurfaceSourceMode::Scene, &l.id, &l.name));
    let user = (state.user_presets.iter()).map(|l| (SurfaceSourceMode::User, &l.id, &l.name));
    let media = (state.media_library.iter()).map(|l| (SurfaceSourceMode::Media, &l.id, &l.name));
    let own: Vec<_> = scenes.chain(user).chain(media).collect();
    let found = own
        .iter()
        .find(|(_, id, _)| *id == wanted)
        .or_else(|| (own.iter()).find(|(_, _, name)| name.eq_ignore_ascii_case(wanted)));
    if let Some((mode, id, _)) = found {
        return Ok((*mode, (*id).clone()));
    }
    builtin_presets()
        .iter()
        .position(|preset| preset.name.eq_ignore_ascii_case(wanted))
        .map(|index| (SurfaceSourceMode::Builtin, index.to_string()))
        .ok_or_else(|| format!("There is no look {wanted}. get_show lists them"))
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
                for (param, value) in params {
                    settings.insert(format!("{section}.{param}"), value);
                }
            }
        }
    }
    Value::Object(settings)
}

fn change_look(look: &SceneStateSnapshot, settings: &Value) -> Result<SceneStateSnapshot, String> {
    let settings = settings.as_object().ok_or("settings must be an object")?;
    let mut json = serde_json::to_value(look).map_err(|err| err.to_string())?;
    for (path, value) in settings {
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
            _ => value.clone(),
        };
    }
    serde_json::from_value(json).map_err(|err| format!("A setting has a wrong value: {err}"))
}

fn output(s: &AppStoreEntity) -> Value {
    let audio = &s.state.audio;
    let projection = &s.state.projection;
    json!({
        "music": audio.enabled,
        "listens_to": audio.source,
        "sensitivity": audio.sensitivity,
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
    let saved: Vec<Value> = (state.scenes.iter())
        .map(|l| named(&l.id, &l.name))
        .chain(state.user_presets.iter().map(|l| named(&l.id, &l.name)))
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
    json!({
        "output": output(s),
        "projector_picture_size": size,
        "you_may_see_pictures": s.share_pictures,
        "scan": scan,
        "shapes_bottom_to_top": shapes,
        "main_visual": look_settings(&state.effective_authored_scene_state()),
        "looks": {"ready_made": ready_made, "saved": saved, "media": media},
    })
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

fn is_inside(polygon: &[Point2D], p: Point2D) -> bool {
    let mut inside = false;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + polygon.len() - 1) % polygon.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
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
                "area" => PixelMask::from_fn(|p| is_inside(&path, p)),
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
    let blend: Option<BlendMode> = choice(args, "blend")?;
    let pulse: Option<SurfacePulse> = choice(args, "pulse")?;
    let look = word(args, "look").map(|l| find_look(s, l)).transpose()?;
    if let Some((mode, source)) = look
        && !(s.state).edit_shapes(|state| {
            state.assign_projection_surface_source(Some(&id), mode, &source, None)
        })
    {
        return Err("That look cannot be loaded".to_string());
    }
    if let Some(settings) = args.get("settings") {
        set_shape_look(s, &id, settings)?;
    }
    let update = |surface: &mut ProjectionSurface| {
        if let Some(name) = word(args, "name") {
            surface.name = name.to_string();
        }
        if let Some(visible) = args.get("visible").and_then(Value::as_bool) {
            surface.visible = visible;
        }
        if let Some(opacity) = args.get("opacity").and_then(Value::as_f64) {
            surface.opacity = opacity.clamp(0.0, 1.0);
        }
        if let Some(blend) = blend {
            surface.blend_mode = blend;
        }
        if let Some(pulse) = pulse {
            surface.pulse = pulse;
        }
    };
    s.state
        .edit_shapes(|state| state.update_projection_surface(&id, update));
    Ok(text(&describe_shape(s, size, shape(s, args)?, &sources(s))))
}

fn set_shape_look(s: &mut AppStoreEntity, id: &str, settings: &Value) -> Result<(), String> {
    let surfaces = &s.state.projection.surfaces;
    let surface = (surfaces.iter().find(|surface| surface.id == id)).ok_or("That shape is gone")?;
    let look = get_projection_surface_scene_state(surface, &sources(s))
        .ok_or("This shape has no look to change. Set look first")?;
    // Checked before the shape gets its own look, so a mistake changes nothing.
    let look = change_look(&look, settings)?;

    let source = surface.source_id.clone();
    let users = (surfaces.iter())
        .filter(|o| o.source_mode == SurfaceSourceMode::Scene && o.source_id == source)
        .count();
    let own = if surface.source_mode != SurfaceSourceMode::Scene {
        s.state.capture_projection_surface_as_scene(Some(id), None)
    } else if users > 1 {
        s.state.duplicate_scene(&source, Some(id), true, None)
    } else {
        Some(source)
    };
    let scene_id = own.ok_or("This shape cannot get its own look")?;
    // The user may be editing the same look: change what they see too.
    let editor = &mut s.state.scene_editor;
    if editor.active_scene_id.as_ref() == Some(&scene_id) && editor.draft_state.is_some() {
        editor.draft_state = Some(look.clone());
    }
    if let Some(scene) = s.state.scenes.iter_mut().find(|l| l.id == scene_id) {
        scene.state = look;
    }
    Ok(())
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
    s.state.add_media_asset(asset, false);
    Ok(text(&json!({"id": id, "name": name})))
}

fn see(s: &AppStoreEntity, room: &Room<'_>, args: &Args) -> ToolResult {
    if !s.share_pictures {
        return Err(NO_PICTURES.to_string());
    }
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
    let data = match word(args, "view").ok_or("view is missing")? {
        "room" => scanned(scene.map(|s| &s.picture))?,
        "dark_detail" => scanned(scene.and_then(|s| s.dark_detail.as_ref()))?,
        "depth" => scanned(scene.and_then(|s| s.depth.as_ref()))?,
        "show" => encode(&render(s, room, None)?)?,
        "mask" => encode(&render(s, room, Some(shape(s, args)?))?)?,
        other => return Err(format!("Unknown view: {other}")),
    };
    Ok(vec![
        json!({"type": "image", "data": data, "mimeType": "image/jpeg"}),
    ])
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
    use lumenlab_core::AppState;

    use super::*;

    const SIZE: [u32; 2] = [1920, 1080];

    fn args(value: Value) -> Args {
        value.as_object().cloned().unwrap()
    }

    fn hue(s: &AppStoreEntity, scene: usize) -> Option<f64> {
        look_settings(&s.state.scenes[scene].state)["color.hue"].as_f64()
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
    fn a_shape_gets_its_own_look_before_it_changes() {
        let mut s = AppStoreEntity::new(AppState::default());
        let id = s.add_mask_shape(Some("Gold".to_string()));
        let main = s.state.live_scene_snapshot();
        set_shape_look(&mut s, &id, &json!({"color.hue": 0.4})).unwrap();
        assert_eq!(s.state.live_scene_snapshot(), main);
        assert_eq!(s.state.scenes.len(), 1);
        assert_eq!(hue(&s, 0), Some(0.4));

        let look = s.state.scenes[0].id.clone();
        let other = s.add_mask_shape(None);
        assert!(s.state.assign_scene_to_surface(&look, Some(&other)));
        set_shape_look(&mut s, &other, &json!({"color.hue": 0.8})).unwrap();
        assert_eq!(s.state.scenes.len(), 2);
        assert_eq!((hue(&s, 0), hue(&s, 1)), (Some(0.4), Some(0.8)));
    }

    #[test]
    fn finds_looks_by_name() {
        let s = AppStoreEntity::new(AppState::default());
        let (mode, id) = find_look(&s, "neon cortex").unwrap();
        assert_eq!((mode, id.as_str()), (SurfaceSourceMode::Builtin, "0"));
        assert!(look_state(&s, mode, &id).is_some());
        assert!(find_look(&s, "0").is_err());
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
