//! The settings as rows and faders, the Looks panel, and [`SliderBank`] managing all custom
//! [`LumenSliderState`] entities synced bidirectionally with [`AppStoreEntity`].

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, Window, div, prelude::FluentBuilder as _, px,
};
use lumenlab_core::{
    ALL_CONTROLS, AppState, HitPart, MAX_SPIN, Mover, format_control_value, get_control_spec,
    get_midi_mapping_label, loops,
};

use crate::commands::{AppStoreEntity, UiCommand};
use crate::controls::{act, field_label, heading, hover_help, icon_button, text_button};
use crate::look_pads::{Renaming, render_look_pads};
use crate::theme::palette;
use crate::widgets::{
    ConfirmButton, ConfirmButtonState, LumenParamRow, LumenSlider, LumenSliderEvent,
    LumenSliderState, ParamRowConfig, SliderMovement,
};

/// Owns a custom [`LumenSliderState`] entity for every numeric parameter in [`ALL_CONTROLS`]
/// and keeps them bidirectionally synchronized with [`AppStoreEntity`].
pub struct SliderBank {
    sliders: HashMap<(&'static str, &'static str), Entity<LumenSliderState>>,
    /// How much the open mover hits, and how fast it spins. Only one is open at a time.
    hit_amount: Entity<LumenSliderState>,
    spin_speed: Entity<LumenSliderState>,
    _subscriptions: Vec<Subscription>,
}

impl SliderBank {
    /// Creates all parameter sliders, subscribes to [`LumenSliderEvent`] (recording 1 clean
    /// undo step per drag gesture), and observes every slider so hover/drag repaints immediately.
    pub fn new<V: 'static>(store: &Entity<AppStoreEntity>, cx: &mut Context<V>) -> Self {
        let mut sliders = HashMap::with_capacity(ALL_CONTROLS.len());
        let mut subscriptions = Vec::with_capacity(ALL_CONTROLS.len() * 2);

        for spec in ALL_CONTROLS {
            let initial = store
                .read(cx)
                .state
                .get_numeric_param(spec.section, spec.param)
                .unwrap_or(spec.min)
                .clamp(spec.min, spec.max);
            let default_val = AppState::default_numeric_param(spec.section, spec.param)
                .unwrap_or(spec.min)
                .clamp(spec.min, spec.max);

            let slider = cx.new(|_| {
                LumenSliderState::new(
                    spec.min as f32,
                    spec.max as f32,
                    spec.step as f32,
                    spec.flip(default_val) as f32,
                    spec.flip(initial) as f32,
                )
            });

            let store_sub = store.clone();
            let section = spec.section;
            let param = spec.param;
            let sub = cx.subscribe(
                &slider,
                move |_, _, event: &LumenSliderEvent, cx| match *event {
                    LumenSliderEvent::DragStart => {
                        store_sub.update(cx, |s, cx| {
                            s.cancel_look_transition();
                            s.state.push_undo();
                            cx.notify();
                        });
                    }
                    LumenSliderEvent::Change(v) | LumenSliderEvent::Release(v) => {
                        store_sub.update(cx, |s, cx| {
                            let v = spec.flip(v.into());
                            if s.state.set_numeric_param(section, param, v, false) {
                                cx.notify();
                            }
                        });
                    }
                },
            );
            let obs = cx.observe(&slider, |_, _, cx| cx.notify());

            sliders.insert((spec.section, spec.param), slider);
            subscriptions.push(sub);
            subscriptions.push(obs);
        }

        let hit_amount = cx.new(|_| LumenSliderState::new(0.0, 100.0, 1.0, 20.0, 20.0));
        let limit = MAX_SPIN as f32;
        let spin_speed = cx.new(|_| LumenSliderState::new(-limit, limit, 1.0, 10.0, 10.0));
        for slider in [&hit_amount, &spin_speed] {
            let store = store.clone();
            subscriptions.push(
                cx.subscribe(slider, move |_, _, event: &LumenSliderEvent, cx| {
                    store.update(cx, |s, cx| match *event {
                        LumenSliderEvent::DragStart => {
                            s.cancel_look_transition();
                            s.state.push_undo();
                            cx.notify();
                        }
                        LumenSliderEvent::Change(v) | LumenSliderEvent::Release(v) => {
                            let Some(path) = s.open_mover.clone() else {
                                return;
                            };
                            s.state.with_active_scene_snapshot(|scene| {
                                match scene.movers.0.get_mut(&path) {
                                    Some(Mover::Hit { amount, .. }) => *amount = v.into(),
                                    Some(Mover::Spin { speed }) => *speed = v.into(),
                                    None => {}
                                }
                            });
                            cx.notify();
                        }
                    });
                }),
            );
            subscriptions.push(cx.observe(slider, |_, _, cx| cx.notify()));
        }

