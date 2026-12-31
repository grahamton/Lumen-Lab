//! Reusable Lumen Lab instrument widgets built on `gpui-kit` & `gpui::canvas`.
//!
//! - [`LumenSlider`]: Custom GPU-painted horizontal instrument slider (`gpui::canvas` +
//!   `paint_quad`) with click-to-jump, smooth off-bounds drag, `Shift` 5× fine-adjust,
//!   double-click reset, and `hitbox.is_hovered(window)` z-order occlusion safety.
//! - [`LumenParamRow`]: Parameter slider wrapper with double-click reset, `InfoBar` hover
//!   delegation, and full MIDI Learn chrome (dashed/solid ring, `waiting for MIDI`, amber
//!   CC/Note badge, right-click & `×` clear).
//!   [`LumenParamRow::vertical`] turns it into an upright fader for a panel.
//! - [`RotaryKnob`]: Custom 270° GPU vector arc rotary knob (`gpui::PathBuilder`) with
//!   vertical drag, `Shift` fine-adjust, double-click reset, and `InfoBar` hover help.
//! - [`ConfirmButton`]: 2-click destructive confirmation button (`"Sure?"` + 3.5s auto-reset).
//! - [`AudioMeterBars`]: Real-time 4-band Kick/Bass/Mids/Highs segmented level meter.
//! - [`FloatingStatusPills`]: Deferred floating chrome (`Show controls`, `REC MM:SS`,
//!   `Blackout`, and storage notice pill).
//! - [`DeferredToastOverlay`]: Deferred bottom-center transient toast pill above `wgpu` & modals.

use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, BorderStyle, Bounds, Context, Corners, Edges, ElementId, Entity, EventEmitter,
    FontWeight, HitboxBehavior, Hsla, InteractiveElement as _, IntoElement, LineCap, LineJoin,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PathBuilder,
    PathStyle, Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StrokeOptions, Styled as _, TestSupportExt as _, Window, canvas, deferred, div, fill, point,
    prelude::FluentBuilder as _, px, quad, size,
};

use crate::theme::{FONT_NARROW, palette};

/// Height of an upright fader.
const FADER_HEIGHT: f32 = 138.0;
/// Height of the cap on an upright fader, and the most it gets wide.
const CAP_HEIGHT: f32 = 11.0;
const CAP_MAX_WIDTH: f32 = 44.0;
/// Width and height of the cap on a flat fader.
const FLAT_CAP: (f32, f32) = (12.0, 18.0);
/// Width of the lane beside an upright fader that shows what moves it, and the narrower one of a
/// fader no wider than [`NARROW_FADER`].
const LANE_WIDTH: f32 = 6.0;
const NARROW_LANE_WIDTH: f32 = 5.0;
const NARROW_FADER: f32 = 50.0;
const LANE_GAP: f32 = 2.0;
/// How far from the middle of a cap a press still takes hold of it.
const CAP_REACH: f32 = 11.0;

/// Events emitted by [`LumenSliderState`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LumenSliderEvent {
    /// Emitted once at the start of a drag/click-jump or reset gesture (for 1 clean undo step).
    DragStart,
    /// Emitted continuously while dragging, on click-jump, or on double-click reset.
    Change(f32),
    /// Emitted when a drag finishes or on double-click reset.
    Release(f32),
}

/// Retained state for a custom GPU-painted [`LumenSlider`]. Positions are along its track, which
/// runs to the right, or up for a fader.
pub struct LumenSliderState {
    min: f32,
    max: f32,
    step: f32,
    default_value: f32,
    value: f32,
    dragging: bool,
    drag_anchor: f32,
    drag_anchor_value: f32,
    /// How far from the middle of the cap it was taken hold of.
    grab: f32,
    /// Whether the last move of the drag was a fine one.
    fine: bool,
    hovered: bool,
}

impl EventEmitter<LumenSliderEvent> for LumenSliderState {}

impl LumenSliderState {
    pub fn new(min: f32, max: f32, step: f32, default_value: f32, initial_value: f32) -> Self {
        let clamped = initial_value.clamp(min, max);
        Self {
            min,
            max,
            step: step.max(0.0),
            default_value: default_value.clamp(min, max),
            value: clamped,
            dragging: false,
            drag_anchor: 0.0,
            drag_anchor_value: clamped,
            grab: 0.0,
            fine: false,
            hovered: false,
        }
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    #[inline]
    pub fn default_value(&self) -> f32 {
        self.default_value
    }

    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Normalized `[0.0, 1.0]` slider position.
    #[inline]
    pub fn normalized(&self) -> f32 {
        let span = self.max - self.min;
        if span <= f32::EPSILON {
            0.0
        } else {
            ((self.value - self.min) / span).clamp(0.0, 1.0)
        }
    }

    /// Where a fader fills from: the bottom, or 0 for a setting that also goes below it.
    fn zero(&self) -> f32 {
        if self.min < 0.0 && self.max > 0.0 {
            -self.min / (self.max - self.min)
        } else {
            0.0
        }
    }

    /// Clamps and quantizes `raw` to `[min, max]` and `step`.
    pub fn quantize(&self, raw: f32) -> f32 {
        let clamped = raw.clamp(self.min, self.max);
        if self.step > 0.0 {
            let steps = ((clamped - self.min) / self.step).round();
            (self.min + steps * self.step).clamp(self.min, self.max)
        } else {
            clamped
        }
    }

    /// Updates value from external state (preset load, MIDI, undo) without emitting.
    /// Skipped while the user is actively dragging this slider.
    pub fn set_value(&mut self, value: f32, cx: &mut Context<Self>) {
        if self.dragging {
            return;
        }
        let clamped = value.clamp(self.min, self.max);
        if (self.value - clamped).abs() > 1e-4 {
            self.value = clamped;
            cx.notify();
        }
    }

    /// Cancels an active drag (for example when its panel closes mid-drag).
    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            cx.notify();
        }
    }

    /// How far `at` is from the middle of the cap.
    fn cap_offset(&self, at: f32, track_start: f32, track_len: f32) -> f32 {
        at - (track_start + self.normalized() * track_len)
    }

    /// Pure value calculation for click-jump / drag without GPUI context (also unit-tested).
    fn compute_position_value(&self, at: f32, track_start: f32, track_len: f32) -> f32 {
        let t = ((at - track_start) / track_len.max(1.0)).clamp(0.0, 1.0);
        self.quantize(self.min + t * (self.max - self.min))
    }

    fn compute_fine_value(&self, at: f32, track_len: f32) -> f32 {
        let delta_t = (at - self.drag_anchor) / (track_len.max(1.0) * 5.0);
        self.quantize(self.drag_anchor_value + delta_t * (self.max - self.min))
    }

    fn begin_drag_at(&mut self, at: f32, track_start: f32, track_len: f32, cx: &mut Context<Self>) {
        self.dragging = true;
        cx.emit(LumenSliderEvent::DragStart);
        // Taking hold of the cap does not move it. A press next to it jumps there.
        let cap_offset = self.cap_offset(at, track_start, track_len);
        let (grab, next) = if cap_offset.abs() <= CAP_REACH {
            (cap_offset, self.value)
        } else {
            (0.0, self.compute_position_value(at, track_start, track_len))
        };
        self.grab = grab;
        self.fine = false;
        self.drag_anchor = at;
        self.drag_anchor_value = next;
        if (self.value - next).abs() > f32::EPSILON {
            self.value = next;
            cx.emit(LumenSliderEvent::Change(next));
        }
        cx.notify();
    }

    fn update_drag(
        &mut self,
        at: f32,
        track_start: f32,
        track_len: f32,
        fine: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging {
            return;
        }
        // After a fine move the pointer is away from the cap. Holding it from there on keeps the
        // value from jumping to the pointer.
        if self.fine && !fine {
            self.grab = self.cap_offset(at, track_start, track_len);
        }
        self.fine = fine;
        let next = if fine {
            self.compute_fine_value(at, track_len)
        } else {
            let v = self.compute_position_value(at - self.grab, track_start, track_len);
            self.drag_anchor = at;
            self.drag_anchor_value = v;
            v
        };
        if (self.value - next).abs() > f32::EPSILON {
            self.value = next;
            cx.emit(LumenSliderEvent::Change(next));
            cx.notify();
        }
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            cx.emit(LumenSliderEvent::Release(self.value));
            cx.notify();
        }
    }

    fn reset_to_default(&mut self, cx: &mut Context<Self>) {
        self.dragging = false;
        cx.emit(LumenSliderEvent::DragStart);
        let target = self.default_value;
        self.value = target;
        cx.emit(LumenSliderEvent::Change(target));
        cx.emit(LumenSliderEvent::Release(target));
        cx.notify();
    }
}

