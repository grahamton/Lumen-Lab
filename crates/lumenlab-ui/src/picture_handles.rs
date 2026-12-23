//! Handles drawn over the live picture, so that it can be shaped by grabbing it.
//!
//! [`PictureHandlesOverlay`] has a ring around the middle. Its size is the zoom, and the dot on it
//! shows the turn. The ring can be grabbed anywhere. It is part of the interface, so it never shows
//! on the projector or in a recording.

use std::f64::consts::{PI, TAU};

use gpui_kit::{
    App, Bounds, Context, Corners, CursorStyle, Entity, FocusHandle, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, PathBuilder, Pixels, Point, Render,
    Styled as _, TextAlign, TextRun, Window, canvas, deferred, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};
use lumenlab_core::{AppState, GeneratorType, get_control_spec, get_output_rect};

use crate::commands::AppStoreEntity;
use crate::controls::{act, text_button};
use crate::theme::palette;

/// Key of the ring in `help_text.rs`.
const RING_HELP: &str = "handles.ring";
const DOT_RADIUS: f32 = 10.0;
/// How close to the dot, or to the line of the ring, the mouse grabs it.
const DOT_REACH: f64 = 22.0;
const LINE_REACH: f64 = 10.0;
/// Closer to the middle than this, a tiny move would spin the picture.
const STEADY_DISTANCE: f64 = 12.0;
/// How much an arrow key changes the zoom or the turn.
const KEY_STEP: f64 = 0.05;

/// Where the ring is, and what a place on it means.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ring {
    center: (f64, f64),
    /// Shorter side of the picture.
    side: f64,
    zoom: (f64, f64),
}

impl Ring {
    fn new(state: &AppState, bounds: Bounds<Pixels>) -> Self {
        let canvas = &state.canvas;
        let rect = get_output_rect(
            f64::from(f32::from(bounds.size.width)),
            f64::from(f32::from(bounds.size.height)),
            f64::from(canvas.width),
            f64::from(canvas.height),
            &canvas.aspect,
        );
        Self {
            center: (
                f64::from(f32::from(bounds.origin.x)) + rect.left + rect.width / 2.0,
                f64::from(f32::from(bounds.origin.y)) + rect.top + rect.height / 2.0,
            ),
            side: rect.width.min(rect.height).max(1.0),
            zoom: zoom_limits(),
        }
    }

    /// Every step outward zooms in by the same factor.
    fn radius(&self, zoom: f64) -> f64 {
        let (min, max) = self.zoom;
        let part = (zoom.clamp(min, max) / min).ln() / (max / min).ln();
        self.side * (0.12 + 0.3 * part)
    }

    fn zoom_at(&self, radius: f64) -> f64 {
        let (min, max) = self.zoom;
        let part = ((radius / self.side - 0.12) / 0.3).clamp(0.0, 1.0);
        min * (max / min).powf(part)
    }

    /// Place on the ring at `angle`, clockwise from the right, as the picture turns.
    fn at(&self, radius: f64, angle: f64) -> (f64, f64) {
        let (x, y) = self.center;
        (x + radius * angle.cos(), y + radius * angle.sin())
    }

    /// Distance from the middle and angle of the mouse.
    fn locate(&self, mouse: Point<Pixels>) -> (f64, f64) {
        let x = f64::from(f32::from(mouse.x)) - self.center.0;
        let y = f64::from(f32::from(mouse.y)) - self.center.1;
        (x.hypot(y), y.atan2(x))
    }

    fn is_hit(&self, mouse: Point<Pixels>, zoom: f64, turn: f64) -> bool {
        let radius = self.radius(zoom);
        let (distance, _) = self.locate(mouse);
        let dot = self.at(radius, turn);
        let x = f64::from(f32::from(mouse.x)) - dot.0;
        let y = f64::from(f32::from(mouse.y)) - dot.1;
        x.hypot(y) <= DOT_REACH || (distance - radius).abs() <= LINE_REACH
    }
}

fn zoom_limits() -> (f64, f64) {
    get_control_spec("transforms", "scale").map_or((0.1, 5.0), |spec| (spec.min, spec.max))
}

