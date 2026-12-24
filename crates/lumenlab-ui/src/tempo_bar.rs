//! The tempo in the top bar: Tap, the lights of the beat, and the panel under the number.

use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, deferred, div,
    prelude::FluentBuilder as _, px,
};
use lumenlab_core::{BEATS_PER_BAR, NUDGE_SECS, Tempo, TempoAction, get_midi_mapping_label};

use crate::commands::AppStoreEntity;
use crate::controls::{Store, act, field_label, heading, hover_help, text_button};
use crate::theme::palette;

pub(crate) fn render_tempo(store: &Store, cx: &App) -> impl IntoElement {
    let snapshot = store.read(cx);
    let tempo = &snapshot.state.tempo;
    let open = snapshot.tempo_open;
    let label = if tempo.is_set() {
        format!("{} BPM", tempo.label())
    } else {
        "Tempo".to_string()
    };
    div()
        .relative()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(4.0))
        .child(beat_button(store, "tempo-tap", "Tap", TempoAction::Tap, cx))
        .child(lights(store, snapshot.beat_light))
        .child(
            Button::new("tempo-panel-btn")
                .label(label)
                .small()
                .ghost()
                .on_hover(hover_help(store, "tempo.panel"))
                .on_click(act(store, |s, _| {
                    s.tempo_open = !s.tempo_open;
                    s.panels_menu = false;
                    s.mcp_open = false;
                })),
        )
        .when(open, |el| el.child(render_panel(store, cx)))
}

/// One light for each beat of the bar.
fn lights(store: &Store, on: Option<u8>) -> impl IntoElement {
    div()
        .id("tempo-lights")
        .test_support()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .px(px(4.0))
        .h(px(21.0))
        .on_hover(hover_help(store, "tempo.light"))
        .children((0..BEATS_PER_BAR).map(|beat| {
            let color = match (on == Some(beat), beat) {
                (false, _) => palette::border_strong(),
                (true, 0) => palette::amber_accent(),
                (true, _) => palette::text_primary(),
            };
            div().size(px(9.0)).rounded(px(999.0)).bg(color)
        }))
}

/// A button that works on the press, as letting go is too late for the beat. While MIDI Learn is
/// on, it waits for a pad instead.
fn beat_button(
    store: &Store,
    id: &'static str,
    label: &'static str,
    action: TempoAction,
    cx: &App,
) -> Button {
    let state = &store.read(cx).state;
    let target = action.midi_target();
    let learning = state.ui.midi_learn_active;
    let waiting = learning && state.ui.midi_learn_id.as_deref() == Some(target);
    let pad = get_midi_mapping_label(&state.midi.mappings, target);
    let label = match pad {
        _ if waiting => "Press".into(),
        Some(pad) if learning => SharedString::from(pad),
        _ => label.into(),
    };
    let press = move |s: &mut AppStoreEntity| {
        if s.state.ui.midi_learn_active {
            s.state.ui.midi_learn_id = Some(target.to_string());
        } else {
            s.change_tempo(|tempo, now| tempo.act(action, now));
        }
    };
    let on_press = store.clone();
    let on_key = store.clone();
    let on_clear = store.clone();
    text_button(id, label)
        .when(waiting, |b| b.primary())
        .on_hover(hover_help(store, target))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            on_press.update(cx, |s, cx| {
                press(s);
                cx.notify();
            });
        })
        .on_click(move |event, _, cx| {
            cx.stop_propagation();
            if event.is_keyboard() {
                on_key.update(cx, |s, cx| {
                    press(s);
                    cx.notify();
                });
            }
        })
        .when(learning, |b| {
            b.on_mouse_down(MouseButton::Right, move |_, _, cx| {
                cx.stop_propagation();
                on_clear.update(cx, |s, cx| {
                    s.state.clear_midi_mappings_for(target);
                    cx.notify();
                });
            })
        })
}

fn render_panel(store: &Store, cx: &App) -> impl IntoElement {
    let tempo = &store.read(cx).state.tempo;
    let is_set = tempo.is_set();
    let learning = store.read(cx).state.ui.midi_learn_active;
    let change = |id: &'static str,
                  label: &'static str,
                  help,
                  can: bool,
                  change: fn(&mut Tempo, Instant)| {
        text_button(id, label)
            .flex_1()
            .disabled(!can)
            .on_hover(hover_help(store, help))
            .on_click(act(store, move |s, _| s.change_tempo(change)))
    };
    let row = |name| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .h(px(28.0))
            .child(div().w(px(48.0)).flex_shrink_0().child(field_label(name)))
    };
    deferred(
        div()
            .id("tempo-panel")
            .test_support()
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(32.0))
            .left_0()
            .w(px(240.0))
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(palette::surface_elevated())
            .border_1()
            .border_color(palette::border_strong())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(heading("Tempo"))
            .child(field_label(
                "Tap along from beat one. About 16 taps keep it with the song for minutes.",
            ))
            .child(
                row("Bar").child(
                    beat_button(store, "tempo-one", "Beat one", TempoAction::BeatOne, cx)
                        .flex_1()
                        .disabled(!is_set && !learning),
                ),
            )
            .child(
                row("Nudge")
                    .child(change(
                        "tempo-earlier",
                        "Earlier",
                        "tempo.nudge",
                        is_set,
                        |tempo, _| tempo.nudge(-NUDGE_SECS),
                    ))
                    .child(change(
                        "tempo-later",
                        "Later",
                        "tempo.nudge",
                        is_set,
                        |tempo, _| tempo.nudge(NUDGE_SECS),
                    )),
            )
            .child(
                row("Tempo")
                    .child(change(
                        "tempo-halve",
                        "Halve",
                        "tempo.halve",
                        tempo.can_multiply(0.5),
                        |tempo, now| tempo.multiply(0.5, now),
                    ))
                    .child(change(
                        "tempo-double",
                        "Double",
                        "tempo.halve",
                        tempo.can_multiply(2.0),
                        |tempo, now| tempo.multiply(2.0, now),
                    )),
            ),
    )
    .with_priority(26)
}
