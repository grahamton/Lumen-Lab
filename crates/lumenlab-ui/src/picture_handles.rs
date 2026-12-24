//! Handles drawn over the live picture, so that it can be shaped by grabbing it.
//!
//! [`PictureHandlesOverlay`] has three. The ring sets the zoom by its size and the turn by the dot
//! on it, the wedge is one mirror slice, and the cross is where the picture sits. They are part of
//! the interface, so they never show on the projector or in a recording.
//!
//! Anywhere else on the picture, holding the mouse down is a magnet for the patterns that follow one.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Bounds, Context, Corners, CursorStyle, Entity, FocusHandle, HitboxBehavior, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, PathBuilder, Pixels, Point, Render,
    Styled as _, TextAlign, TextRun, Window, canvas, deferred, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};
use lumenlab_core::{
    AppState, GeneratorType, MAX_SPIN, Mover, SceneStateSnapshot, SymmetryType, get_control_spec,
    get_output_rect,
};

use crate::commands::AppStoreEntity;
use crate::controls::{act, text_button};
use crate::theme::{FONT, palette};

const DOT_RADIUS: f32 = 10.0;
/// How close to a dot, or to the line of the ring, the mouse grabs it.
const DOT_REACH: f64 = 22.0;
const LINE_REACH: f64 = 10.0;
/// Closer to the middle than this, a tiny move would spin the picture.
const STEADY_DISTANCE: f64 = 12.0;
/// How much an arrow key changes the zoom or the turn, and the position.
const KEY_STEP: f64 = 0.05;
const KEY_STEP_PLACE: f64 = 2.0;
/// Sizes, as parts of the shorter side of the picture.
const RING_SMALLEST: f64 = 0.12;
const RING_RANGE: f64 = 0.3;
const WEDGE_RADIUS: f64 = 0.46;
const PLACE_RANGE: f64 = 0.15;
/// A hit may move the picture only a little, so the bands show it larger. A fifth more zoom makes a
/// band this wide, and a full hit on the turn an arc at least this long.
const ZOOM_BAND: f64 = 0.03;
const TURN_ARC: f64 = 0.9;
/// Letting go of the ring while it turns at least this fast, in degrees a second, makes it spin.
const FLICK_SPEED: f64 = 90.0;
/// A hand is much faster than a good spin.
const FLICK_TO_SPIN: f64 = 1.0 / 8.0;
/// How far back to look at the hand.
const FLICK_TIME: Duration = Duration::from_millis(100);

type Spot = (f64, f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handle {
    Ring,
    Wedge,
    Cross,
}

impl Handle {
    const ALL: [Self; 3] = [Self::Ring, Self::Wedge, Self::Cross];

    /// Its key in `help_text.rs`.
    fn help(self) -> &'static str {
        match self {
            Self::Ring => "handles.ring",
            Self::Wedge => "handles.wedge",
            Self::Cross => "handles.cross",
        }
    }
}

/// The settings the handles show, and where that puts them. Angles go clockwise from the right, as
/// the picture turns.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    center: Spot,
    /// Shorter side of the picture.
    side: f64,
    zoom: f64,
    turn: f64,
    slices: f64,
    /// Whether the mirror folds the picture into slices.
    sliced: bool,
    place: Spot,
    /// What the music adds to the zoom, as a part of it, and in which color.
    zoom_hit: (f64, Hsla),
    /// How long an arc shows what the music adds to the turn, and in which color.
    turn_hit: (f64, Hsla),
}