/// Same angle, from half a turn left to half a turn right.
fn wrap_angle(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Where the ring was grabbed, relative to its line and its dot, so that it does not jump to the
/// mouse.
#[derive(Debug, Clone, Copy)]
struct Grab {
    distance: f64,
    angle: f64,
    moved: bool,
}

pub struct PictureHandlesOverlay {
    store: Entity<AppStoreEntity>,
    focus: FocusHandle,
    grab: Option<Grab>,
    hovered: bool,
}

impl PictureHandlesOverlay {
    pub fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self {
            store,
            focus: cx.focus_handle().tab_stop(true),
            grab: None,
            hovered: false,
        }
    }

    fn hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered != hovered {
            self.hovered = hovered;
            let key = hovered.then(|| RING_HELP.to_string());
            self.store.update(cx, |s, cx| s.set_hover_help(key, cx));
            cx.notify();
        }
    }

    fn drag(&mut self, ring: Ring, mouse: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(grab) = &mut self.grab else {
            return;
        };
        let first = !std::mem::replace(&mut grab.moved, true);
        let grab = *grab;
        let (distance, angle) = ring.locate(mouse);
        self.store.update(cx, |s, cx| {
            // One undo step for the whole drag, and none for a click.
            if first {
                s.state.push_undo();
            }
            let zoom = ring.zoom_at(distance - grab.distance);
            s.state
                .set_numeric_param("transforms", "scale", zoom, false);
            if distance > STEADY_DISTANCE {
                let turn = wrap_angle(angle - grab.angle);
                s.state
                    .set_numeric_param("transforms", "rotation", turn, false);
            }
            cx.notify();
        });
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let (param, step) = match event.keystroke.key.as_str() {
            "right" => ("rotation", KEY_STEP),
            "left" => ("rotation", -KEY_STEP),
            "up" => ("scale", KEY_STEP),
            "down" => ("scale", -KEY_STEP),
            _ => return,
        };
        cx.stop_propagation();
        self.store.update(cx, |s, cx| {
            let value = s
                .state
                .get_numeric_param("transforms", param)
                .unwrap_or(0.0)
                + step;
            let value = if param == "rotation" {
                wrap_angle(value)
            } else {
                let (min, max) = zoom_limits();
                value.clamp(min, max)
            };
            s.state.set_numeric_param("transforms", param, value, true);
            cx.notify();
        });
    }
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
            self.hovered = false;
            return div().into_any_element();
        }
        let shown = state.ui.show_handles;
        // With the controls hidden too, nothing at all covers the picture.
        let has_button = shown || state.ui.controls_open;
        let scene = state.effective_authored_scene_state();
        let (zoom, turn) = (scene.transforms.scale, scene.transforms.rotation);
        let focused = self.focus.is_focused(window);
        let active = self.grab.is_some() || self.hovered || focused;

        deferred(
            div()
                .id("lumen-picture-handles")
                .absolute()
                .inset_0()
                .when(shown, |root| {
                    root.child(
                        // Takes the arrow keys. The canvas below shows and moves the ring.
                        div()
                            .id("picture-ring")
                            .track_focus(&self.focus)
                            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx))),
                    )
                    .child(self.ring_canvas(zoom, turn, active, focused, cx))
                })
                .when(has_button, |root| {
                    root.child(
                        // Opaque backing: the button itself is translucent over the picture.
                        div()
                            .absolute()
                            .bottom(px(16.0))
                            .right(px(16.0))
                            .rounded(px(5.0))
                            .bg(palette::sidebar_bg())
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
    fn ring_canvas(
        &self,
        zoom: f64,
        turn: f64,
        active: bool,
        focused: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let store = self.store.clone();
        let this = cx.entity().downgrade();
        let grabbed = self.grab.is_some();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                let ring = Ring::new(&store.read(cx).state, bounds);
                paint_ring(ring, zoom, turn, active, focused, bounds, window, cx);
                if grabbed {
                    window.set_cursor_style(CursorStyle::ClosedHand, &hitbox);
                } else if active && ring.is_hit(window.mouse_position(), zoom, turn) {
                    window.set_cursor_style(CursorStyle::OpenHand, &hitbox);
                }

                let on_down = this.clone();
                let hitbox_down = hitbox.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble()
                        || event.button != MouseButton::Left
                        || !hitbox_down.is_hovered(window)
                        || !ring.is_hit(event.position, zoom, turn)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    // Without this, the workspace below takes the focus back.
                    window.prevent_default();
                    let (distance, angle) = ring.locate(event.position);
                    on_down
                        .update(cx, |this, cx| {
                            window.focus(&this.focus, cx);
                            this.grab = Some(Grab {
                                distance: distance - ring.radius(zoom),
                                angle: angle - turn,
                                moved: false,
                            });
                            cx.notify();
                        })
                        .ok();
                });

                let on_move = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    on_move
                        .update(cx, |this, cx| {
                            // The button may have been let go outside the window.
                            if event.pressed_button != Some(MouseButton::Left)
                                && this.grab.take().is_some()
                            {
                                cx.notify();
                            }
                            if this.grab.is_some() {
                                this.drag(ring, event.position, cx);
                            } else {
                                let hit = hitbox.is_hovered(window)
                                    && ring.is_hit(event.position, zoom, turn);
                                this.hover(hit, cx);
                            }
                        })
                        .ok();
                });

                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && event.button == MouseButton::Left {
                        this.update(cx, |this, cx| {
                            if this.grab.take().is_some() {
                                cx.notify();
                            }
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

/// White with a black edge, to be seen on any picture.
#[allow(clippy::too_many_arguments)]
fn paint_ring(
    ring: Ring,
    zoom: f64,
    turn: f64,
    active: bool,
    focused: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let radius = ring.radius(zoom);
    let line = if active { 3.0 } else { 2.0 };
    for (width, color) in [
        (line + 4.0, palette::canvas_black()),
        (line, palette::text_primary()),
    ] {
        let mut circle = PathBuilder::stroke(px(width));
        const PARTS: usize = 96;
        for i in 0..PARTS {
            let (x, y) = ring.at(radius, TAU * i as f64 / PARTS as f64);
            let place = point(px(x as f32), px(y as f32));
            if i == 0 {
                circle.move_to(place);
            } else {
                circle.line_to(place);
            }
        }
        circle.close();
        if let Ok(path) = circle.build() {
            window.paint_path(path, color);
        }
    }

    let (x, y) = ring.at(radius, turn);
    let (x, y) = (x as f32, y as f32);
    let mut dot = |radius: f32, color| {
        let area = Bounds::new(
            point(px(x - radius), px(y - radius)),
            size(px(radius * 2.0), px(radius * 2.0)),
        );
        window.paint_quad(fill(area, color).corner_radii(Corners::all(px(radius))));
    };
    if focused {
        dot(DOT_RADIUS + 6.0, palette::text_primary());
    }
    dot(DOT_RADIUS + 3.0, palette::canvas_black());
    dot(DOT_RADIUS, palette::text_primary());

    let text = format!("Zoom {zoom:.2}, {}°", turn.to_degrees().round() as i32);
    let run = TextRun {
        len: text.len(),
        font: window.text_style().font(),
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
    let mut left = px(x) + gap;
    if left + width > bounds.right() {
        left = px(x) - gap - width;
    }
    let top = px(y) - height / 2.0;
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

    #[test]
    fn the_ring_size_is_the_zoom_at_any_picture_size() {
        for (width, height) in [(300.0, 200.0), (1680.0, 1350.0)] {
            let bounds = Bounds::new(point(px(240.0), px(0.0)), size(px(width), px(height)));
            let ring = Ring::new(&AppState::default(), bounds);
            for zoom in [0.1, 0.8, 1.0, 5.0] {
                let radius = ring.radius(zoom);
                assert!(radius < ring.side / 2.0, "the ring leaves the picture");
                assert!((ring.zoom_at(radius) - zoom).abs() < 1e-9);
            }
            assert_eq!(ring.zoom_at(0.0), 0.1);
            assert!((ring.zoom_at(1e6) - 5.0).abs() < 1e-9);
        }
    }
}