        Self {
            sliders,
            hit_amount,
            spin_speed,
            _subscriptions: subscriptions,
        }
    }

    /// Pushes current `AppState` numeric values into every non-dragging `LumenSliderState`
    /// (called from `PanelsShell`'s `cx.observe(&store)` — never while drawing).
    pub fn sync_from_state(&self, state: &AppState, open_mover: Option<&str>, cx: &mut App) {
        let scene = state.effective_authored_scene_state();
        match open_mover.and_then(|path| scene.movers.get(path)) {
            Some(Mover::Hit { amount, .. }) => {
                self.hit_amount
                    .update(cx, |s, cx| s.set_value(amount as f32, cx));
            }
            Some(Mover::Spin { speed }) => {
                self.spin_speed
                    .update(cx, |s, cx| s.set_value(speed as f32, cx));
            }
            None => {}
        }
        for spec in ALL_CONTROLS {
            let Some(slider) = self.sliders.get(&(spec.section, spec.param)) else {
                continue;
            };
            if slider.read(cx).is_dragging() {
                continue;
            }
            let Some(raw) = state.get_numeric_param(spec.section, spec.param) else {
                continue;
            };
            let target = spec.flip(raw.clamp(spec.min, spec.max)) as f32;
            slider.update(cx, |s, cx| s.set_value(target, cx));
        }
    }

    /// Cancels any active slider drag (e.g. when its panel is closed mid-drag).
    pub fn cancel_all_drags(&self, cx: &mut App) {
        for slider in (self.sliders.values()).chain([&self.hit_amount, &self.spin_speed]) {
            if slider.read(cx).is_dragging() {
                slider.update(cx, |s, cx| s.cancel_drag(cx));
            }
        }
    }

    /// Looks up the `LumenSliderState` entity for `(section, param)`.
    pub fn get(
        &self,
        section: &'static str,
        param: &'static str,
    ) -> Option<Entity<LumenSliderState>> {
        self.sliders.get(&(section, param)).cloned()
    }
}

/// Builds a [`LumenParamRow`] bound to [`AppStoreEntity`] + [`SliderBank`] for `(section, param)`.
pub fn render_param_row(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    section: &'static str,
    param: &'static str,
    cx: &App,
) -> AnyElement {
    let Some((row, strip)) = param_row(store, sliders, section, param, cx) else {
        return div().into_any_element();
    };
    // Beside the row and not in it, so that a double-click in the strip does not reset the row.
    div().child(row).children(strip).into_any_element()
}

/// Only the slider of a setting, for a place that names it already.
pub(crate) fn render_bare_slider(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    section: &'static str,
    param: &'static str,
    cx: &App,
) -> Option<AnyElement> {
    param_row(store, sliders, section, param, cx).map(|(row, _)| row.bare().into_any_element())
}

/// The same setting as an upright fader, for a panel. It has no room for the choices of how it
/// moves, so the panel shows those.
pub fn render_param_fader(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    section: &'static str,
    param: &'static str,
    cx: &App,
) -> AnyElement {
    param_row(store, sliders, section, param, cx).map_or_else(
        || div().into_any_element(),
        |(row, _)| row.vertical().into_any_element(),
    )
}

/// The choices of how the setting moves, if they are open.
pub(crate) fn render_open_mover(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    section: &'static str,
    param: &'static str,
    cx: &App,
) -> Option<AnyElement> {
    param_row(store, sliders, section, param, cx)?.1
}

