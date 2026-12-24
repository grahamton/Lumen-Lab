//! Collapsible instrument sidebar (`ControlsShell`), top to bottom:
//! - Header (undo, redo, MIDI learn, help, hide)
//! - Source: 6 generators, `Surprise me` and the media picker
//! - 3 `RotaryKnob`s, plus banners while MIDI learning or editing a saved look
//! - Tab strip (`Shape`, `Color`, `Effects`, `Motion`, `Looks`, `Output`) over the only
//!   scrolling region
//! - Ableton-style `InfoBar` and the Freeze / Record footer

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Disableable as _, Sizable as _, Size};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use lumenlab_core::{
    GeneratorType, IDLE_HELP, MIDI_LEARN_HELP, MIDI_UNAVAILABLE_HELP, format_control_value,
};

use crate::commands::{AppStoreEntity, UiCommand};
use crate::controls::{act, hover_help, icon_button, menu_item, text_button, toggle_button};
use crate::projection_panel::{OutputPanelUiState, render_output_section};
use crate::sections::{
    SliderBank, render_section_color, render_section_effects, render_section_geometry,
    render_section_motion, render_section_presets,
};
use crate::theme::{SIDEBAR_WIDTH_PX, palette};
use crate::widgets::{ConfirmButtonState, RotaryKnob, RotaryKnobEvent, RotaryKnobState};

/// Horizontal padding shared by every sidebar block.
const PAD: f32 = 12.0;

/// Tab order as `(persisted key, label)`.
const SECTIONS: [(&str, &str); 6] = [
    ("geometry", "Shape"),
    ("color", "Color"),
    ("effects", "Effects"),
    ("motion", "Motion"),
    ("presets", "Looks"),
    ("output", "Output"),
];

/// Optional custom renderer slot for the `Output` tab (defaults to
/// [`crate::projection_panel::render_output_section`]).
pub type OutputSectionRenderer = Rc<
    dyn Fn(
        &Entity<AppStoreEntity>,
        &Entity<OutputPanelUiState>,
        &mut Window,
        &mut App,
    ) -> AnyElement,
>;

/// The collapsible Lumen Lab instrument sidebar view.
pub struct ControlsShell {
    store: Entity<AppStoreEntity>,
    sliders: SliderBank,
    knob_zoom: Entity<RotaryKnobState>,
    knob_speed: Entity<RotaryKnobState>,
    knob_hue: Entity<RotaryKnobState>,
    confirm_reset: Entity<ConfirmButtonState>,
    output_ui: Entity<OutputPanelUiState>,
    scroll_handle: ScrollHandle,
    was_controls_open: bool,
    open_section: String,
    output_renderer: OutputSectionRenderer,
    _subscriptions: Vec<Subscription>,
}

impl ControlsShell {
    pub fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        let sliders = SliderBank::new(&store, cx);
        let confirm_reset = cx.new(|_| ConfirmButtonState::new());
        let output_ui = cx.new(|cx| OutputPanelUiState::new(&store, cx));

        let (zoom, speed, hue, initial_section, controls_open) = {
            let state = &store.read(cx).state;
            let scene = state.effective_authored_scene_state();
            (
                scene.transforms.scale as f32,
                scene.generator.param3 as f32,
                scene.color.hue as f32,
                state.ui.last_active_section.clone(),
                state.ui.controls_open,
            )
        };

        let knob_zoom = cx.new(|_| RotaryKnobState::new(0.1, 5.0, 0.01, 1.0, zoom));
        let knob_speed = cx.new(|_| RotaryKnobState::new(0.0, 100.0, 1.0, 50.0, speed));
        let knob_hue = cx.new(|_| RotaryKnobState::new(-1.0, 1.0, 0.01, 0.0, hue));

        let mut subscriptions = Vec::new();

        // Wire the 3 TopStrip rotary knobs -> AppStoreEntity (1 clean undo step per drag gesture)
        subscriptions.push(subscribe_knob(
            &knob_zoom,
            &store,
            "transforms",
            "scale",
            cx,
        ));
        subscriptions.push(subscribe_knob(
            &knob_speed,
            &store,
            "generator",
            "param3",
            cx,
        ));
        subscriptions.push(subscribe_knob(&knob_hue, &store, "color", "hue", cx));