/// How a setting moves by itself, in `0.0..=1.0` along its slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderMovement {
    pub from: f32,
    pub to: f32,
    pub now: f32,
    pub color: Hsla,
}

/// Custom GPU-painted instrument slider (`gpui::canvas` + `paint_quad`), flat or upright.
#[derive(IntoElement)]
pub struct LumenSlider {
    state: Entity<LumenSliderState>,
    vertical: bool,
    disabled: bool,
    midi_learn_active: bool,
    is_learning: bool,
    movement: Option<SliderMovement>,
    on_reset: Option<VoidCallback>,
    on_select_for_learn: Option<VoidCallback>,
}

impl LumenSlider {
    pub fn new(state: Entity<LumenSliderState>) -> Self {
        Self {
            state,
            vertical: false,
            disabled: false,
            midi_learn_active: false,
            is_learning: false,
            movement: None,
            on_reset: None,
            on_select_for_learn: None,
        }
    }

    /// Stands it up as a fader.
    pub fn vertical(mut self, vertical: bool) -> Self {
        self.vertical = vertical;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Rings an upright fader that waits for a MIDI message.
    pub fn is_learning(mut self, is_learning: bool) -> Self {
        self.is_learning = is_learning;
        self
    }

    pub fn midi_learn_active(mut self, active: bool) -> Self {
        self.midi_learn_active = active;
        self
    }

    pub fn movement(mut self, movement: Option<SliderMovement>) -> Self {
        self.movement = movement;
        self
    }

    pub fn on_reset(mut self, cb: Option<VoidCallback>) -> Self {
        self.on_reset = cb;
        self
    }

    pub fn on_select_for_learn(mut self, cb: Option<VoidCallback>) -> Self {
        self.on_select_for_learn = cb;
        self
    }
}

impl RenderOnce for LumenSlider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snapshot = self.state.read(cx);
        let norm = snapshot.normalized();
        let zero = snapshot.zero();
        let active = snapshot.dragging || snapshot.hovered;
        let vertical = self.vertical;
        let height = px(if vertical { FADER_HEIGHT } else { 22.0 });
        let is_learning = self.is_learning;
        let disabled = self.disabled;
        let learn_active = self.midi_learn_active;
        let movement = self.movement;
        let state_for_paint = self.state.clone();
        let state_for_hover = self.state.clone();
        let on_reset = self.on_reset;
        let on_select_for_learn = self.on_select_for_learn;

        const TRACK_PAD_PX: f32 = 7.0;

        let slider_id =
            ElementId::Name(format!("lumen-slider-{:?}", self.state.entity_id()).into());

        div()
            .id(slider_id)
            .w_full()
            .h(height)
            .flex()
            .items_center()
            .on_hover(move |hovered, _, cx| {
                state_for_hover.update(cx, |s, cx| {
                    if s.hovered != *hovered {
                        s.hovered = *hovered;
                        cx.notify();
                    }
                });
            })
            .child(
                canvas(
                    move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _cx| {
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        let w = f32::from(bounds.size.width).max(1.0);
                        let h = f32::from(bounds.size.height).max(1.0);
                        let (track_start, track_len) = if vertical {
                            paint_fader(
                                bounds,
                                [zero, norm],
                                active && !disabled,
                                disabled,
                                is_learning,
                                movement,
                                window,
                            );
                            // Counted upward. The middle of the cap stops half a cap from the ends.
                            (-(oy + h - CAP_HEIGHT * 0.5), h - CAP_HEIGHT)
                        } else {
                            let start = ox + TRACK_PAD_PX;
                            let len = (w - TRACK_PAD_PX * 2.0).max(1.0);
                            let cy = oy + h * 0.5;
                            paint_lumen_slider(
                                start, cy, len, norm, active, disabled, movement, window,
                            );
                            (start, len)
                        };
                        let along = move |position: Point<Pixels>| {
                            if vertical {
                                -f32::from(position.y)
                            } else {
                                f32::from(position.x)
                            }
                        };

                        if disabled {
                            return;
                        }

                        let state_down = state_for_paint.clone();
                        let hitbox_down = hitbox.clone();
                        let reset_cb = on_reset.clone();
                        let learn_cb = on_select_for_learn.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase.bubble()
                                && event.button == MouseButton::Left
                                && hitbox_down.is_hovered(window)
                            {
                                cx.stop_propagation();
                                // Picking a setting for MIDI must not change what shows.
                                if learn_active {
                                    if let Some(cb) = &learn_cb {
                                        cb(window, cx);
                                    }
                                    return;
                                }
                                if event.click_count == 2 {
                                    if let Some(cb) = &reset_cb {
                                        cb(window, cx);
                                    } else {
                                        state_down.update(cx, |s, cx| s.reset_to_default(cx));
                                    }
                                } else {
                                    let at = along(event.position);
                                    state_down.update(cx, |s, cx| {
                                        s.begin_drag_at(at, track_start, track_len, cx);
                                    });
                                }
                            }
                        });

                        let state_move = state_for_paint.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase.bubble() && state_move.read(cx).dragging {
                                let at = along(event.position);
                                let fine = event.modifiers.shift;
                                state_move.update(cx, |s, cx| {
                                    s.update_drag(at, track_start, track_len, fine, cx);
                                });
                            }
                        });

                        let state_up = state_for_paint.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase.bubble()
                                && event.button == MouseButton::Left
                                && state_up.read(cx).dragging
                            {
                                state_up.update(cx, |s, cx| s.end_drag(cx));
                            }
                        });
                    },
                )
                .w_full()
                .h(height)
                .when(!disabled && !vertical, |el| el.cursor_pointer())
                .when(!disabled && vertical, |el| el.cursor_ns_resize()),
            )
    }
}