/// A setting with everything wired up, and the choices of how it moves if they are open.
fn param_row(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    section: &'static str,
    param: &'static str,
    cx: &App,
) -> Option<(LumenParamRow, Option<AnyElement>)> {
    let spec = get_control_spec(section, param)?;
    let slider = sliders.get(section, param)?;

    let snapshot = store.read(cx);
    let state = &snapshot.state;
    let value = state.get_numeric_param(section, param).unwrap_or(spec.min);
    let learn_id = format!("{section}.{param}");
    let name = snapshot.help_for(&learn_id).map_or(spec.label, |h| h.name);
    let formatted_value = format_control_value(section, param, value, spec.step);
    let midi_learn_active = state.ui.midi_learn_active;
    let is_learning = state.ui.midi_learn_id.as_deref() == Some(learn_id.as_str());
    let midi_mapping_label =
        get_midi_mapping_label(&state.midi.mappings, &learn_id).map(SharedString::from);

    let config = ParamRowConfig {
        id: ElementId::Name(format!("param-{learn_id}").into()),
        learn_id: SharedString::from(learn_id.clone()),
        label: name.into(),
        formatted_value: SharedString::from(formatted_value),
        midi_learn_active,
        is_learning,
        midi_mapping_label,
        disabled: false,
    };

    let scene = state.effective_authored_scene_state();
    let spec_moves = scene.can_move(&learn_id);
    let mover = scene.mover(&learn_id);
    let movement = mover.map(|mover| {
        let at = |value: f64| spec.normalize(value) as f32;
        let (from, to) = if mover.is_spin() && loops(spec) {
            (0.0, 1.0)
        } else {
            (at(value), at(mover.far_end(spec, value)))
        };
        SliderMovement {
            from,
            to,
            now: at(snapshot.moving.get(&learn_id).copied().unwrap_or(value)),
            color: palette::mover(&mover),
        }
    });
    let is_open = spec_moves && snapshot.open_mover.as_ref() == Some(&learn_id);
    let move_button = spec_moves.then(|| {
        let path = learn_id.clone();
        let label = match mover {
            None => "+ Move",
            Some(Mover::Hit { .. }) => "Hit",
            Some(Mover::Spin { .. }) => "Spin",
        };
        text_button(ElementId::Name(format!("move-{path}").into()), label)
            .xsmall()
            .toggled(is_open)
            .when_some(mover, |b, mover| b.text_color(palette::mover(&mover)))
            .on_hover(hover_help(store, "mover.button"))
            .on_click(act(store, move |s, _| {
                s.open_mover = (s.open_mover.as_ref() != Some(&path)).then(|| path.clone());
            }))
    });
    let strip = is_open.then(|| {
        let music = state.audio.enabled;
        render_mover_strip(store, sliders, &learn_id, name, mover, music)
    });

    let store_reset = store.clone();
    let slider_reset = slider.clone();
    let label_reset = name;

    let store_learn = store.clone();
    let learn_id_select = learn_id.clone();

    let store_clear = store.clone();
    let learn_id_clear = learn_id;

    let store_hover = store.clone();

    let row = LumenParamRow::new(slider, config)
        .movement(movement)
        .when_some(move_button, |row, button| row.accessory(button))
        .on_reset(move |_, cx| {
            let default_val = store_reset.read(cx).state.default_param_now(section, param);
            if let Some(default_val) = default_val {
                store_reset.update(cx, |s, cx| {
                    s.cancel_look_transition();
                    s.state.push_undo();
                    s.state
                        .set_numeric_param(section, param, default_val, false);
                    s.emit_command(UiCommand::TriggerToast(format!("Reset {label_reset}")), cx);
                });
                let clamped = spec.flip(default_val.clamp(spec.min, spec.max)) as f32;
                slider_reset.update(cx, |s, cx| {
                    s.cancel_drag(cx);
                    s.set_value(clamped, cx);
                });
            }
        })
        .on_select_for_learn(move |_, cx| {
            store_learn.update(cx, |s, cx| {
                if s.state.ui.midi_learn_active
                    && s.state.ui.midi_learn_id.as_deref() != Some(learn_id_select.as_str())
                {
                    s.state.ui.midi_learn_id = Some(learn_id_select.clone());
                    cx.notify();
                }
            });
        })
        .on_clear_midi(move |_, cx| {
            store_clear.update(cx, |s, cx| {
                s.state.clear_midi_mappings_for(&learn_id_clear);
                cx.notify();
            });
        })
        .on_hover_help(move |key, _, cx| {
            store_hover.update(cx, |s, cx| {
                s.set_hover_help(key.map(|k| k.to_string()), cx);
            });
        });
    Some((row, strip))
}