impl Layout {
    fn new(store: &AppStoreEntity, bounds: Bounds<Pixels>) -> Self {
        let state = &store.state;
        let canvas = &state.canvas;
        let rect = get_output_rect(
            f64::from(f32::from(bounds.size.width)),
            f64::from(f32::from(bounds.size.height)),
            f64::from(canvas.width),
            f64::from(canvas.height),
            &canvas.aspect,
        );
        let scene = state.effective_authored_scene_state();
        let symmetry = scene.symmetry;
        let transforms = &scene.transforms;
        // The ring goes along with a spin. A hit shows as a band instead.
        let look = |path: &str, chosen: f64| {
            let mover = scene.movers.get(path);
            let now = store.moving.get(path).copied().unwrap_or(chosen);
            let spins = mover.is_some_and(|mover| mover.is_spin());
            (if spins { now } else { chosen }, now, mover)
        };
        let (zoom, zoom_now, zoom_mover) = look("transforms.scale", transforms.scale);
        let (turn, turn_now, turn_mover) = look("transforms.rotation", transforms.rotation);
        let mut zoom_hit = (0.0, palette::music_kick());
        if let Some(mover @ Mover::Hit { .. }) = zoom_mover {
            zoom_hit = ((zoom_now / zoom - 1.0).max(0.0), palette::mover(&mover));
        }
        let mut turn_hit = (0.0, palette::music_mids());
        if let Some(mover @ Mover::Hit { amount, .. }) = turn_mover
            && amount > 0.0
        {
            let turned = wrap_angle(turn_now - turn).max(0.0);
            let level = turned / (amount / 100.0 * FRAC_PI_2);
            turn_hit = (turned.max(level * TURN_ARC), palette::mover(&mover));
        }
        Self {
            center: (
                f64::from(f32::from(bounds.origin.x)) + rect.left + rect.width / 2.0,
                f64::from(f32::from(bounds.origin.y)) + rect.top + rect.height / 2.0,
            ),
            side: rect.width.min(rect.height).max(1.0),
            zoom,
            turn,
            slices: f64::from(symmetry.slices.max(1)),
            sliced: symmetry.enabled && symmetry.symmetry_type == SymmetryType::Radial,
            place: (scene.transforms.x, scene.transforms.y),
            zoom_hit,
            turn_hit,
        }
    }

    /// Every step outward zooms in by the same factor.
    fn ring_radius(&self, zoom: f64) -> f64 {
        let (min, max) = limits("transforms", "scale");
        let part = (zoom.clamp(min, max) / min).ln() / (max / min).ln();
        self.side * (RING_SMALLEST + RING_RANGE * part)
    }

    fn zoom_at(&self, radius: f64) -> f64 {
        let (min, max) = limits("transforms", "scale");
        let part = ((radius / self.side - RING_SMALLEST) / RING_RANGE).clamp(0.0, 1.0);
        min * (max / min).powf(part)
    }

    fn at(&self, radius: f64, angle: f64) -> Spot {
        let (x, y) = self.center;
        (x + radius * angle.cos(), y + radius * angle.sin())
    }

    /// Distance from the middle and angle of `spot`.
    fn locate(&self, spot: Spot) -> (f64, f64) {
        let (x, y) = (spot.0 - self.center.0, spot.1 - self.center.1);
        (x.hypot(y), y.atan2(x))
    }

    /// The picture is moved before it is turned, so its directions turn with it.
    fn spot_of_place(&self, (x, y): Spot) -> Spot {
        let unit = self.place_unit();
        let (sin, cos) = self.turn.sin_cos();
        (
            self.center.0 + (cos * x - sin * y) * unit,
            self.center.1 + (sin * x + cos * y) * unit,
        )
    }

    fn place_at(&self, spot: Spot) -> Spot {
        let unit = self.place_unit();
        let (sin, cos) = self.turn.sin_cos();
        let (x, y) = (
            (spot.0 - self.center.0) / unit,
            (spot.1 - self.center.1) / unit,
        );
        let clamp = |param, value: f64| {
            let (min, max) = limits("transforms", param);
            value.clamp(min, max)
        };
        (clamp("x", cos * x + sin * y), clamp("y", cos * y - sin * x))
    }

    fn place_unit(&self) -> f64 {
        self.side * PLACE_RANGE / limits("transforms", "x").1
    }

    fn slice_angle(&self) -> f64 {
        TAU / self.slices
    }

    fn dot(&self, handle: Handle) -> Spot {
        match handle {
            Handle::Ring => self.at(self.ring_radius(self.zoom), self.turn),
            Handle::Wedge => self.at(self.side * WEDGE_RADIUS, -self.slice_angle()),
            Handle::Cross => self.spot_of_place(self.place),
        }
    }

    /// The handle a mouse at `mouse` would grab: the nearest dot, else the line of the ring.
    fn hit(&self, mouse: Spot) -> Option<Handle> {
        let distance = |handle| {
            let dot = self.dot(handle);
            (mouse.0 - dot.0).hypot(mouse.1 - dot.1)
        };
        let nearest = Handle::ALL
            .into_iter()
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
            .filter(|handle| distance(*handle) <= DOT_REACH);
        nearest.or_else(|| {
            let off_line = self.locate(mouse).0 - self.ring_radius(self.zoom);
            (off_line.abs() <= LINE_REACH).then_some(Handle::Ring)
        })
    }
}