/// Paints an upright fader, filled between the two parts of `fill_between`. The second is the
/// value, which the cap marks. What moves it shows in a lane of its own beside the well, so that
/// the two never cover each other.
fn paint_fader(
    bounds: Bounds<Pixels>,
    fill_between: [f32; 2],
    active: bool,
    disabled: bool,
    is_learning: bool,
    movement: Option<SliderMovement>,
    window: &mut Window,
) {
    let radius = Corners::all(px(4.0));
    let height = f32::from(bounds.size.height);
    let width = f32::from(bounds.size.width);
    // Where the middle of the cap is at `part`.
    let middle =
        |part: f32| CAP_HEIGHT * 0.5 + (height - CAP_HEIGHT) * (1.0 - part.clamp(0.0, 1.0));
    // The two ends of the track reach the two ends of the well.
    let edge = |part: f32| {
        if part <= 0.0 {
            height
        } else if part >= 1.0 {
            0.0
        } else {
            middle(part)
        }
    };
    let lane_width = if width <= NARROW_FADER {
        NARROW_LANE_WIDTH
    } else {
        LANE_WIDTH
    };
    let main_width = (width - lane_width - LANE_GAP).max(1.0);
    let strip = |left: f32, across: f32, top: f32, bottom: f32| {
        Bounds::new(
            point(bounds.origin.x + px(left), bounds.origin.y + px(top)),
            size(px(across), px(bottom - top)),
        )
    };
    let area = |top: f32, bottom: f32| strip(0.0, main_width, top, bottom);
    let lane = |top: f32, bottom: f32| strip(main_width + LANE_GAP, lane_width, top, bottom);
    let well = area(0.0, height);

    window.paint_quad(quad(
        well,
        radius,
        palette::well(),
        Edges::all(px(1.0)),
        palette::border_subtle(),
        BorderStyle::Solid,
    ));
    let [from, value] = fill_between;
    window.paint_quad(
        fill(
            area(edge(from.max(value)), edge(from.min(value))),
            if active {
                palette::fader_fill_active()
            } else {
                palette::fader_fill()
            },
        )
        .corner_radii(Corners::all(px(2.0))),
    );
    // Where a setting that goes both ways is at rest.
    if from > 0.0 {
        let zero = middle(from);
        window.paint_quad(fill(area(zero - 0.5, zero + 0.5), palette::text_subtle()));
    }
    window.paint_quad(fill(lane(0.0, height), palette::well()));
    if let Some(m) = movement {
        let reach = lane(middle(m.from.max(m.to)), middle(m.from.min(m.to)));
        window.paint_quad(fill(reach, m.color.opacity(0.45)));
        let set = middle(value);
        window.paint_quad(fill(lane(set - 0.5, set + 0.5), palette::accent_bright()));
        let now = middle(m.now);
        window.paint_quad(fill(lane(now - 2.0, now + 2.0), m.color));
    }

    let cap_width = (main_width - 4.0).clamp(main_width.min(16.0), CAP_MAX_WIDTH);
    let cap = Bounds::new(
        point(
            bounds.origin.x + px((main_width - cap_width) * 0.5),
            bounds.origin.y + px(middle(value) - CAP_HEIGHT * 0.5),
        ),
        size(px(cap_width), px(CAP_HEIGHT)),
    );
    paint_cap(cap, false, active, disabled, window);

    if is_learning {
        window.paint_quad(quad(
            bounds,
            radius,
            gpui_kit::transparent_black(),
            Edges::all(px(2.0)),
            palette::accent_bright(),
            BorderStyle::Solid,
        ));
    }
}

/// Paints the cap of a fader, with a groove across the way it travels. `upright` is a groove that
/// runs up and down, for a flat fader.
fn paint_cap(
    cap: Bounds<Pixels>,
    upright: bool,
    active: bool,
    disabled: bool,
    window: &mut Window,
) {
    let radius = Corners::all(px(3.0));
    if !disabled {
        let mut shadow = cap;
        shadow.origin.y += px(2.0);
        window.paint_quad(fill(shadow, palette::cap_shadow()).corner_radii(radius));
    }
    let body = if disabled {
        palette::cap_off()
    } else if active {
        palette::accent_bright()
    } else {
        palette::accent_deep()
    };
    window.paint_quad(quad(
        cap,
        radius,
        body,
        Edges::all(px(1.0)),
        palette::dark_ink(),
        BorderStyle::Solid,
    ));
    let (w, h) = (f32::from(cap.size.width), f32::from(cap.size.height));
    let groove = if upright {
        size(px(2.0), px(h - 8.0))
    } else {
        size(px(w - 8.0), px(2.0))
    };
    let at = point(
        cap.origin.x + (cap.size.width - groove.width) * 0.5,
        cap.origin.y + (cap.size.height - groove.height) * 0.5,
    );
    window.paint_quad(fill(Bounds::new(at, groove), palette::dark_ink()));
}

#[allow(clippy::too_many_arguments)]
fn paint_lumen_slider(
    track_left: f32,
    cy: f32,
    track_w: f32,
    norm: f32,
    active: bool,
    disabled: bool,
    movement: Option<SliderMovement>,
    window: &mut Window,
) {
    let track_h = 6.0;
    let round = Corners::all(px(track_h * 0.5));
    let track = |width: f32| {
        Bounds::new(
            point(px(track_left), px(cy - track_h * 0.5)),
            size(px(width), px(track_h)),
        )
    };
    window.paint_quad(quad(
        track(track_w),
        round,
        palette::well(),
        Edges::all(px(1.0)),
        palette::border_strong(),
        BorderStyle::Solid,
    ));

    let fill_w = track_w * norm.clamp(0.0, 1.0);
    if fill_w > 0.5 {
        let color = if disabled {
            palette::border_strong()
        } else if active {
            palette::fader_fill_active()
        } else {
            palette::fader_fill()
        };
        window.paint_quad(fill(track(fill_w), color).corner_radii(round));
    }

    let mut bar = |from: f32, to: f32, height: f32, color: Hsla| {
        let area = Bounds::new(
            point(px(from), px(cy - height * 0.5)),
            size(px(to - from), px(height)),
        );
        window.paint_quad(fill(area, color).corner_radii(Corners::all(px(1.5))));
    };
    if let Some(m) = movement {
        let at = |part: f32| track_left + track_w * part.clamp(0.0, 1.0);
        bar(at(m.from.min(m.to)), at(m.from.max(m.to)), track_h, m.color);
        // Taller than the cap, so that it shows also behind it.
        bar(at(m.now) - 1.5, at(m.now) + 1.5, 22.0, m.color);
    }

    let (cap_w, cap_h) = FLAT_CAP;
    let cap = Bounds::new(
        point(px(track_left + fill_w - cap_w * 0.5), px(cy - cap_h * 0.5)),
        size(px(cap_w), px(cap_h)),
    );
    paint_cap(cap, true, active && !disabled, disabled, window);
}

/// Visual and MIDI-learn metadata passed into [`LumenParamRow`].
#[derive(Clone, Debug)]
pub struct ParamRowConfig {
    /// Stable GPUI element ID (e.g. `"param-transforms.scale"`).
    pub id: ElementId,
    /// Dot-separated learn / help identifier (e.g. `"transforms.scale"`).
    pub learn_id: SharedString,
    /// Display label.
    pub label: SharedString,
    /// Pre-formatted value readout (e.g. `"1.00×"`, `"45°"`, `"Off"`).
    pub formatted_value: SharedString,
    /// Global MIDI Learn mode is currently active.
    pub midi_learn_active: bool,
    /// This specific parameter is armed and waiting for a MIDI CC/Note message.
    pub is_learning: bool,
    /// Existing MIDI assignment badge (e.g. `"CC20"` or `"N60"`), if mapped.
    pub midi_mapping_label: Option<SharedString>,
    /// Disables slider interaction.
    pub disabled: bool,
}

type VoidCallback = Rc<dyn Fn(&mut Window, &mut App)>;
type HoverCallback = Rc<dyn Fn(Option<SharedString>, &mut Window, &mut App)>;

/// Parameter slider row wrapping [`LumenSlider`] with Lumen Lab's
/// double-click reset, hover help delegation, and MIDI Learn chrome.
#[derive(IntoElement)]
pub struct LumenParamRow {
    slider: Entity<LumenSliderState>,
    config: ParamRowConfig,
    vertical: bool,
    bare: bool,
    movement: Option<SliderMovement>,
    accessory: Option<AnyElement>,
    on_reset: Option<VoidCallback>,
    on_select_for_learn: Option<VoidCallback>,
    on_clear_midi: Option<VoidCallback>,
    on_hover_help: Option<HoverCallback>,
}