        // Observe every interactive sub-entity so hover/drag/arm/toggle repaints immediately
        subscriptions.push(cx.observe(&knob_zoom, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&knob_speed, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&knob_hue, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&confirm_reset, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&output_ui, |_, _, cx| cx.notify()));

        // Re-render sidebar and sync controls whenever AppStoreEntity notifies (never inside render!)
        subscriptions.push(cx.observe(&store, |this, store, cx| {
            let state = store.read(cx).state.clone();
            let open_mover = store.read(cx).open_mover.clone();
            let is_open = state.ui.controls_open;
            if !is_open && this.was_controls_open {
                this.cancel_all_drags(cx);
            }
            this.was_controls_open = is_open;
            this.sync_controls_from_state(&state, open_mover.as_deref(), cx);
            cx.notify();
        }));

        Self {
            store,
            sliders,
            knob_zoom,
            knob_speed,
            knob_hue,
            confirm_reset,
            output_ui,
            scroll_handle: ScrollHandle::new(),
            was_controls_open: controls_open,
            open_section: initial_section,
            output_renderer: Rc::new(render_output_section),
            _subscriptions: subscriptions,
        }
    }

    /// Replaces the `Output` tab body renderer.
    pub fn set_output_renderer(
        &mut self,
        renderer: impl Fn(
            &Entity<AppStoreEntity>,
            &Entity<OutputPanelUiState>,
            &mut Window,
            &mut App,
        ) -> AnyElement
        + 'static,
    ) {
        self.output_renderer = Rc::new(renderer);
    }

    fn select_section(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.open_section == key {
            return;
        }
        self.open_section = key.to_string();
        self.scroll_handle.set_offset(Default::default());
        self.store.update(cx, |s, _| {
            s.state.ui.last_active_section = key.to_string();
        });
        cx.notify();
    }

    fn sync_controls_from_state(
        &self,
        state: &lumenlab_core::AppState,
        open_mover: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.sliders.sync_from_state(state, open_mover, cx);
        let scene = state.effective_authored_scene_state();
        if !self.knob_zoom.read(cx).is_dragging() {
            self.knob_zoom
                .update(cx, |k, cx| k.set_value(scene.transforms.scale as f32, cx));
        }
        if !self.knob_speed.read(cx).is_dragging() {
            self.knob_speed
                .update(cx, |k, cx| k.set_value(scene.generator.param3 as f32, cx));
        }
        if !self.knob_hue.read(cx).is_dragging() {
            self.knob_hue
                .update(cx, |k, cx| k.set_value(scene.color.hue as f32, cx));
        }
    }

    fn cancel_all_drags(&self, cx: &mut Context<Self>) {
        self.sliders.cancel_all_drags(cx);
        self.knob_zoom.update(cx, |k, cx| k.cancel_drag(cx));
        self.knob_speed.update(cx, |k, cx| k.cancel_drag(cx));
        self.knob_hue.update(cx, |k, cx| k.cancel_drag(cx));
    }
}

fn subscribe_knob(
    knob: &Entity<RotaryKnobState>,
    store: &Entity<AppStoreEntity>,
    section: &'static str,
    param: &'static str,
    cx: &mut Context<ControlsShell>,
) -> Subscription {
    let store_sub = store.clone();
    cx.subscribe(
        knob,
        move |_, _, event: &RotaryKnobEvent, cx| match *event {
            RotaryKnobEvent::DragStart => {
                store_sub.update(cx, |s, _| {
                    s.state.push_undo();
                });
            }
            RotaryKnobEvent::Change(v) | RotaryKnobEvent::Release(v) => {
                store_sub.update(cx, |s, cx| {
                    if s.state.set_numeric_param(section, param, v as f64, false) {
                        cx.notify();
                    }
                });
            }
        },
    )
}

