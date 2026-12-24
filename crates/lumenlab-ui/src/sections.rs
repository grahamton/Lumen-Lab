//! Look sections (`SectionGeometry`, `SectionColor`, `SectionEffects`,
//! `SectionMotion`, `SectionPresets`) and [`SliderBank`] managing all custom
//! [`LumenSliderState`] entities synced bidirectionally with [`AppStoreEntity`].

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonGroup;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, div, prelude::FluentBuilder as _, px,
};
use lumenlab_core::{
    ALL_CONTROLS, AppState, AudioSource, CanvasShape, GeneratorType, HitPart, MAX_SPIN, Mover,
    TilingType, WarpType, builtin_presets, format_control_value, get_control_spec, get_help,
    get_midi_mapping_label, loops,
};

use crate::commands::{AppStoreEntity, UiCommand};
use crate::controls::{
    act, field_label, heading, hover_help, icon_button, segmented, text_button, toggle_row,
};
use crate::theme::palette;
use crate::widgets::{
    AudioMeterBars, ConfirmButton, ConfirmButtonState, LumenParamRow, LumenSlider,
    LumenSliderEvent, LumenSliderState, ParamRowConfig, SliderMovement,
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
                .clamp(spec.min, spec.max) as f32;
            let default_val = AppState::default_numeric_param(spec.section, spec.param)
                .unwrap_or(spec.min)
                .clamp(spec.min, spec.max) as f32;

            let slider = cx.new(|_| {
                LumenSliderState::new(
                    spec.min as f32,
                    spec.max as f32,
                    spec.step as f32,
                    default_val,
                    initial,
                )
            });

            let store_sub = store.clone();
            let section = spec.section;
            let param = spec.param;
            let sub = cx.subscribe(
                &slider,
                move |_, _, event: &LumenSliderEvent, cx| match *event {
                    LumenSliderEvent::DragStart => {
                        store_sub.update(cx, |s, _| {
                            s.state.push_undo();
                        });
                    }
                    LumenSliderEvent::Change(v) | LumenSliderEvent::Release(v) => {
                        store_sub.update(cx, |s, cx| {
                            if s.state.set_numeric_param(section, param, v as f64, false) {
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

        let hit_amount = cx.new(|_| LumenSliderState::new(0.0, 100.0, 1.0, 40.0, 40.0));
        let limit = MAX_SPIN as f32;
        let spin_speed = cx.new(|_| LumenSliderState::new(-limit, limit, 1.0, 10.0, 10.0));
        for slider in [&hit_amount, &spin_speed] {
            let store = store.clone();
            subscriptions.push(
                cx.subscribe(slider, move |_, _, event: &LumenSliderEvent, cx| {
                    store.update(cx, |s, cx| match *event {
                        LumenSliderEvent::DragStart => s.state.push_undo(),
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
    /// (called from `ControlsShell`'s `cx.observe(&store)` — never inside `Render::render`).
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
            let target = raw.clamp(spec.min, spec.max) as f32;
            slider.update(cx, |s, cx| s.set_value(target, cx));
        }
    }

    /// Cancels any active slider drag (e.g. when the sidebar is hidden mid-drag).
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
    let formatted_value = format_control_value(section, param, value, spec.step);
    let midi_learn_active = state.ui.midi_learn_active;
    let is_learning = state.ui.midi_learn_id.as_deref() == Some(learn_id.as_str());
    let midi_mapping_label =
        get_midi_mapping_label(&state.midi.mappings, &learn_id).map(SharedString::from);

    let config = ParamRowConfig {
        id: ElementId::Name(format!("param-{learn_id}").into()),
        learn_id: SharedString::from(learn_id.clone()),
        label: get_help(&learn_id).map_or(spec.label, |h| h.name).into(),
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
        render_mover_strip(store, sliders, &learn_id, mover, music)
    });

    let store_reset = store.clone();
    let slider_reset = slider.clone();
    let label_reset = spec.label;

    let store_learn = store.clone();
    let learn_id_select = learn_id.clone();

    let store_clear = store.clone();
    let learn_id_clear = learn_id;

    let store_hover = store.clone();

    let row = LumenParamRow::new(slider, config)
        .movement(movement)
        .when_some(move_button, |row, button| row.accessory(button))
        .on_reset(move |_, cx| {
            if let Some(default_val) = AppState::default_numeric_param(section, param) {
                store_reset.update(cx, |s, cx| {
                    s.state.push_undo();
                    s.state
                        .set_numeric_param(section, param, default_val, false);
                    s.emit_command(UiCommand::TriggerToast(format!("Reset {label_reset}")), cx);
                });
                let clamped = default_val.clamp(spec.min, spec.max) as f32;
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

/// Chooses how the setting `path` moves, below its slider.
fn render_mover_strip(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    path: &str,
    mover: Option<Mover>,
    music: bool,
) -> AnyElement {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Off,
        Spin,
        Hit,
    }
    let kind = match mover {
        None => Kind::Off,
        Some(Mover::Spin { .. }) => Kind::Spin,
        Some(Mover::Hit { .. }) => Kind::Hit,
    };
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
    let path_kind = path.to_string();
    let path_part = path.to_string();
    div()
        .id("mover-strip")
        .test_support()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .mb(px(12.0))
        .p(px(8.0))
        .rounded(px(5.0))
        .bg(palette::surface_elevated())
        .child(segmented(
            store,
            "choice-mover",
            kind,
            &[
                ("mover-off", "Off", "mover.off", Kind::Off),
                ("mover-spin", "Spin", "mover.spin", Kind::Spin),
                ("mover-hit", "Hit", "mover.hit", Kind::Hit),
            ],
            move |s, next| {
                if next != kind {
                    let mover = match next {
                        Kind::Off => None,
                        Kind::Spin => Some(Mover::SPIN),
                        Kind::Hit => Some(Mover::HIT),
                    };
                    s.state.set_mover(&path_kind, mover);
                }
            },
        ))
        .map(|strip| match mover {
            None => strip,
            Some(Mover::Spin { speed }) => {
                strip.child(slider("Speed", speed, "mover.speed", &sliders.spin_speed))
            }
            Some(Mover::Hit { part, amount }) => strip
                .child(segmented(
                    store,
                    "choice-hit-part",
                    part,
                    &[
                        ("hit-kick", "Kick", "mover.part", HitPart::Kick),
                        ("hit-bass", "Bass", "mover.part", HitPart::Bass),
                        ("hit-mids", "Mids", "mover.part", HitPart::Mids),
                        ("hit-highs", "Highs", "mover.part", HitPart::Highs),
                    ],
                    move |s, part| {
                        s.state
                            .set_mover(&path_part, Some(Mover::Hit { part, amount }));
                    },
                ))
                .child(slider(
                    "How much",
                    amount,
                    "mover.amount",
                    &sliders.hit_amount,
                ))
                .when(!music, |strip| {
                    strip.child(
                        text_button("mover-listen", "Turn on React to music")
                            .on_hover(hover_help(store, "audio.enabled"))
                            .on_click(act(store, |s, _| s.state.audio.enabled = true)),
                    )
                }),
        })
        .into_any_element()
}

/// Column shared by every section body.
fn section_column() -> gpui_kit::Div {
    div().flex().flex_col().gap(px(4.0))
}

/// Label above a full-width control.
fn labelled(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .mb(px(10.0))
        .child(field_label(label))
        .child(control)
}

/// Renders the `Shape` tab (Complexity, Detail, Mirror, Slices, Zoom, Rotation, Wobble, Bend, Position, Repeat).
pub fn render_section_geometry(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    cx: &App,
) -> AnyElement {
    let scene = store.read(cx).state.effective_authored_scene_state();
    let row = |section, param| render_param_row(store, sliders, section, param, cx);

    section_column()
        // A picture or clip has neither.
        .when(
            scene.generator.generator_type != GeneratorType::None,
            |col| {
                col.child(row("generator", "param1"))
                    .child(row("generator", "param2"))
            },
        )
        .child(toggle_row(
            store,
            "geo-mirror-switch",
            "Mirror",
            "symmetry.enabled",
            scene.symmetry.enabled,
            |s, on| s.state.set_symmetry(|sym| sym.enabled = on),
        ))
        .when(scene.symmetry.enabled, |col| {
            col.child(row("symmetry", "slices"))
        })
        .child(row("transforms", "scale"))
        .child(row("transforms", "rotation"))
        .child(row("displacement", "amp"))
        // Wobble size does nothing until there is some wobble.
        .when(scene.displacement.amp > 0.0, |col| {
            col.child(row("displacement", "freq"))
        })
        .child(labelled(
            "Bend",
            segmented(
                store,
                "choice-warp",
                scene.warp.warp_type,
                &[
                    ("warp-none", "Off", "warp.none", WarpType::None),
                    ("warp-polar", "Tunnel", "warp.polar", WarpType::Polar),
                    ("warp-log", "Vortex", "warp.log-polar", WarpType::LogPolar),
                ],
                |s, next| s.state.set_warp(next),
            ),
        ))
        .child(row("transforms", "x"))
        .child(row("transforms", "y"))
        .child(labelled(
            "Repeat",
            segmented(
                store,
                "choice-tiling",
                scene.tiling.tiling_type,
                &[
                    ("tile-none", "Off", "tiling.type", TilingType::None),
                    ("tile-p1", "Grid", "tiling.type", TilingType::P1),
                    ("tile-p2", "Flip", "tiling.type", TilingType::P2),
                    ("tile-p4m", "Tile", "tiling.type", TilingType::P4m),
                ],
                |s, next| s.state.set_tiling(|t| t.tiling_type = next),
            ),
        ))
        .into_any_element()
}

/// Renders the `Color` tab (Color shift, Saturation, Brightness, Fewer colors, Flip colors).
pub fn render_section_color(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    cx: &App,
) -> AnyElement {
    let scene = store.read(cx).state.effective_authored_scene_state();
    let row = |param| render_param_row(store, sliders, "color", param, cx);

    section_column()
        .child(row("hue"))
        .child(row("sat"))
        .child(row("light"))
        .child(row("posterize"))
        .child(toggle_row(
            store,
            "color-invert-switch",
            "Flip colors",
            "effects.invert",
            scene.effects.invert >= 50.0,
            |s, on| {
                s.state
                    .set_effects(|fx| fx.invert = if on { 100.0 } else { 0.0 })
            },
        ))
        .into_any_element()
}

/// Renders the `Effects` tab (Glow, Color split, Film grain, Solarize, React to music + meters, Round frame).
pub fn render_section_effects(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    cx: &App,
) -> AnyElement {
    let state = &store.read(cx).state;
    let audio_enabled = state.audio.enabled;
    let audio_source = state.audio.source;
    let meters = state.audio.meters;
    let row = |section, param| render_param_row(store, sliders, section, param, cx);

    section_column()
        .child(row("effects", "bloom"))
        .child(row("effects", "chromaticAberration"))
        .child(row("effects", "noise"))
        .child(row("effects", "solarize"))
        .child(toggle_row(
            store,
            "fx-audio-switch",
            "React to music",
            "audio.enabled",
            audio_enabled,
            |s, on| s.state.audio.enabled = on,
        ))
        .when(audio_enabled, |col| {
            col.child(AudioMeterBars::new(
                meters.bass as f32,
                meters.mid as f32,
                meters.high as f32,
                true,
            ))
            .child(labelled(
                "Listen to",
                segmented(
                    store,
                    "choice-audio-source",
                    audio_source,
                    &[
                        ("as-mic", "Microphone", "audio.source", AudioSource::Mic),
                        (
                            "as-system",
                            "This computer",
                            "audio.source",
                            AudioSource::System,
                        ),
                    ],
                    |s, source| s.state.audio.source = source,
                ),
            ))
            .child(row("audio", "sensitivity"))
        })
        .child(toggle_row(
            store,
            "fx-round-frame-switch",
            "Round frame",
            "canvas.shape",
            state.canvas.shape == CanvasShape::Circle,
            |s, on| {
                s.state.canvas.shape = if on {
                    CanvasShape::Circle
                } else {
                    CanvasShape::Rectangle
                }
            },
        ))
        .into_any_element()
}

/// Renders the `Motion` tab (Animate, Animation speed, Pattern speed, Wander + Wander amount).
pub fn render_section_motion(
    store: &Entity<AppStoreEntity>,
    sliders: &SliderBank,
    cx: &App,
) -> AnyElement {
    let state = &store.read(cx).state;
    let flux_enabled = state.flux.enabled;

    section_column()
        .child(toggle_row(
            store,
            "motion-animate-switch",
            "Animate",
            "animation.enabled",
            !state.ui.global_pause,
            |s, on| s.state.ui.global_pause = !on,
        ))
        .child(render_param_row(store, sliders, "animation", "bpm", cx))
        .child(render_param_row(store, sliders, "generator", "param3", cx))
        .child(toggle_row(
            store,
            "motion-flux-switch",
            "Wander",
            "flux.enabled",
            flux_enabled,
            |s, on| s.state.flux.enabled = on,
        ))
        .when(flux_enabled, |col| {
            col.child(render_param_row(store, sliders, "flux", "amount", cx))
        })
        .into_any_element()
}

/// Renders the `Looks` tab (saved looks, ready-made looks, user presets, 4K PNG export,
/// save/load project, and 2-click `Start over`).
pub fn render_section_presets(
    store: &Entity<AppStoreEntity>,
    confirm_reset: &Entity<ConfirmButtonState>,
    cx: &App,
) -> AnyElement {
    let state = &store.read(cx).state;
    let snapshots = state.snapshots.clone();
    let user_presets = state.user_presets.clone();
    let store_reset = store.clone();
    let store_hover_reset = store.clone();

    let presets = builtin_presets()
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            (
                format!("builtin-preset-{i}"),
                SharedString::from(p.name),
                p.state,
            )
        })
        .chain(
            user_presets
                .into_iter()
                .map(|p| (format!("user-preset-{}", p.id), p.name.into(), p.state)),
        );

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(heading("Saved looks"))
        .when(snapshots.is_empty(), |col| {
            col.child(field_label("Press S any time to save a look here."))
        })
        .when(!snapshots.is_empty(), |col| {
            col.child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
                snapshots.into_iter().enumerate().map(|(idx, snap)| {
                    let snap_state = snap.to_scene_snapshot();
                    let id = |kind: &str| ElementId::Name(format!("{kind}-{}", snap.id).into());
                    ButtonGroup::new(id("look-group"))
                        .child(
                            text_button(id("look-chip"), format!("Look {}", idx + 1))
                                .on_hover(hover_help(store, "look.chip"))
                                .on_click(act(store, move |s, _| {
                                    s.state.load_snapshot(&snap_state, true);
                                })),
                        )
                        .child(
                            icon_button(id("look-del"), IconName::X, "Delete look")
                                .outline()
                                .on_click(act(store, move |s, _| {
                                    s.state.delete_snapshot(idx);
                                })),
                        )
                }),
            ))
        })
        .child(
            text_button("preset-save-look-btn", "Save this look")
                .icon(IconName::Bookmark)
                .on_hover(hover_help(store, "look.save"))
                .on_click(act(store, |s, cx| {
                    s.state.add_snapshot();
                    let count = s.state.snapshots.len();
                    s.emit_command(UiCommand::TriggerToast(format!("Look {count} saved")), cx);
                })),
        )
        .child(div().pt(px(6.0)).child(heading("Ready-made")))
        .child(
            div()
                .grid()
                .grid_cols(2)
                .gap(px(6.0))
                .children(presets.map(|(id, name, snap)| {
                    text_button(ElementId::Name(id.into()), name)
                        .w_full()
                        .on_hover(hover_help(store, "preset.item"))
                        .on_click(act(store, move |s, _| {
                            s.state.load_snapshot(&snap, true);
                        }))
                })),
        )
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
                .grid_cols(2)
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
                    text_button("preset-load-proj-btn", "Load project")
                        .icon(IconName::FolderOpen)
                        .w_full()
                        .on_hover(hover_help(store, "project.load"))
                        .on_click(act(store, |s, cx| {
                            s.emit_command(UiCommand::LoadProjectFile, cx);
                        })),
                ),
        )
        .child(
            ConfirmButton::new("preset-start-over-btn", confirm_reset.clone(), "Start over")
                .confirm_label("Sure? Click again")
                .help_key("project.reset")
                .on_hover_help(move |key, _, cx| {
                    store_hover_reset.update(cx, |s, cx| {
                        s.set_hover_help(key.map(|k| k.to_string()), cx);
                    });
                })
                .on_confirm(move |_, cx| {
                    store_reset.update(cx, |s, cx| {
                        s.state.reset_params();
                        s.emit_command(UiCommand::TriggerToast("Reset to defaults".into()), cx);
                    });
                }),
        )
        .into_any_element()
}