impl LumenParamRow {
    pub fn new(slider: Entity<LumenSliderState>, config: ParamRowConfig) -> Self {
        Self {
            slider,
            config,
            vertical: false,
            bare: false,
            movement: None,
            accessory: None,
            on_reset: None,
            on_select_for_learn: None,
            on_clear_midi: None,
            on_hover_help: None,
        }
    }

    pub fn movement(mut self, movement: Option<SliderMovement>) -> Self {
        self.movement = movement;
        self
    }

    /// Only the slider, for a place that names it already. MIDI learn still shows the name.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Stands it up as a fader: the value on top, the name below.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// A control at the right end of the row, after the value. Below the name of a fader.
    pub fn accessory(mut self, accessory: impl IntoElement) -> Self {
        self.accessory = Some(accessory.into_any_element());
        self
    }

    /// Invoked when the user double-clicks the slider row to reset to default.
    pub fn on_reset(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_reset = Some(Rc::new(cb));
        self
    }

    /// Invoked on pointer-down while MIDI Learn mode is active to arm this parameter.
    pub fn on_select_for_learn(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select_for_learn = Some(Rc::new(cb));
        self
    }

    /// Invoked on right-click or `×` click when clearing this parameter's MIDI mapping.
    pub fn on_clear_midi(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_clear_midi = Some(Rc::new(cb));
        self
    }

    /// Invoked on hover enter (`Some(learn_id)`) and hover exit (`None`) to drive `InfoBar`.
    pub fn on_hover_help(
        mut self,
        cb: impl Fn(Option<SharedString>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover_help = Some(Rc::new(cb));
        self
    }
}

impl RenderOnce for LumenParamRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let cfg = self.config;
        let is_learning = cfg.midi_learn_active && cfg.is_learning;
        let has_mapping = cfg.midi_mapping_label.is_some();
        let learn_id = cfg.learn_id.clone();

        let mut root = div()
            .id(cfg.id)
            .test_support()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .when(!self.vertical && !self.bare, |el| el.mb(px(8.0)))
            .rounded(px(4.0))
            .when(cfg.midi_learn_active && !self.vertical, |el| {
                el.px(px(6.0))
                    .py(px(4.0))
                    .border_1()
                    .when(is_learning, |el| {
                        el.border_color(palette::accent())
                            .bg(palette::accent_tint())
                    })
                    .when(!is_learning, |el| {
                        el.border_dashed()
                            .border_color(palette::border_strong())
                            .hover(|h| h.border_color(palette::accent_deep()))
                    })
            });

        if let Some(on_hover) = self.on_hover_help {
            root = root.on_hover(move |hovered, window, cx| {
                on_hover(
                    if *hovered {
                        Some(learn_id.clone())
                    } else {
                        None
                    },
                    window,
                    cx,
                );
            });
        }

        // Left mouse-down: arm MIDI learn if active; double-click resets to default.
        let select_cb = self.on_select_for_learn.clone();
        let reset_cb = self.on_reset.clone();
        let learn_active = cfg.midi_learn_active;
        root = root.on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if learn_active && let Some(cb) = &select_cb {
                cb(window, cx);
            }
            if event.click_count == 2
                && !learn_active
                && let Some(cb) = &reset_cb
            {
                cb(window, cx);
            }
        });

        // Right-click clears MIDI mapping while MIDI Learn is active.
        if cfg.midi_learn_active
            && has_mapping
            && let Some(clear_cb) = self.on_clear_midi.clone()
        {
            root = root.on_mouse_down(MouseButton::Right, move |_, window, cx| {
                cx.stop_propagation();
                clear_cb(window, cx);
            });
        }

        // A double-click on it must not reset the setting.
        let accessory = self.accessory.map(|accessory| {
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(accessory)
        });
        let slider = LumenSlider::new(self.slider)
            .vertical(self.vertical)
            .disabled(cfg.disabled)
            .movement(self.movement)
            .midi_learn_active(cfg.midi_learn_active)
            .is_learning(is_learning)
            .on_reset(self.on_reset.clone())
            .on_select_for_learn(self.on_select_for_learn.clone());

        if self.vertical {
            let value = match cfg.midi_mapping_label {
                _ if is_learning => "Turn".into(),
                Some(label) if cfg.midi_learn_active => label,
                None if cfg.midi_learn_active => "Pick".into(),
                _ => cfg.formatted_value,
            };
            return root
                .items_center()
                .text_center()
                .font_family(FONT_NARROW)
                .child(
                    div()
                        .text_size(px(14.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_nowrap()
                        .text_color(palette::text_primary())
                        .child(value),
                )
                .child(slider)
                .child(
                    // Room for two lines, so that faders side by side line up.
                    div()
                        // Long names use the gap between faders.
                        .mx(px(-3.0))
                        .min_h(px(30.0))
                        .text_size(px(12.0))
                        .line_height(px(15.0))
                        .text_color(palette::text_muted())
                        .child(cfg.label),
                )
                .children(accessory);
        }

        if self.bare && !cfg.midi_learn_active {
            return root.child(slider);
        }

        let clear_btn_id = ElementId::Name(format!("midi-clear-{}", cfg.learn_id).into());

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(if is_learning {
                                palette::accent()
                            } else {
                                palette::text_muted()
                            })
                            .child(cfg.label),
                    )
                    .when(is_learning, |el| {
                        el.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette::accent_bright())
                                .child("waiting for MIDI"),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .when_some(cfg.midi_mapping_label, |el, badge_label| {
                        let clear_cb = self.on_clear_midi.clone();
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(3.0))
                                .px(px(4.0))
                                .py(px(1.0))
                                .rounded(px(3.0))
                                .bg(palette::surface_elevated())
                                .border_1()
                                .border_color(palette::border_strong())
                                .text_size(px(11.0))
                                .text_color(palette::amber_text())
                                .child(badge_label)
                                .when(cfg.midi_learn_active, |badge| {
                                    badge.child(
                                        div()
                                            .id(clear_btn_id)
                                            .cursor_pointer()
                                            .text_color(palette::text_muted())
                                            .hover(|h| h.text_color(palette::rose_accent()))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |_, window, cx| {
                                                    cx.stop_propagation();
                                                    if let Some(cb) = &clear_cb {
                                                        cb(window, cx);
                                                    }
                                                },
                                            )
                                            .child("×"),
                                    )
                                }),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(palette::accent())
                            .min_w(px(34.0))
                            .text_right()
                            .child(cfg.formatted_value),
                    )
                    .children(accessory),
            );

        root.child(header).child(slider)
    }
}

/// Events emitted by [`RotaryKnobState`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RotaryKnobEvent {
    /// Emitted once at the start of a drag or reset gesture (for 1 clean undo step).
    DragStart,
    /// Emitted continuously while dragging or resetting.
    Change(f32),
    /// Emitted when a drag finishes or on double-click reset.
    Release(f32),
}

/// Retained state for a custom 270° GPU-rendered [`RotaryKnob`].
pub struct RotaryKnobState {
    min: f32,
    max: f32,
    step: f32,
    default_value: f32,
    value: f32,
    dragging: bool,
    drag_start_y: f32,
    drag_start_value: f32,
    hovered: bool,
}

impl EventEmitter<RotaryKnobEvent> for RotaryKnobState {}