fn limits(section: &str, param: &str) -> (f64, f64) {
    get_control_spec(section, param).map_or((0.1, 1.0), |spec| (spec.min, spec.max))
}

/// Same angle, from half a turn left to half a turn right.
fn wrap_angle(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

fn spot(place: Point<Pixels>) -> Spot {
    (f64::from(f32::from(place.x)), f64::from(f32::from(place.y)))
}

#[derive(Debug, Clone)]
struct Grab {
    handle: Handle,
    /// Where it was grabbed, relative to the handle, so that it does not jump to the mouse: a
    /// distance and an angle for the ring, an angle for the wedge, a spot for the cross.
    offset: Spot,
    moved: bool,
    /// When the ring was last turned, and to where.
    trail: Vec<(Instant, f64)>,
}

impl Grab {
    fn new(handle: Handle, layout: &Layout, mouse: Spot) -> Self {
        let (distance, angle) = layout.locate(mouse);
        let offset = match handle {
            Handle::Ring => (
                distance - layout.ring_radius(layout.zoom),
                angle - layout.turn,
            ),
            Handle::Wedge => (0.0, angle + layout.slice_angle()),
            Handle::Cross => {
                let dot = layout.dot(handle);
                (mouse.0 - dot.0, mouse.1 - dot.1)
            }
        };
        Self {
            handle,
            offset,
            moved: false,
            trail: Vec::new(),
        }
    }
}

/// The spin that a ring let go at `now` keeps, if it was still turning.
fn flick(trail: &[(Instant, f64)], now: Instant) -> Option<Mover> {
    let recent = trail
        .iter()
        .position(|(at, _)| now.saturating_duration_since(*at) <= FLICK_TIME)?;
    let trail = &trail[recent..];
    let turned: f64 = trail
        .windows(2)
        .map(|pair| wrap_angle(pair[1].1 - pair[0].1))
        .sum();
    // Two events may come almost at once.
    let secs = (now - trail[0].0).as_secs_f64().max(0.03);
    let speed = turned.to_degrees() / secs;
    (speed.abs() >= FLICK_SPEED).then(|| Mover::Spin {
        speed: (speed * FLICK_TO_SPIN).round().clamp(-MAX_SPIN, MAX_SPIN),
    })
}

pub struct PictureHandlesOverlay {
    store: Entity<AppStoreEntity>,
    /// In the order of [`Handle::ALL`].
    focus: [FocusHandle; 3],
    grab: Option<Grab>,
    hovered: Option<Handle>,
    /// Whether the mouse holds the magnet.
    pulls: bool,
}

impl PictureHandlesOverlay {
    pub fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self {
            store,
            focus: Handle::ALL.map(|_| cx.focus_handle().tab_stop(true)),
            grab: None,
            hovered: None,
            pulls: false,
        }
    }

    fn hold_magnet(&mut self, at: Option<[f64; 2]>, cx: &mut Context<Self>) {
        self.pulls = at.is_some();
        // The next frame reads it, so nothing has to be drawn again.
        self.store.update(cx, |s, _| s.magnet = at);
    }

    fn hover(&mut self, hovered: Option<Handle>, cx: &mut Context<Self>) {
        if self.hovered != hovered {
            self.hovered = hovered;
            let key = hovered.map(|handle| handle.help().to_string());
            self.store.update(cx, |s, cx| s.set_hover_help(key, cx));
            cx.notify();
        }
    }

    fn drag(&mut self, layout: Layout, mouse: Spot, cx: &mut Context<Self>) {
        let Some(grab) = &mut self.grab else {
            return;
        };
        let first = !std::mem::replace(&mut grab.moved, true);
        let (handle, offset) = (grab.handle, grab.offset);
        let trail = &mut grab.trail;
        let (distance, angle) = layout.locate(mouse);
        self.store.update(cx, |s, cx| {
            // One undo step for the whole drag, and none for a click.
            if first {
                s.state.push_undo();
            }
            s.state.with_active_scene_snapshot(|scene| match handle {
                Handle::Ring => {
                    scene.transforms.scale = layout.zoom_at(distance - offset.0);
                    if distance > STEADY_DISTANCE {
                        scene.transforms.rotation = wrap_angle(angle - offset.1);
                        trail.push((Instant::now(), scene.transforms.rotation));
                    }
                }
                Handle::Wedge => {
                    if distance > STEADY_DISTANCE {
                        let (min, max) = limits("symmetry", "slices");
                        let slice = wrap_angle(angle - offset.1).abs().max(TAU / max);
                        set_slices(scene, (TAU / slice).clamp(min, max));
                    }
                }
                Handle::Cross => {
                    let spot = (mouse.0 - offset.0, mouse.1 - offset.1);
                    (scene.transforms.x, scene.transforms.y) = layout.place_at(spot);
                }
            });
            cx.notify();
        });
    }

    /// Holding the ring stops what spins it, where it is now. Returns whether something did.
    fn stop_spins(&self, layout: &Layout, cx: &mut Context<Self>) -> bool {
        self.store.update(cx, |s, cx| {
            let movers = s.state.effective_authored_scene_state().movers;
            let spins = |path| movers.get(path).is_some_and(|mover| mover.is_spin());
            let (zooms, turns) = (spins("transforms.scale"), spins("transforms.rotation"));
            if !zooms && !turns {
                return false;
            }
            s.state.push_undo();
            s.state.with_active_scene_snapshot(|scene| {
                if zooms {
                    scene.transforms.scale = layout.zoom;
                    scene.movers.set("transforms.scale", None);
                }
                if turns {
                    scene.transforms.rotation = layout.turn;
                    scene.movers.set("transforms.rotation", None);
                }
            });
            cx.notify();
            true
        })
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        let Some(grab) = self.grab.take() else {
            return;
        };
        if let Some(spin) = flick(&grab.trail, Instant::now()) {
            // Part of the undo step of the drag.
            self.store.update(cx, |s, cx| {
                s.state.with_active_scene_snapshot(|scene| {
                    scene.movers.set("transforms.rotation", Some(spin));
                });
                cx.notify();
            });
        }
        cx.notify();
    }

    fn key(&mut self, handle: Handle, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let (right, up) = match event.keystroke.key.as_str() {
            "right" => (1.0, 0.0),
            "left" => (-1.0, 0.0),
            "up" => (0.0, 1.0),
            "down" => (0.0, -1.0),
            _ => return,
        };
        cx.stop_propagation();
        self.store.update(cx, |s, cx| {
            // Held keys come close together and share an undo step.
            s.state.edit_scene(|scene| {
                let transforms = &mut scene.transforms;
                match handle {
                    Handle::Ring => {
                        let (min, max) = limits("transforms", "scale");
                        transforms.scale = (transforms.scale + up * KEY_STEP).clamp(min, max);
                        transforms.rotation = wrap_angle(transforms.rotation + right * KEY_STEP);
                    }
                    Handle::Wedge => {
                        let (min, max) = limits("symmetry", "slices");
                        let slices = f64::from(scene.symmetry.slices) + right + up;
                        set_slices(scene, slices.clamp(min, max));
                    }
                    Handle::Cross => {
                        // The way the arrow points on the screen, however the picture is turned.
                        let (sin, cos) = transforms.rotation.sin_cos();
                        let down = -up;
                        let (min, max) = limits("transforms", "x");
                        let step =
                            |value: f64, by: f64| (value + by * KEY_STEP_PLACE).clamp(min, max);
                        transforms.x = step(transforms.x, cos * right + sin * down);
                        transforms.y = step(transforms.y, cos * down - sin * right);
                    }
                }
            });
            cx.notify();
        });
    }
}