/// Chooses how the setting `path` moves: one press for what moves it, then how much.
fn render_mover_strip(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    path: &str,
    name: &'static str,
    mover: Option<Mover>,
    music: bool,
) -> AnyElement {
    let slider = |label: &'static str, value: f64, help, slider: &Entity<LumenSliderState>| {
        div()
            .id(label)
            .on_hover(hover_help(store, help))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(field_label(label))
                    .child(field_label(format!("{value:.0}"))),
            )
            .child(LumenSlider::new(slider.clone()))
    };
    // A press on what already moves it keeps how much, and adds no step to Undo.
    let hit = |part| {
        let amount = match mover {
            Some(Mover::Hit { amount, .. }) => amount,
            _ => match Mover::HIT {
                Mover::Hit { amount, .. } => amount,
                Mover::Spin { .. } => 0.0,
            },
        };
        Some(Mover::Hit { part, amount })
    };
    let spin = match mover {
        Some(Mover::Spin { .. }) => mover,
        _ => Some(Mover::SPIN),
    };
    let source = |id: &'static str, label: &'static str, help, next: Option<Mover>| {
        let on = match (mover, next) {
            (Some(Mover::Hit { part, .. }), Some(Mover::Hit { part: other, .. })) => part == other,
            (Some(Mover::Spin { .. }), Some(Mover::Spin { .. })) | (None, None) => true,
            _ => false,
        };
        let color = next.map_or_else(palette::text_subtle, |mover| palette::mover(&mover));
        let path = path.to_string();
        text_button(id, label)
            .compact()
            .flex_auto()
            .px_0()
            .h(px(28.0))
            .toggled(on)
            // Selected, so that hovering does not take its colour away.
            .selected(on)
            .border_color(color)
            .when(on, |b| b.bg(color).text_color(palette::dark_ink()))
            .on_hover(hover_help(store, help))
            .on_click(act(store, move |s, _| {
                if !on {
                    s.state.set_mover(&path, next);
                }
            }))
    };
    // What "Reset" goes back to: the same source, as strong or as fast as a new one.
    let fresh = mover.map(|mover| match (mover, Mover::HIT) {
        (Mover::Hit { part, .. }, Mover::Hit { amount, .. }) => Mover::Hit { part, amount },
        _ => Mover::SPIN,
    });
    let reset_path = path.to_string();
    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(heading(format!("How {name} moves"))),
        )
        .child(
            icon_button("mover-reset", IconName::RotateCcw, "Reset how much")
                .disabled(mover == fresh)
                .on_click(act(store, move |s, _| {
                    s.state.set_mover(&reset_path, fresh);
                })),
        )
        .child(
            icon_button("mover-close", IconName::X, "Close (Esc)")
                .on_click(act(store, |s, _| s.open_mover = None)),
        );
    // "Drift" in Motion is a Spin on these two.
    let drifts = matches!(path, "transforms.rotation" | "transforms.x");
    div()
        .id("mover-strip")
        .test_support()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(8.0))
        .rounded(px(5.0))
        .bg(palette::surface_elevated())
        .child(header)
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(2.0))
                .child(source("mover-off", "Off", "mover.off", None))
                .child(source("hit-kick", "Kick", "mover.part", hit(HitPart::Kick)))
                .child(source("hit-bass", "Bass", "mover.part", hit(HitPart::Bass)))
                .child(source("hit-mids", "Mids", "mover.part", hit(HitPart::Mids)))
                .child(source("hit-highs", "Highs", "mover.part", hit(HitPart::Highs)))
                .child(source("mover-spin", "Spin", "mover.spin", spin)),
        )
        .when(drifts, |strip| {
            strip.child(field_label(
                "Drift in Motion is this Spin, on Angle and Position X. A Hit here takes its place.",
            ))
        })
        .map(|strip| match mover {
            None => strip,
            Some(Mover::Spin { speed }) => {
                strip.child(slider("Speed", speed, "mover.speed", &sliders.spin_speed))
            }
            Some(Mover::Hit { amount, .. }) => strip
                .child(slider(
                    "How much",
                    amount,
                    "mover.amount",
                    &sliders.hit_amount,
                ))
                .when(!music, |strip| {
                    strip.child(
                        text_button("mover-listen", "Listen to music")
                            .on_hover(hover_help(store, "audio.listen"))
                            .on_click(act(store, |s, _| s.state.audio.enabled = true)),
                    )
                }),
        })
        .into_any_element()
}