impl RotaryKnobState {
    pub fn new(min: f32, max: f32, step: f32, default_value: f32, initial_value: f32) -> Self {
        Self {
            min,
            max,
            step: step.max(0.0),
            default_value: default_value.clamp(min, max),
            value: initial_value.clamp(min, max),
            dragging: false,
            drag_start_y: 0.0,
            drag_start_value: initial_value.clamp(min, max),
            hovered: false,
        }
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    #[inline]
    pub fn default_value(&self) -> f32 {
        self.default_value
    }

    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Normalized `[0.0, 1.0]` knob position.
    #[inline]
    pub fn normalized(&self) -> f32 {
        let span = self.max - self.min;
        if span <= f32::EPSILON {
            0.0
        } else {
            ((self.value - self.min) / span).clamp(0.0, 1.0)
        }
    }

    /// Updates value from external state (preset load, MIDI, undo) without emitting.
    /// Skipped while the user is actively dragging this knob.
    pub fn set_value(&mut self, value: f32, cx: &mut Context<Self>) {
        if self.dragging {
            return;
        }
        let clamped = value.clamp(self.min, self.max);
        if (self.value - clamped).abs() > 1e-4 {
            self.value = clamped;
            cx.notify();
        }
    }

    /// Cancels an active drag (for example when its panel closes mid-drag).
    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            cx.notify();
        }
    }

    fn quantize(&self, raw: f32) -> f32 {
        let clamped = raw.clamp(self.min, self.max);
        if self.step > 0.0 {
            let steps = ((clamped - self.min) / self.step).round();
            (self.min + steps * self.step).clamp(self.min, self.max)
        } else {
            clamped
        }
    }

    fn compute_drag_value(&self, y: f32, fine: bool) -> f32 {
        // Standard 140px vertical travel for full sweep; Shift gives 5x fine precision.
        let travel_px = if fine { 700.0 } else { 140.0 };
        let delta_norm = (self.drag_start_y - y) / travel_px;
        self.quantize(self.drag_start_value + delta_norm * (self.max - self.min))
    }

    fn begin_drag(&mut self, y: f32, cx: &mut Context<Self>) {
        self.dragging = true;
        self.drag_start_y = y;
        self.drag_start_value = self.value;
        cx.emit(RotaryKnobEvent::DragStart);
        cx.notify();
    }

    fn update_drag(&mut self, y: f32, fine: bool, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        let next = self.compute_drag_value(y, fine);
        if (self.value - next).abs() > f32::EPSILON {
            self.value = next;
            cx.emit(RotaryKnobEvent::Change(next));
            cx.notify();
        }
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            cx.emit(RotaryKnobEvent::Release(self.value));
            cx.notify();
        }
    }

    fn reset_to_default(&mut self, cx: &mut Context<Self>) {
        self.dragging = false;
        cx.emit(RotaryKnobEvent::DragStart);
        let target = self.default_value;
        self.value = target;
        cx.emit(RotaryKnobEvent::Change(target));
        cx.emit(RotaryKnobEvent::Release(target));
        cx.notify();
    }
}

/// Custom 270° GPU vector rotary knob built with `gpui::canvas` and `gpui::PathBuilder`.
#[derive(IntoElement)]
pub struct RotaryKnob {
    id: ElementId,
    state: Entity<RotaryKnobState>,
    label: SharedString,
    formatted_value: SharedString,
    help_key: SharedString,
    diameter: f32,
    on_hover_help: Option<HoverCallback>,
}

impl RotaryKnob {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<RotaryKnobState>,
        label: impl Into<SharedString>,
        formatted_value: impl Into<SharedString>,
        help_key: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            label: label.into(),
            formatted_value: formatted_value.into(),
            help_key: help_key.into(),
            diameter: 44.0,
            on_hover_help: None,
        }
    }

    /// Sets the knob dial diameter in logical pixels (default `44.0`).
    pub fn diameter(mut self, diameter: f32) -> Self {
        self.diameter = diameter.max(24.0);
        self
    }

    /// Invoked on hover enter/leave to drive the bottom `InfoBar`.
    pub fn on_hover_help(
        mut self,
        cb: impl Fn(Option<SharedString>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover_help = Some(Rc::new(cb));
        self
    }
}

impl RenderOnce for RotaryKnob {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snapshot = self.state.read(cx);
        let norm = snapshot.normalized();
        let active = snapshot.dragging || snapshot.hovered;
        let state_for_paint = self.state.clone();
        let state_for_hover = self.state.clone();
        let help_key = self.help_key.clone();
        let on_hover_help = self.on_hover_help;
        let diameter = self.diameter;

        let dial = canvas(
            move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _cx| {
                paint_rotary_knob(bounds, norm, active, window);

                let state_down = state_for_paint.clone();
                let hitbox_down = hitbox.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble()
                        && event.button == MouseButton::Left
                        && hitbox_down.is_hovered(window)
                    {
                        cx.stop_propagation();
                        state_down.update(cx, |s, cx| {
                            if event.click_count == 2 {
                                s.reset_to_default(cx);
                            } else {
                                s.begin_drag(f32::from(event.position.y), cx);
                            }
                        });
                    }
                });

                let state_move = state_for_paint.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() && state_move.read(cx).dragging {
                        let fine = event.modifiers.shift;
                        state_move.update(cx, |s, cx| {
                            s.update_drag(f32::from(event.position.y), fine, cx);
                        });
                    }
                });

                let state_up = state_for_paint.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble()
                        && event.button == MouseButton::Left
                        && state_up.read(cx).dragging
                    {
                        state_up.update(cx, |s, cx| s.end_drag(cx));
                    }
                });
            },
        )
        .w(px(diameter))
        .h(px(diameter))
        .cursor_ns_resize();

        div()
            .id(self.id)
            .test_support()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.0))
            .on_hover(move |hovered, window, cx| {
                state_for_hover.update(cx, |s, cx| {
                    if s.hovered != *hovered {
                        s.hovered = *hovered;
                        cx.notify();
                    }
                });
                if let Some(cb) = &on_hover_help {
                    cb(
                        if *hovered {
                            Some(help_key.clone())
                        } else {
                            None
                        },
                        window,
                        cx,
                    );
                }
            })
            .child(dial)
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(15.0))
                    .text_color(if active {
                        palette::text_primary()
                    } else {
                        palette::text_muted()
                    })
                    .child(self.label),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(15.0))
                    .text_color(palette::accent())
                    .child(self.formatted_value),
            )
    }
}

/// Paints a 270° conic/arc rotary knob from 7:30 (`135°` CW from +X) to 4:30 (`405°`).
fn paint_rotary_knob(bounds: Bounds<Pixels>, normalized: f32, active: bool, window: &mut Window) {
    let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
    let radius = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5) - 4.0;
    if radius <= 2.0 {
        return;
    }

    // Center cap disk
    let cap_r = (radius - 5.0).max(4.0);
    let cap_bounds = Bounds::new(
        point(px(cx - cap_r), px(cy - cap_r)),
        size(px(cap_r * 2.0), px(cap_r * 2.0)),
    );
    window.paint_quad(
        fill(cap_bounds, palette::surface_elevated()).corner_radii(Corners::all(px(cap_r))),
    );

    // 270° sweep: start at bottom-left (135° in screen Y-down coords), end at bottom-right (405°).
    let start_rad = 0.75 * PI;
    let total_sweep = 1.5 * PI;
    let stroke_opts = StrokeOptions {
        line_width: 3.0,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: 4.0,
    };

    // Background 270° track
    if let Some(track) = build_arc_path(
        cx,
        cy,
        radius,
        start_rad,
        start_rad + total_sweep,
        36,
        stroke_opts,
    ) {
        window.paint_path(track, palette::border_strong());
    }

    // Active value arc
    let value_rad = start_rad + total_sweep * normalized.clamp(0.0, 1.0);
    if normalized > 0.005 {
        let segs = ((normalized * 36.0).ceil() as usize).max(4);
        if let Some(arc) = build_arc_path(cx, cy, radius, start_rad, value_rad, segs, stroke_opts) {
            window.paint_path(
                arc,
                if active {
                    palette::accent_bright()
                } else {
                    palette::accent()
                },
            );
        }
    }

    // Pointer indicator line from inner cap toward active angle
    let inner_r = cap_r * 0.32;
    let outer_r = (cap_r - 1.5).max(inner_r + 1.0);
    let mut needle = PathBuilder::stroke(px(2.0)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: 2.0,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: 4.0,
    }));
    needle.move_to(point(
        px(cx + value_rad.cos() * inner_r),
        px(cy + value_rad.sin() * inner_r),
    ));
    needle.line_to(point(
        px(cx + value_rad.cos() * outer_r),
        px(cy + value_rad.sin() * outer_r),
    ));
    if let Ok(path) = needle.build() {
        window.paint_path(path, palette::text_primary());
    }
}