/// Moving the wedge also turns the mirror on.
fn set_slices(scene: &mut SceneStateSnapshot, slices: f64) {
    scene.symmetry.enabled = true;
    scene.symmetry.symmetry_type = SymmetryType::Radial;
    scene.symmetry.slices = slices.round() as u32;
}

/// The handles stay out of the way of mapping shapes, and need a picture to shape.
fn has_room_for_handles(state: &AppState) -> bool {
    let projection = &state.projection;
    let scene = state.effective_authored_scene_state();
    let has_picture = scene.generator.generator_type != GeneratorType::None
        || scene.media.is_some()
        || scene.active_media_id.is_some();
    has_picture && !projection.calibrating && !projection.editing_surfaces && !projection.blackout
}

impl Render for PictureHandlesOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.store.read(cx).state;
        if !has_room_for_handles(state) {
            self.grab = None;
            self.hovered = None;
            if self.pulls {
                self.hold_magnet(None, cx);
            }
            return div().into_any_element();
        }
        let shown = state.ui.show_handles;
        // With the controls hidden too, nothing at all covers the picture.
        let has_button = shown || state.ui.controls_open;
        let focused = Handle::ALL
            .into_iter()
            .zip(&self.focus)
            .find_map(|(handle, focus)| focus.is_focused(window).then_some(handle));

        deferred(
            div()
                .id("lumen-picture-handles")
                .absolute()
                .inset_0()
                .when(shown, |root| {
                    // These take the arrow keys. The canvas shows and moves the handles.
                    root.children(Handle::ALL.into_iter().zip(&self.focus).map(
                        |(handle, focus)| {
                            div()
                                .id(handle.help())
                                .track_focus(focus)
                                .on_key_down(cx.listener(move |this, event, _, cx| {
                                    this.key(handle, event, cx);
                                }))
                        },
                    ))
                })
                .child(self.handles_canvas(shown, focused, cx))
                .when(has_button, |root| {
                    root.child(
                        // Opaque backing: the button itself is translucent over the picture.
                        div()
                            .absolute()
                            .bottom(px(16.0))
                            .right(px(16.0))
                            .rounded(px(5.0))
                            .bg(palette::sidebar_bg())
                            .occlude()
                            .child(
                                text_button(
                                    "picture-handles-toggle",
                                    if shown {
                                        "Hide handles"
                                    } else {
                                        "Show handles"
                                    },
                                )
                                .on_click(act(
                                    &self.store,
                                    |s, _| {
                                        s.state.ui.show_handles = !s.state.ui.show_handles;
                                    },
                                )),
                            ),
                    )
                }),
        )
        .with_priority(10)
        .into_any_element()
    }
}