impl Render for ControlsShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.store.read(cx);
        let state = &snapshot.state;
        if !state.ui.controls_open {
            return div().into_any_element();
        }
        let global_pause = state.ui.global_pause;
        let recording = state.recording.is_active;
        let midi_learn_active = state.ui.midi_learn_active;
        let active_help = snapshot.active_help_entry();

        let body = match self.open_section.as_str() {
            "color" => render_section_color(&self.store, &self.sliders, cx),
            "effects" => render_section_effects(&self.store, &self.sliders, cx),
            "motion" => render_section_motion(&self.store, &self.sliders, cx),
            "presets" => render_section_presets(&self.store, &self.confirm_reset, cx),
            "output" => (self.output_renderer)(&self.store, &self.output_ui, window, cx),
            _ => render_section_geometry(&self.store, &self.sliders, cx),
        };

        div()
            .id("lumen-controls-sidebar")
            .test_support()
            .w(px(SIDEBAR_WIDTH_PX))
            .h_full()
            .bg(palette::sidebar_bg())
            .border_r_1()
            .border_color(palette::border_subtle())
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_header(cx))
            .child(self.render_source(cx))
            .child(self.render_knobs(cx))
            .when(midi_learn_active, |col| {
                col.child(self.render_midi_banner(cx))
            })
            .children(self.render_authoring_banner(cx))
            .child(self.render_tabs(cx))
            // Only the open tab scrolls, so sources, knobs and footer stay reachable.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("sidebar-scroll-body")
                            .test_support()
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .px(px(PAD))
                            .py(px(10.0))
                            .child(body),
                    )
                    .vertical_scrollbar(&self.scroll_handle),
            )
            // Fixed height so hover text never shifts controls out from under the cursor.
            .child(
                div()
                    .id("sidebar-info-bar")
                    .test_support()
                    .h(px(66.0))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .px(px(PAD))
                    .py(px(8.0))
                    .bg(palette::panel_bg())
                    .border_t_1()
                    .border_color(palette::border_subtle())
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .child(
                        div()
                            .text_color(palette::cyan_accent())
                            .child(active_help.map_or("Info", |h| h.name)),
                    )
                    .child(
                        div()
                            .text_color(palette::text_muted())
                            .child(active_help.map_or(IDLE_HELP, |h| h.tip)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .gap(px(8.0))
                    .px(px(PAD))
                    .py(px(8.0))
                    .border_t_1()
                    .border_color(palette::border_subtle())
                    .child(
                        toggle_button(
                            "footer-freeze-btn",
                            if global_pause { "Resume" } else { "Freeze" },
                            global_pause,
                        )
                        .icon(if global_pause {
                            IconName::Play
                        } else {
                            IconName::Pause
                        })
                        .with_size(Size::Medium)
                        .flex_1()
                        .on_hover(hover_help(&self.store, "ui.freeze"))
                        .on_click(act(&self.store, |s, _| {
                            s.state.ui.global_pause = !s.state.ui.global_pause;
                        })),
                    )
                    .child(
                        text_button("footer-rec-btn", if recording { "Stop" } else { "Record" })
                            .icon(if recording {
                                IconName::Square
                            } else {
                                IconName::Circle
                            })
                            .with_size(Size::Medium)
                            .when(recording, |b| b.danger())
                            .flex_1()
                            .on_hover(hover_help(&self.store, "ui.record"))
                            .on_click(act(&self.store, |s, cx| {
                                s.emit_command(UiCommand::ToggleRecord, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl ControlsShell {
    fn render_header(&self, cx: &App) -> impl IntoElement {
        let store = &self.store;
        let state = &store.read(cx).state;
        let midi_active = state.ui.midi_learn_active;
        let midi_tooltip = match state.midi.inputs.len() {
            0 => "MIDI learn (no controller connected)".to_string(),
            1 => "MIDI learn (1 controller)".to_string(),
            n => format!("MIDI learn ({n} controllers)"),
        };

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .pl(px(PAD))
            .pr(px(8.0))
            .h(px(40.0))
            .border_b_1()
            .border_color(palette::border_subtle())
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette::cyan_accent())
                    .child("Lumen Lab"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        icon_button("hdr-undo", IconName::Undo2, "Undo (Ctrl+Z)")
                            .disabled(!state.history.can_undo())
                            .on_click(act(store, |s, cx| {
                                if s.state.undo() {
                                    s.emit_command(UiCommand::TriggerToast("Undo".into()), cx);
                                }
                            })),
                    )
                    .child(
                        icon_button("hdr-redo", IconName::Redo2, "Redo (Ctrl+Shift+Z)")
                            .disabled(!state.history.can_redo())
                            .on_click(act(store, |s, cx| {
                                if s.state.redo() {
                                    s.emit_command(UiCommand::TriggerToast("Redo".into()), cx);
                                }
                            })),
                    )
                    .child(
                        icon_button("hdr-midi", IconName::KeyboardMusic, midi_tooltip)
                            .toggled(midi_active)
                            .when(midi_active, |b| b.primary())
                            .on_click(act(store, |s, _| {
                                let next = !s.state.ui.midi_learn_active;
                                s.state.set_midi_learn(next);
                            })),
                    )
                    .child(
                        icon_button("hdr-help", IconName::CircleQuestionMark, "Help (?)").on_click(
                            act(store, |s, _| {
                                s.state.ui.help_open = !s.state.ui.help_open;
                            }),
                        ),
                    )
                    .child(
                        icon_button("hdr-hide", IconName::PanelLeftClose, "Hide panel (H)")
                            .on_click(act(store, |s, _| {
                                s.state.ui.controls_open = false;
                            })),
                    ),
            )
    }

    /// Generator grid, `Surprise me`, and the media picker.
    fn render_source(&self, cx: &App) -> impl IntoElement {
        let store = &self.store;
        let state = &store.read(cx).state;
        let scene = state.effective_authored_scene_state();
        let active_gen = scene.generator.generator_type;
        let active_media = (active_gen == GeneratorType::None)
            .then_some(scene.active_media_id.as_deref())
            .flatten()
            .and_then(|id| state.media_library.iter().find(|m| m.id == id))
            .map(|m| m.name.clone());
        let has_media = !state.media_library.is_empty();

        let generators = [
            (
                "gen-fib",
                "Spiral",
                "generator.fibonacci",
                IconName::Shell,
                GeneratorType::Fibonacci,
            ),
            (
                "gen-vor",
                "Cells",
                "generator.voronoi",
                IconName::Hexagon,
                GeneratorType::Voronoi,
            ),
            (
                "gen-grid",
                "Grid",
                "generator.grid",
                IconName::Grid3x3,
                GeneratorType::Grid,
            ),
            (
                "gen-liq",
                "Lava",
                "generator.liquid",
                IconName::Droplets,
                GeneratorType::Liquid,
            ),
            (
                "gen-pla",
                "Plasma",
                "generator.plasma",
                IconName::Zap,
                GeneratorType::Plasma,
            ),
            (
                "gen-fra",
                "Fractal",
                "generator.fractal",
                IconName::Snowflake,
                GeneratorType::Fractal,
            ),
            (
                "gen-gat",
                "Gates",
                "generator.gates",
                IconName::Frame,
                GeneratorType::Gates,
            ),
        ];

        let media_button = toggle_button(
            "topstrip-image-btn",
            active_media.clone().unwrap_or_else(|| "Media".into()),
            active_media.is_some(),
        )
        .icon(IconName::ImagePlus)
        .w_full()
        .on_hover(hover_help(
            store,
            if has_media {
                "media.bin"
            } else {
                "generator.image"
            },
        ));

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.0))
            .px(px(PAD))
            .pt(px(10.0))
            .child(
                div()
                    .grid()
                    .grid_cols(3)
                    .gap(px(6.0))
                    .children(
                        generators
                            .into_iter()
                            .map(|(id, label, help, icon, gen_type)| {
                                toggle_button(id, label, active_gen == gen_type)
                                    .icon(icon)
                                    .w_full()
                                    .on_hover(hover_help(store, help))
                                    .on_click(act(store, move |s, _| {
                                        s.state.set_generator(|g| g.generator_type = gen_type);
                                    }))
                            }),
                    )
                    .child(
                        Button::new("sidebar-surprise-btn")
                            .label("Surprise me")
                            .icon(IconName::Dices)
                            .primary()
                            .small()
                            .w_full()
                            .on_hover(hover_help(store, "ui.surprise"))
                            .on_click(act(store, |s, _| s.state.randomize())),
                    )
                    .child(if has_media {
                        let store = store.clone();
                        media_button
                            .dropdown_caret(true)
                            .dropdown_menu(move |menu, _, cx| {
                                let state = &store.read(cx).state;
                                let active = state.effective_authored_scene_state();
                                let active_id = (active.generator.generator_type
                                    == GeneratorType::None)
                                    .then_some(active.active_media_id)
                                    .flatten();
                                state
                                    .media_library
                                    .iter()
                                    .fold(menu.scrollable(true).max_h(px(360.0)), |menu, asset| {
                                        let id = asset.id.clone();
                                        menu.item(menu_item(
                                            &store,
                                            asset.name.clone(),
                                            active_id.as_ref() == Some(&asset.id),
                                            move |s, _| {
                                                s.state.set_active_media_asset(&id);
                                                s.state.set_generator(|g| {
                                                    g.generator_type = GeneratorType::None;
                                                });
                                            },
                                        ))
                                    })
                                    .separator()
                                    .item(
                                        menu_item(&store, "Add image or video", false, |s, cx| {
                                            s.emit_command(UiCommand::OpenMediaFile, cx);
                                        })
                                        .icon(IconName::Plus),
                                    )
                            })
                            .into_any_element()
                    } else {
                        media_button
                            .on_click(act(store, |s, cx| {
                                s.emit_command(UiCommand::OpenMediaFile, cx);
                            }))
                            .into_any_element()
                    }),
            )
    }

    fn render_knobs(&self, cx: &App) -> impl IntoElement {
        let scene = self.store.read(cx).state.effective_authored_scene_state();
        let knob = |id: &'static str, state: &Entity<RotaryKnobState>, label, value, help| {
            let store = self.store.clone();
            RotaryKnob::new(id, state.clone(), label, value, help).on_hover_help(
                move |key, _, cx| {
                    store.update(cx, |s, cx| {
                        s.set_hover_help(key.map(|k| k.to_string()), cx);
                    });
                },
            )
        };

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_around()
            .px(px(PAD))
            .py(px(8.0))
            .child(knob(
                "knob-zoom",
                &self.knob_zoom,
                "Zoom",
                format_control_value("transforms", "scale", scene.transforms.scale, 0.01),
                "transforms.scale",
            ))
            .child(knob(
                "knob-speed",
                &self.knob_speed,
                "Speed",
                format_control_value("generator", "param3", scene.generator.param3, 1.0),
                "generator.param3",
            ))
            .child(knob(
                "knob-hue",
                &self.knob_hue,
                "Hue",
                format_control_value("color", "hue", scene.color.hue, 0.01),
                "color.hue",
            ))
    }

    fn render_midi_banner(&self, cx: &App) -> impl IntoElement {
        let has_device = !self.store.read(cx).state.midi.inputs.is_empty();
        banner(palette::amber_accent())
            .child(if has_device {
                MIDI_LEARN_HELP
            } else {
                MIDI_UNAVAILABLE_HELP
            })
            .child(
                text_button("midi-learn-done-btn", "Done")
                    .on_click(act(&self.store, |s, _| s.state.set_midi_learn(false))),
            )
    }

    /// Banner shown while a saved look is being edited instead of the main visual.
    fn render_authoring_banner(&self, cx: &App) -> Option<impl IntoElement> {
        let state = &self.store.read(cx).state;
        let id = state.scene_editor.active_scene_id.as_ref()?;
        let name = state
            .scenes
            .iter()
            .find(|s| s.id == *id)
            .map_or("Saved look", |s| s.name.as_str());
        let title = match &state.scene_editor.source_surface_name {
            Some(surface) => format!("Editing {name} (on {surface})"),
            None => format!("Editing {name}"),
        };

        Some(
            banner(palette::cyan_accent())
                .child(
                    div()
                        .text_color(palette::text_primary())
                        .child(SharedString::from(title)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(
                            Button::new("authoring-done-btn")
                                .label("Done editing")
                                .primary()
                                .small()
                                .flex_1()
                                .on_click(act(&self.store, |s, _| {
                                    s.state.stop_scene_edit(true);
                                })),
                        )
                        .child(
                            text_button("authoring-use-main-btn", "Use on main")
                                .flex_1()
                                .on_click(act(&self.store, |s, _| {
                                    s.state.stop_scene_edit(false);
                                })),
                        ),
                ),
        )
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = SECTIONS
            .iter()
            .position(|(key, _)| *key == self.open_section)
            .unwrap_or(0);
        div()
            .flex_shrink_0()
            .px(px(PAD))
            .border_b_1()
            .border_color(palette::border_subtle())
            .child(
                TabBar::new("section-tabs")
                    .underline()
                    .small()
                    .selected_index(selected)
                    .children(SECTIONS.iter().map(|(_, label)| Tab::new().label(*label)))
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.select_section(SECTIONS[*ix].0, cx);
                    })),
            )
    }
}

fn banner(color: gpui_kit::Hsla) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(6.0))
        .mx(px(PAD))
        .mb(px(6.0))
        .p(px(8.0))
        .rounded(px(6.0))
        .bg(palette::surface_elevated())
        .border_1()
        .border_color(color)
        .text_size(px(12.0))
        .line_height(px(16.0))
        .text_color(palette::text_muted())
}