fn build_arc_path(
    cx: f32,
    cy: f32,
    radius: f32,
    start_rad: f32,
    end_rad: f32,
    segments: usize,
    stroke: StrokeOptions,
) -> Option<gpui_kit::Path> {
    let segs = segments.max(2);
    let mut builder = PathBuilder::fill().with_style(PathStyle::Stroke(stroke));
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let angle = start_rad + (end_rad - start_rad) * t;
        let pt = point(px(cx + angle.cos() * radius), px(cy + angle.sin() * radius));
        if i == 0 {
            builder.move_to(pt);
        } else {
            builder.line_to(pt);
        }
    }
    builder.build().ok()
}

/// Auto-disarm duration for [`ConfirmButton`].
const CONFIRM_RESET_DURATION: Duration = Duration::from_millis(3500);

/// Retained state for a 2-click destructive [`ConfirmButton`].
#[derive(Default)]
pub struct ConfirmButtonState {
    armed: bool,
    generation: u64,
}

impl ConfirmButtonState {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_armed(&self) -> bool {
        self.armed
    }

    /// Arms the button and schedules a 3.5s auto-reset timer guarded by `generation`.
    pub fn arm(&mut self, cx: &mut Context<Self>) {
        self.armed = true;
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CONFIRM_RESET_DURATION).await;
            let _ = this.update(cx, |state, cx| {
                if state.generation == generation && state.armed {
                    state.armed = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Immediately disarms the button (after confirmation or cancel).
    pub fn disarm(&mut self, cx: &mut Context<Self>) {
        if self.armed {
            self.armed = false;
            self.generation = self.generation.wrapping_add(1);
            cx.notify();
        }
    }
}

/// 2-click destructive confirmation button (e.g. `Start over` -> `Sure?`).
#[derive(IntoElement)]
pub struct ConfirmButton {
    id: ElementId,
    state: Entity<ConfirmButtonState>,
    label: SharedString,
    confirm_label: SharedString,
    quiet: bool,
    help_key: Option<SharedString>,
    on_confirm: Option<VoidCallback>,
    on_hover_help: Option<HoverCallback>,
}

impl ConfirmButton {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<ConfirmButtonState>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            label: label.into(),
            confirm_label: "Sure?".into(),
            quiet: false,
            help_key: None,
            on_confirm: None,
            on_hover_help: None,
        }
    }

    pub fn confirm_label(mut self, label: impl Into<SharedString>) -> Self {
        self.confirm_label = label.into();
        self
    }

    /// Looks like any other button until the first click.
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    pub fn help_key(mut self, key: impl Into<SharedString>) -> Self {
        self.help_key = Some(key.into());
        self
    }

    pub fn on_confirm(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(cb));
        self
    }

    pub fn on_hover_help(
        mut self,
        cb: impl Fn(Option<SharedString>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover_help = Some(Rc::new(cb));
        self
    }
}

impl RenderOnce for ConfirmButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let armed = self.state.read(cx).is_armed();
        let state_click = self.state.clone();
        let on_confirm = self.on_confirm;
        let display_label = if armed {
            self.confirm_label
        } else {
            self.label
        };

        let mut btn = Button::new(self.id)
            .label(display_label)
            .outline()
            .when(armed || !self.quiet, |b| b.danger())
            .small()
            .w_full()
            .toggled(armed)
            .when(armed, |b| b.bg(palette::rose_tint()))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let was_armed = state_click.read(cx).is_armed();
                if was_armed {
                    state_click.update(cx, |s, cx| s.disarm(cx));
                    if let Some(cb) = &on_confirm {
                        cb(window, cx);
                    }
                } else {
                    state_click.update(cx, |s, cx| s.arm(cx));
                }
            });

        if let (Some(key), Some(on_hover)) = (self.help_key, self.on_hover_help) {
            btn = btn.on_hover(move |hovered, window, cx| {
                on_hover(if *hovered { Some(key.clone()) } else { None }, window, cx);
            });
        }

        btn
    }
}

/// How long a peak mark stays at the loudest moment.
const PEAK_HOLD: Duration = Duration::from_millis(1000);
/// How far it falls in a second after that. The whole meter is 1.
const PEAK_FALL: f32 = 1.2;

/// The loudest moment of one band. It goes by the clock, not by how often it is drawn.
#[derive(Clone, Copy, Debug, Default)]
struct PeakHold {
    level: f32,
    /// When `level` was last reached.
    since: Option<Instant>,
}

impl PeakHold {
    /// Takes the level of `now` and returns where the mark is.
    fn update(&mut self, level: f32, now: Instant) -> f32 {
        let mark = self.since.map_or(0.0, |since| {
            let falling = now
                .saturating_duration_since(since)
                .saturating_sub(PEAK_HOLD);
            (self.level - falling.as_secs_f32() * PEAK_FALL).max(0.0)
        });
        if level >= mark {
            *self = Self {
                level,
                since: Some(now),
            };
            level
        } else {
            mark
        }
    }
}

/// Steps of one band's meter.
const METER_SEGMENTS: usize = 16;

/// Real-time Kick / Bass / Mids / Highs meters painted directly via `paint_quad`, each in steps
/// Four segmented music-drive meters (`Kick`, `Bass`, `Mids`, `Highs`), each paired with what
/// it moves in the current look. The bars show the driving level after `PulseTracker` and Hit
/// strength (with a peak mark and clip highlight at 100%), while a thin bottom tick marks raw
/// incoming sound. No clock of its own: the window repaints 20 times a second while music plays.
#[derive(IntoElement)]
pub struct AudioMeterBars {
    /// Driving level per band in `HitPart` order (`> 1.0` indicates clipping).
    drive: [f32; 4],
    /// Raw normalized FFT level per band (`0.0..=1.0`) for the incoming-sound tick.
    raw: [f32; 4],
    /// What each band drives in the current look, or `None` when unused.
    targets: [Option<SharedString>; 4],
    enabled: bool,
    /// A fader beside the bar of each band, if it has one.
    faders: [Option<AnyElement>; 4],
}

impl AudioMeterBars {
    /// Creates a meter readout from post-strength drive levels, raw input levels, and per-band
    /// target descriptions (`Kick`, `Bass`, `Mids`, `Highs`).
    pub fn new(
        drive: [f32; 4],
        raw: [f32; 4],
        targets: [Option<SharedString>; 4],
        enabled: bool,
    ) -> Self {
        Self {
            drive: drive.map(|level| level.max(0.0)),
            raw: raw.map(|level| level.clamp(0.0, 1.0)),
            targets,
            enabled,
            faders: [const { None }; 4],
        }
    }

    pub fn faders(mut self, faders: [Option<AnyElement>; 4]) -> Self {
        self.faders = faders;
        self
    }
}