impl PictureHandlesOverlay {
    fn handles_canvas(
        &self,
        shown: bool,
        focused: Option<Handle>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let store = self.store.clone();
        let this = cx.entity().downgrade();
        let grabbed = self.grab.as_ref().map(|grab| grab.handle);
        let active = grabbed.or(self.hovered).or(focused);
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                let layout = Layout::new(store.read(cx), bounds);
                if shown {
                    paint_handles(&layout, active, focused, bounds, window, cx);
                }
                let hit = move |mouse| layout.hit(mouse).filter(|_| shown);
                // Where a magnet at `mouse` is held, also when it is dragged outside.
                let on_picture = move |mouse: Spot| {
                    let (left, top) = spot(bounds.origin);
                    let part =
                        |value: f64, side: Pixels| value / f64::from(f32::from(side)).max(1.0);
                    [
                        part(mouse.0 - left, bounds.size.width),
                        part(mouse.1 - top, bounds.size.height),
                    ]
                };
                if grabbed.is_some() {
                    window.set_cursor_style(CursorStyle::ClosedHand, &hitbox);
                } else if hit(spot(window.mouse_position())).is_some() {
                    window.set_cursor_style(CursorStyle::OpenHand, &hitbox);
                }

                let on_down = this.clone();
                let hitbox_down = hitbox.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble()
                        || event.button != MouseButton::Left
                        || !hitbox_down.is_hovered(window)
                    {
                        return;
                    }
                    let mouse = spot(event.position);
                    let Some(handle) = hit(mouse) else {
                        on_down
                            .update(cx, |this, cx| {
                                this.hold_magnet(Some(on_picture(mouse)), cx);
                            })
                            .ok();
                        return;
                    };
                    cx.stop_propagation();
                    // Without this, the workspace below takes the focus back.
                    window.prevent_default();
                    on_down
                        .update(cx, |this, cx| {
                            window.focus(&this.focus[handle as usize], cx);
                            let mut grab = Grab::new(handle, &layout, mouse);
                            // The undo step of stopping covers the drag too.
                            grab.moved = handle == Handle::Ring && this.stop_spins(&layout, cx);
                            this.grab = Some(grab);
                            cx.notify();
                        })
                        .ok();
                });

                let on_move = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    let mouse = spot(event.position);
                    on_move
                        .update(cx, |this, cx| {
                            // The button may have been let go outside the window.
                            if event.pressed_button != Some(MouseButton::Left) {
                                if this.grab.take().is_some() {
                                    cx.notify();
                                }
                                if this.pulls {
                                    this.hold_magnet(None, cx);
                                }
                            }
                            if this.pulls {
                                this.hold_magnet(Some(on_picture(mouse)), cx);
                                return;
                            }
                            if this.grab.is_some() {
                                this.drag(layout, mouse, cx);
                            } else {
                                let over = hitbox.is_hovered(window);
                                this.hover(over.then(|| hit(mouse)).flatten(), cx);
                            }
                        })
                        .ok();
                });

                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && event.button == MouseButton::Left {
                        this.update(cx, |this, cx| {
                            if this.pulls {
                                this.hold_magnet(None, cx);
                            }
                            this.let_go(cx);
                        })
                        .ok();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

/// Points along a circle, close enough together to look round.
fn arc(layout: &Layout, radius: f64, from: f64, to: f64) -> Vec<Spot> {
    let parts = ((to - from).abs() / TAU * 96.0).ceil().max(1.0) as usize;
    (0..=parts)
        .map(|i| layout.at(radius, from + (to - from) * i as f64 / parts as f64))
        .collect()
}

fn paint_line(line: &[Spot], width: f32, color: Hsla, window: &mut Window) {
    let mut path = PathBuilder::stroke(px(width));
    for (i, (x, y)) in line.iter().enumerate() {
        let place = point(px(*x as f32), px(*y as f32));
        if i == 0 {
            path.move_to(place);
        } else {
            path.line_to(place);
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// White with a black edge, to be seen on any picture.
fn paint_handles(
    layout: &Layout,
    active: Option<Handle>,
    focused: Option<Handle>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut lines = Vec::new();
    if layout.sliced {
        let (edge, step) = (layout.side * WEDGE_RADIUS, layout.slice_angle());
        let mut wedge = vec![layout.center];
        wedge.extend(arc(layout, edge, 0.0, -step));
        wedge.push(layout.center);
        lines.push((Handle::Wedge, wedge));
        // Short marks where the other slices are.
        for i in 2..layout.slices as usize {
            let angle = -step * i as f64;
            let mark = vec![layout.at(edge - 10.0, angle), layout.at(edge, angle)];
            lines.push((Handle::Wedge, mark));
        }
    }
    let (x, y) = layout.dot(Handle::Cross);
    lines.push((Handle::Cross, vec![(x - 18.0, y), (x + 18.0, y)]));
    lines.push((Handle::Cross, vec![(x, y - 18.0), (x, y + 18.0)]));
    let radius = layout.ring_radius(layout.zoom);
    lines.push((Handle::Ring, arc(layout, radius, 0.0, TAU)));

    // Outside the ring, as wide as the music pushes the zoom.
    let band = layout.side * ZOOM_BAND * (layout.zoom_hit.0 / 0.2).min(2.0);
    if band >= 0.5 {
        let line = arc(layout, radius + 3.0 + band / 2.0, 0.0, TAU);
        paint_line(&line, band as f32 + 4.0, palette::canvas_black(), window);
        paint_line(&line, band as f32, layout.zoom_hit.1, window);
    }
    // From the dot, the way the music pushes the turn.
    let turned = layout.turn_hit.0.min(TAU);
    let push = (turned >= 0.01).then(|| arc(layout, radius, layout.turn, layout.turn + turned));
    if let Some(line) = &push {
        paint_line(line, 16.0, palette::canvas_black(), window);
    }

    // All the black first, so that no edge cuts through a white line.
    for (edge, color) in [
        (4.0, palette::canvas_black()),
        (0.0, palette::text_primary()),
    ] {
        if edge == 0.0
            && let Some(line) = &push
        {
            paint_line(line, 12.0, layout.turn_hit.1, window);
        }
        for (handle, line) in &lines {
            let width = if active == Some(*handle) { 3.0 } else { 2.0 };
            paint_line(line, width + edge, color, window);
        }
    }

    for handle in [Handle::Cross, Handle::Wedge, Handle::Ring] {
        let (x, y) = layout.dot(handle);
        let mut dot = |radius: f32, color| {
            let area = Bounds::new(
                point(px(x as f32 - radius), px(y as f32 - radius)),
                size(px(radius * 2.0), px(radius * 2.0)),
            );
            window.paint_quad(fill(area, color).corner_radii(Corners::all(px(radius))));
        };
        if focused == Some(handle) {
            dot(DOT_RADIUS + 6.0, palette::text_primary());
        }
        dot(DOT_RADIUS + 3.0, palette::canvas_black());
        dot(DOT_RADIUS, palette::text_primary());
    }

    let slices = if layout.sliced {
        format!("{} slices", layout.slices)
    } else {
        "Drag to mirror".to_string()
    };
    let (ring, wedge) = (layout.dot(Handle::Ring), layout.dot(Handle::Wedge));
    paint_label(slices, wedge, false, bounds, window, cx);
    let turn = layout.turn.to_degrees().round() as i32;
    let text = format!("Zoom {:.2}, {turn}°", layout.zoom);
    // The label of the ring makes room for the one of the wedge.
    let tight = (ring.1 - wedge.1).abs() < 30.0 && (ring.0 - wedge.0).abs() < 170.0;
    paint_label(text, ring, tight, bounds, window, cx);
}

/// Text beside a dot: on the right, or on the left if asked or if there is no room.
fn paint_label(
    text: String,
    dot: Spot,
    on_left: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let run = TextRun {
        len: text.len(),
        font: gpui_kit::font(FONT),
        color: palette::text_primary(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let label = window
        .text_system()
        .shape_line(text.into(), px(13.0), &[run], None);
    let (width, height) = (label.width + px(16.0), px(26.0));
    let gap = px(DOT_RADIUS + 10.0);
    let x = px(dot.0 as f32);
    let mut left = x + gap;
    if on_left || left + width > bounds.right() {
        left = x - gap - width;
    }
    let top = px(dot.1 as f32) - height / 2.0;
    window.paint_quad(
        fill(
            Bounds::new(point(left, top), size(width, height)),
            palette::pill_backdrop(),
        )
        .corner_radii(Corners::all(px(4.0))),
    );
    label
        .paint(
            point(left + px(8.0), top),
            height,
            TextAlign::Left,
            None,
            window,
            cx,
        )
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(state: &AppState, width: f32, height: f32) -> Layout {
        let bounds = Bounds::new(point(px(240.0), px(0.0)), size(px(width), px(height)));
        Layout::new(&AppStoreEntity::new(state.clone()), bounds)
    }

    #[test]
    fn the_ring_size_is_the_zoom_at_any_picture_size() {
        for (width, height) in [(300.0, 200.0), (1680.0, 1350.0)] {
            let layout = layout(&AppState::default(), width, height);
            for zoom in [0.1, 0.8, 1.0, 5.0] {
                let radius = layout.ring_radius(zoom);
                assert!(radius < layout.side / 2.0, "the ring leaves the picture");
                assert!((layout.zoom_at(radius) - zoom).abs() < 1e-9);
            }
            assert_eq!(layout.zoom_at(0.0), 0.1);
            assert!((layout.zoom_at(1e6) - 5.0).abs() < 1e-9);
        }
    }

    #[test]
    fn the_cross_is_where_the_picture_sits_however_it_is_turned() {
        for turn in [0.0, 1.0, -2.5] {
            let mut state = AppState::default();
            state.transforms.rotation = turn;
            let layout = layout(&state, 1680.0, 1350.0);
            for place in [(0.0, 0.0), (100.0, -100.0), (-30.0, 7.0)] {
                let (x, y) = layout.place_at(layout.spot_of_place(place));
                assert!((x - place.0).abs() < 1e-9 && (y - place.1).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn only_a_ring_that_still_turns_keeps_spinning() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        // A frame apart, `step` degrees further each time.
        let trail = |step: f64| -> Vec<(Instant, f64)> {
            (0..12)
                .map(|i| (at(i * 16), wrap_angle((step * i as f64).to_radians())))
                .collect()
        };
        let speed = |step: f64, let_go: u64| match flick(&trail(step), at(let_go)) {
            Some(Mover::Spin { speed }) => Some(speed),
            _ => None,
        };
        // 200 degrees a second, also across the half turn.
        assert!((20.0..=25.0).contains(&speed(3.2, 180).unwrap()));
        assert!((-50.0..=-45.0).contains(&speed(-30.0, 180).unwrap()));
        // Too slow, held still first, and only clicked.
        assert_eq!(speed(0.8, 180), None);
        assert_eq!(speed(3.2, 400), None);
        assert_eq!(flick(&[], at(0)), None);
    }
}