/// What the Looks panel asks about before it does it.
pub struct LooksUiState {
    reset: Entity<ConfirmButtonState>,
    load: Entity<ConfirmButtonState>,
    delete: Entity<ConfirmButtonState>,
    /// The look or the pattern file that `delete` is about.
    delete_id: String,
    /// Whether Rename and Delete show. They are off at each start, as a show needs neither.
    pub(crate) editing: bool,
    pub(crate) renaming: Option<Renaming>,
    _subscriptions: Vec<Subscription>,
}

impl LooksUiState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let [reset, load, delete] = std::array::from_fn(|_| cx.new(|_| ConfirmButtonState::new()));
        let subscriptions = [&reset, &load, &delete]
            .map(|state| cx.observe(state, |_, _, cx| cx.notify()))
            .into();
        Self {
            reset,
            load,
            delete,
            delete_id: String::new(),
            editing: false,
            renaming: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn is_delete_armed(&self, id: &str, cx: &App) -> bool {
        self.delete_id == id && self.delete.read(cx).is_armed()
    }

    /// Whether this click is the second one, which deletes the look.
    pub(crate) fn confirms_delete(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let is_second = self.is_delete_armed(id, cx);
        self.delete_id = id.to_string();
        self.delete.update(cx, |state, cx| {
            if is_second {
                state.disarm(cx);
            } else {
                state.arm(cx);
            }
        });
        is_second
    }
}

/// Renders the Looks panel (the pads of all looks, 4K PNG export,
/// save/load project, and 2-click `Start over`).
pub fn render_section_presets(
    store: &Entity<AppStoreEntity>,
    ui_state: &Entity<LooksUiState>,
    cx: &App,
) -> AnyElement {
    let ui = ui_state.read(cx);
    let on_hover_help = {
        let store = store.clone();
        move |key: Option<SharedString>, _: &mut Window, cx: &mut App| {
            store.update(cx, |s, cx| {
                s.set_hover_help(key.map(|k| k.to_string()), cx);
            });
        }
    };
    let store_reset = store.clone();
    let store_load = store.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(render_look_pads(store, ui_state, cx))
        .child(div().pt(px(6.0)).child(heading("Files")))
        .child(
            text_button("preset-export-png-btn", "Export 4K PNG")
                .icon(IconName::Download)
                .on_hover(hover_help(store, "look.export"))
                .on_click(act(store, |s, cx| {
                    s.emit_command(UiCommand::Export4kPng, cx);
                })),
        )
        .child(
            div()
                .grid()
                .grid_cols(1)
                .gap(px(6.0))
                .child(
                    text_button("preset-save-proj-btn", "Save project")
                        .icon(IconName::Save)
                        .w_full()
                        .on_hover(hover_help(store, "project.save"))
                        .on_click(act(store, |s, cx| {
                            s.emit_command(UiCommand::SaveProjectFile, cx);
                        })),
                )
                .child(
                    ConfirmButton::new("preset-load-proj-btn", ui.load.clone(), "Load project")
                        .quiet()
                        .confirm_label("Replace all? Click again")
                        .help_key("project.load")
                        .on_hover_help(on_hover_help.clone())
                        .on_confirm(move |_, cx| {
                            store_load.update(cx, |s, cx| {
                                s.emit_command(UiCommand::LoadProjectFile, cx);
                            });
                        }),
                ),
        )
        .child(
            ConfirmButton::new("preset-start-over-btn", ui.reset.clone(), "Start over")
                .confirm_label("Sure? Click again")
                .help_key("project.reset")
                .on_hover_help(on_hover_help)
                .on_confirm(move |_, cx| {
                    store_reset.update(cx, |s, cx| {
                        s.state.reset_params();
                        s.emit_command(UiCommand::TriggerToast("Reset to defaults".into()), cx);
                    });
                }),
        )
        .into_any_element()
}