impl RenderOnce for AudioMeterBars {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let enabled = self.enabled;
        let held = window.use_keyed_state("music-peaks", cx, |_, _| [PeakHold::default(); 4]);
        let now = Instant::now();
        let clamped_drive = self.drive.map(|level| level.clamp(0.0, 1.0));
        // No notify: this is already the drawing that shows it.
        let marks = held.update(cx, |held, _| {
            if !enabled {
                *held = Default::default();
                return [0.0; 4];
            }
            std::array::from_fn(|band| held[band].update(clamped_drive[band], now))
        });
        let [kick_t, bass_t, mids_t, highs_t] = self.targets;
        let bands = [
            (
                "Kick",
                self.drive[0],
                self.raw[0],
                marks[0],
                palette::music_kick(),
                kick_t,
            ),
            (
                "Bass",
                self.drive[1],
                self.raw[1],
                marks[1],
                palette::music_bass(),
                bass_t,
            ),
            (
                "Mids",
                self.drive[2],
                self.raw[2],
                marks[2],
                palette::music_mids(),
                mids_t,
            ),
            (
                "Highs",
                self.drive[3],
                self.raw[3],
                marks[3],
                palette::music_highs(),
                highs_t,
            ),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .w_full()
            .px(px(7.0))
            .py(px(7.0))
            .rounded(px(4.0))
            .bg(palette::surface_elevated())
            .border_1()
            .border_color(palette::border_subtle())
            .children(bands.into_iter().zip(self.faders).map(
                move |((label, drive, raw, mark, color, target), fader)| {
                    let used = target.is_some();
                    let effective_drive = if enabled { drive } else { 0.0 };
                    let effective_raw = if enabled { raw } else { 0.0 };
                    let row_opacity = if !enabled {
                        0.65
                    } else if used {
                        1.0
                    } else {
                        0.45
                    };
                    let target_text = target.unwrap_or_else(|| SharedString::from("nothing"));
                    let meter = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .opacity(row_opacity)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .w(px(36.0))
                                        .flex_shrink_0()
                                        .text_size(px(11.0))
                                        .font_weight(if used {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if used {
                                            color
                                        } else {
                                            palette::text_subtle()
                                        })
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.0))
                                        .text_color(if used {
                                            palette::text_muted()
                                        } else {
                                            palette::text_subtle()
                                        })
                                        .child(target_text),
                                ),
                        )
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_meter(
                                        bounds,
                                        effective_drive,
                                        effective_raw,
                                        mark,
                                        color,
                                        window,
                                    );
                                },
                            )
                            .w_full()
                            .h(px(10.0)),
                        );
                    // The bars stay equally long, so that they can be compared.
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(meter)
                        .child(div().w(px(74.0)).flex_shrink_0().children(fader))
                },
            ))
    }
}

/// One band as a row of steps lit up to the driving `level`. A bright end step flags clipping
/// (`level >= 1.0`), a full-height white tick marks the recent drive peak, and a thin lower tick
/// marks raw incoming sound so quiet or low-strength states stay legible.
fn paint_meter(
    bounds: Bounds<Pixels>,
    drive: f32,
    raw: f32,
    mark: f32,
    color: Hsla,
    window: &mut Window,
) {
    let across = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let gap = 1.0;
    let step = (across + gap) / METER_SEGMENTS as f32;
    let clamped = drive.clamp(0.0, 1.0);
    let clipping = drive > 1.001;
    let lit = (clamped * METER_SEGMENTS as f32).round() as usize;
    for at in 0..METER_SEGMENTS {
        let segment = Bounds::new(
            point(bounds.origin.x + px(at as f32 * step), bounds.origin.y),
            size(px((step - gap).max(1.0)), bounds.size.height),
        );
        let seg_color = if at < lit {
            if clipping && at == METER_SEGMENTS - 1 {
                palette::accent_bright()
            } else {
                color
            }
        } else {
            palette::well()
        };
        window.paint_quad(fill(segment, seg_color));
    }
    if raw > 0.02 {
        let left = (across * raw.clamp(0.0, 1.0) - 1.5).clamp(0.0, across - 2.0);
        let tick_h = (height * 0.45).max(3.0);
        let raw_tick = Bounds::new(
            point(
                bounds.origin.x + px(left),
                bounds.origin.y + px(height - tick_h),
            ),
            size(px(2.0), px(tick_h)),
        );
        window.paint_quad(fill(raw_tick, palette::text_muted()));
    }
    if mark > 0.02 {
        let left = (across * mark - 2.0).clamp(0.0, across - 2.0);
        let tick = Bounds::new(
            point(bounds.origin.x + px(left), bounds.origin.y),
            size(px(2.0), bounds.size.height),
        );
        window.paint_quad(fill(tick, palette::accent_bright()));
    }
}

/// Deferred floating stage-status pills rendered *above* the zero-copy `wgpu` canvas:
/// - Top-left `Show controls` unhide button (when `!controls_open`)
/// - Top-right `REC MM:SS` & `Blackout` live audience-impact indicators
/// - Top-center optional storage/warning notice banner
#[derive(IntoElement)]
pub struct FloatingStatusPills {
    controls_open: bool,
    recording_active: bool,
    recording_seconds: u32,
    blackout_active: bool,
    storage_notice: Option<(SharedString, VoidCallback)>,
    on_show_controls: Option<VoidCallback>,
    /// Set while everything is frozen.
    on_resume: Option<VoidCallback>,
}

impl FloatingStatusPills {
    pub fn new(
        controls_open: bool,
        recording_active: bool,
        recording_seconds: u32,
        blackout_active: bool,
    ) -> Self {
        Self {
            controls_open,
            recording_active,
            recording_seconds,
            blackout_active,
            storage_notice: None,
            on_show_controls: None,
            on_resume: None,
        }
    }

    /// A warning about saved files. A click calls `cb`, to close it.
    pub fn storage_notice(
        mut self,
        notice: Option<SharedString>,
        cb: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.storage_notice = notice.map(|notice| (notice, Rc::new(cb) as VoidCallback));
        self
    }

    /// Says that everything is frozen, also what the music moves. A click calls `cb`.
    pub fn frozen(mut self, frozen: bool, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_resume = frozen.then(|| Rc::new(cb) as VoidCallback);
        self
    }

    pub fn on_show_controls(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_show_controls = Some(Rc::new(cb));
        self
    }
}

impl RenderOnce for FloatingStatusPills {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let on_show_controls = self.on_show_controls;
        let has_status = self.recording_active || self.blackout_active || self.on_resume.is_some();
        let rec_label = format_mm_ss(self.recording_seconds);

        deferred(
            div()
                .absolute()
                .inset_0()
                .when(!self.controls_open, |root| {
                    root.child(
                        // Opaque backing: the button itself is translucent over the canvas.
                        div()
                            .absolute()
                            .top(px(16.0))
                            .left(px(16.0))
                            .rounded(px(5.0))
                            .bg(palette::sidebar_bg())
                            .child(
                                Button::new("lumen-unhide-sidebar-pill")
                                    .label("Show controls")
                                    .icon(IconName::PanelLeftOpen)
                                    .outline()
                                    .small()
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        if let Some(cb) = &on_show_controls {
                                            cb(window, cx);
                                        }
                                    }),
                            ),
                    )
                })
                .when(has_status, |root| {
                    root.child(
                        div()
                            .absolute()
                            .top(px(16.0))
                            .right(px(16.0))
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(8.0))
                            .when(self.recording_active, |col| {
                                col.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(999.0))
                                        .bg(palette::pill_backdrop())
                                        .border_1()
                                        .border_color(palette::red_live())
                                        .child(
                                            div()
                                                .w(px(8.0))
                                                .h(px(8.0))
                                                .rounded(px(999.0))
                                                .bg(palette::red_live()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(palette::red_live())
                                                .child(format!("REC {rec_label}")),
                                        ),
                                )
                            })
                            .when(self.blackout_active, |col| {
                                col.child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(4.0))
                                        .rounded(px(999.0))
                                        .bg(palette::pill_backdrop())
                                        .border_1()
                                        .border_color(palette::amber_accent())
                                        .text_size(px(12.0))
                                        .text_color(palette::amber_text())
                                        .child("Blackout · press B"),
                                )
                            })
                            .when_some(self.on_resume, |col, on_resume| {
                                col.child(
                                    div()
                                        .id("frozen-pill")
                                        .test_support()
                                        .cursor_pointer()
                                        .px(px(12.0))
                                        .py(px(4.0))
                                        .rounded(px(999.0))
                                        .bg(palette::pill_backdrop())
                                        .border_1()
                                        .border_color(palette::amber_accent())
                                        .text_size(px(12.0))
                                        .text_color(palette::amber_text())
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_resume(window, cx);
                                        })
                                        .child("Frozen · click to resume"),
                                )
                            }),
                    )
                })
                .when_some(self.storage_notice, |root, (notice, on_close)| {
                    root.child(
                        div()
                            .absolute()
                            .top(px(16.0))
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .id("storage-notice")
                                    .test_support()
                                    .occlude()
                                    .cursor_pointer()
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        on_close(window, cx);
                                    })
                                    .max_w(px(440.0))
                                    .px(px(14.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .bg(palette::panel_bg())
                                    .border_1()
                                    .border_color(palette::amber_accent())
                                    .text_size(px(12.0))
                                    .text_color(palette::amber_text())
                                    .child(notice)
                                    .child(
                                        div()
                                            .text_color(palette::text_muted())
                                            .child("Click to close"),
                                    ),
                            ),
                    )
                }),
        )
        .with_priority(25)
    }
}

/// Deferred bottom-center transient toast pill rendered above both the `wgpu` canvas
/// and `HelpModalOverlay` (`priority = 35`).
#[derive(IntoElement)]
pub struct DeferredToastOverlay {
    message: Option<SharedString>,
}

impl DeferredToastOverlay {
    pub fn new(message: Option<impl Into<SharedString>>) -> Self {
        Self {
            message: message.map(Into::into),
        }
    }
}

impl RenderOnce for DeferredToastOverlay {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Some(message) = self.message else {
            return div().into_any_element();
        };

        deferred(
            div()
                .absolute()
                .bottom(px(24.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .max_w(px(460.0))
                        .px(px(16.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(palette::panel_bg())
                        .border_1()
                        .border_color(palette::accent())
                        .text_size(px(12.0))
                        .text_color(palette::text_primary())
                        .child(message),
                ),
        )
        .with_priority(35)
        .into_any_element()
    }
}

/// Formats elapsed recording seconds as `MM:SS`.
pub fn format_mm_ss(total_seconds: u32) -> String {
    let mins = total_seconds / 60;
    let secs = total_seconds % 60;
    format!("{mins:02}:{secs:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_mark_holds_falls_and_is_pushed_up() {
        let start = Instant::now();
        let at = |millis: u64| start + Duration::from_millis(millis);
        let mut peak = PeakHold::default();
        assert_eq!(peak.update(0.8, at(0)), 0.8);
        // It stays for a second while the music is quiet.
        assert_eq!(peak.update(0.1, at(500)), 0.8);
        assert_eq!(peak.update(0.1, at(1000)), 0.8);
        // Then it falls, by the clock and not by the number of drawings.
        assert!((peak.update(0.1, at(1250)) - 0.5).abs() < 1e-3);
        assert!((peak.update(0.1, at(1500)) - 0.2).abs() < 1e-3);
        // A louder moment moves it up and holds it again.
        assert_eq!(peak.update(0.9, at(1600)), 0.9);
        assert_eq!(peak.update(0.0, at(2500)), 0.9);
        // It never falls below the level of now.
        assert_eq!(peak.update(0.3, at(9000)), 0.3);
    }

    #[test]
    fn a_press_on_the_cap_holds_it_without_moving_it() {
        let state = LumenSliderState::new(0.0, 100.0, 1.0, 50.0, 25.0);
        // A track of 200 from 10, so the cap is at 60.
        assert!((state.cap_offset(65.0, 10.0, 200.0) - 5.0).abs() < 1e-4);
        assert!(state.cap_offset(65.0, 10.0, 200.0).abs() <= CAP_REACH);
        assert!(state.cap_offset(110.0, 10.0, 200.0).abs() > CAP_REACH);
    }

    #[test]
    fn formats_recording_mm_ss() {
        assert_eq!(format_mm_ss(0), "00:00");
        assert_eq!(format_mm_ss(12), "00:12");
        assert_eq!(format_mm_ss(65), "01:05");
        assert_eq!(format_mm_ss(3661), "61:01");
    }

    #[test]
    fn lumen_slider_state_normalizes_steps_clamps_and_cancels_drag() {
        let mut state = LumenSliderState::new(0.0, 100.0, 5.0, 50.0, 25.0);
        assert!((state.normalized() - 0.25).abs() < 1e-5);
        assert!((state.quantize(27.4) - 25.0).abs() < 1e-5);
        assert!((state.quantize(27.6) - 30.0).abs() < 1e-5);
        assert!((state.quantize(-20.0) - 0.0).abs() < 1e-5);
        assert!((state.quantize(150.0) - 100.0).abs() < 1e-5);

        // Position mapping along a 200px track starting at x=10
        assert!((state.compute_position_value(110.0, 10.0, 200.0) - 50.0).abs() < 1e-5);
        assert!((state.compute_position_value(0.0, 10.0, 200.0) - 0.0).abs() < 1e-5);
        assert!((state.compute_position_value(500.0, 10.0, 200.0) - 100.0).abs() < 1e-5);

        // Fine mode (5x precision): +100px on a 200px track = +10% span (+10 units)
        state.drag_anchor = 110.0;
        state.drag_anchor_value = 50.0;
        assert!((state.compute_fine_value(210.0, 200.0) - 60.0).abs() < 1e-5);

        // Drag state flag & cancel
        state.dragging = true;
        assert!(state.is_dragging());
        state.dragging = false;
        assert!(!state.is_dragging());
    }

    #[test]
    fn rotary_knob_state_drag_fine_mode_and_cancel() {
        let mut state = RotaryKnobState::new(0.2, 5.0, 0.1, 1.0, 2.6);
        assert!((state.normalized() - 0.5).abs() < 1e-5);
        assert!((state.quantize(1.24) - 1.2).abs() < 1e-5);
        assert!((state.quantize(99.0) - 5.0).abs() < 1e-5);
        assert!((state.quantize(-10.0) - 0.2).abs() < 1e-5);

        // Normal vertical drag: 70px upward = +0.5 full sweep (+2.4)
        state.dragging = true;
        state.drag_start_y = 200.0;
        state.drag_start_value = 2.6;
        assert!((state.compute_drag_value(130.0, false) - 5.0).abs() < 1e-5);
        // Fine mode (5x): 70px upward = +0.1 full sweep (+0.48 -> quantized to 3.1)
        assert!((state.compute_drag_value(130.0, true) - 3.1).abs() < 1e-5);
        assert!(state.is_dragging());
        state.dragging = false;
        assert!(!state.is_dragging());
    }

    #[test]
    fn confirm_button_state_defaults_disarmed() {
        let state = ConfirmButtonState::new();
        assert!(!state.is_armed());
        assert_eq!(state.generation, 0);
    }
}
