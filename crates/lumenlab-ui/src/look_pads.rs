//! The pads of the Looks panel: a picture and a name for every saved and ready-made look. A pad
//! works on the press and not on the release, so that it can be hit in time with the music.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, FocusHandle, FontWeight,
    Hsla, InteractiveElement as _, IntoElement, MouseButton, ObjectFit, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription,
    TestSupportExt as _, Window, div, img, prelude::FluentBuilder as _, px,
};
use lumenlab_core::{
    AppState, LookTransitionLength, SceneStateSnapshot, SnapshotRecord, UserPreset,
    builtin_presets, file_patterns, file_patterns_version, still_key,
};

use crate::controls::{Store, act, field_label, heading, hover_help, text_button, toggle_button};
use crate::sections::LooksUiState;
use crate::theme::{FONT_NARROW, palette};

/// Height of the picture on a pad. A pad is about 145 wide, so nearly the whole still shows.
const PICTURE_HEIGHT: f32 = 78.0;
/// Room for two lines of the name.
const NAME_HEIGHT: f32 = 34.0;

/// One look of the Looks panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The id of its pad.
    pub pad: String,
    pub name: String,
    pub state: SceneStateSnapshot,
    /// Which picture it has.
    pub still_key: u64,
    /// The id of a saved look, which can be renamed and deleted.
    pub saved: Option<String>,
    /// Whether it came with a pattern file.
    pub from_file: bool,
}

/// The looks of the panel, made anew only when one was changed.
#[derive(Default)]
pub(crate) struct LookList {
    of: Option<(Vec<SnapshotRecord>, Vec<UserPreset>, u64)>,
    looks: Rc<Vec<Look>>,
}

impl LookList {
    pub fn update(&mut self, state: &AppState) -> Rc<Vec<Look>> {
        let version = file_patterns_version();
        let is_same = (self.of.as_ref()).is_some_and(|(saved, presets, files)| {
            *saved == state.snapshots && *presets == state.user_presets && *files == version
        });
        if !is_same {
            self.of = Some((state.snapshots.clone(), state.user_presets.clone(), version));
            self.looks = Rc::new(all_looks(state));
        }
        Rc::clone(&self.looks)
    }
}

fn all_looks(state: &AppState) -> Vec<Look> {
    let look = |pad: String, name: &str, state: SceneStateSnapshot, saved: Option<String>| Look {
        pad,
        name: name.to_string(),
        still_key: still_key(&state),
        state,
        saved,
        from_file: false,
    };
    let saved = state.snapshots.iter().map(|s| {
        let pad = format!("look-pad-{}", s.id);
        look(pad, &s.name, s.to_scene_snapshot(), Some(s.id.clone()))
    });
    let ready_made = builtin_presets().into_iter().enumerate();
    let ready_made =
        ready_made.map(|(i, p)| look(format!("builtin-preset-{i}"), p.name, p.state, None));
    let presets = state.user_presets.iter();
    let presets = presets.map(|p| {
        let pad = format!("user-preset-{}", p.id);
        look(pad, &p.name, p.state.clone(), None)
    });
    let files = file_patterns().into_iter().flat_map(|pattern| {
        (pattern.looks.iter().enumerate()).map(|(i, l)| Look {
            from_file: true,
            ..look(
                format!("file-look-{}-{i}", pattern.id),
                l.name,
                l.state.clone(),
                None,
            )
        })
    });
    saved
        .chain(files)
        .chain(ready_made)
        .chain(presets)
        .collect()
}

/// The saved look that is being renamed.
pub(crate) struct Renaming {
    id: String,
    input: Entity<InputState>,
    /// What had the keyboard before, so that the shortcuts work again afterwards.
    focus_before: Option<FocusHandle>,
    _events: Subscription,
}

impl LooksUiState {
    fn start_rename(
        &mut self,
        store: &Store,
        id: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus_before = window.focused(cx);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_string()));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let store = store.clone();
        let events = cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let is_enter = !matches!(event, InputEvent::Blur);
                this.end_rename(&store, true, is_enter, window, cx);
            }
        });
        self.renaming = Some(Renaming {
            id: id.to_string(),
            input,
            focus_before,
            _events: events,
        });
        cx.notify();
    }

    /// `back` gives the keyboard back to what had it before.
    fn end_rename(
        &mut self,
        store: &Store,
        keep: bool,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        if keep {
            let name = renaming.input.read(cx).value();
            store.update(cx, |s, cx| {
                if s.state.rename_snapshot(&renaming.id, &name) {
                    cx.notify();
                }
            });
        }
        if back && let Some(focus) = renaming.focus_before {
            window.focus(&focus, cx);
        }
        cx.notify();
    }
}

/// Save and Edit, for the top of the panel, where they are always in reach.
pub(crate) fn render_looks_buttons(
    store: &Store,
    ui_state: &Entity<LooksUiState>,
    cx: &App,
) -> AnyElement {
    let editing = ui_state.read(cx).editing;
    let has_saved = !store.read(cx).state.snapshots.is_empty();
    let ui = ui_state.clone();
    div()
        .flex()
        .flex_row()
        .gap(px(4.0))
        .mr(px(2.0))
        .child(
            text_button("preset-save-look-btn", "Save look")
                .on_hover(hover_help(store, "look.save"))
                .on_click(act(store, |s, cx| {
                    let message = s.save_look();
                    s.emit_command(crate::UiCommand::TriggerToast(message), cx);
                })),
        )
        .child(
            toggle_button("looks-edit-btn", "Edit", editing && has_saved)
                .disabled(!has_saved)
                .on_hover(hover_help(store, "look.edit"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    ui.update(cx, |ui, cx| {
                        ui.editing = !editing;
                        cx.notify();
                    });
                }),
        )
        .into_any_element()
}

/// All pads: the saved looks first, then the ready-made ones.
pub(crate) fn render_look_pads(
    store: &Store,
    ui_state: &Entity<LooksUiState>,
    cx: &App,
) -> impl IntoElement + use<> {
    let snapshot = store.read(cx);
    let looks = snapshot.looks();
    let editing = ui_state.read(cx).editing;
    let grid = || div().grid().grid_cols(2).gap(px(6.0));
    let (mut saved, mut files, mut others) = (grid(), grid(), grid());
    for look in looks.iter() {
        let pad = pad(store, look, cx);
        match &look.saved {
            Some(id) => {
                saved = saved.child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(pad)
                        .when(editing, |col| {
                            col.child(edit_row(store, ui_state, id, &look.name, cx))
                        }),
                );
            }
            None if look.from_file => files = files.child(pad),
            None => others = others.child(pad),
        }
    }
    let has_saved = !snapshot.state.snapshots.is_empty();
    let has_files = looks.iter().any(|look| look.from_file);
    let transition_length = snapshot.state.ui.look_transition_length;
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(heading("Saved looks"))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(field_label("Transition"))
                .child(crate::controls::segmented(
                    store,
                    "looks-transition-length",
                    transition_length,
                    &[
                        (
                            "looks-transition-now",
                            "Now",
                            "look.transition",
                            LookTransitionLength::Instant,
                        ),
                        (
                            "looks-transition-4",
                            "4",
                            "look.transition",
                            LookTransitionLength::FourBeats,
                        ),
                        (
                            "looks-transition-8",
                            "8",
                            "look.transition",
                            LookTransitionLength::EightBeats,
                        ),
                        (
                            "looks-transition-16",
                            "16",
                            "look.transition",
                            LookTransitionLength::SixteenBeats,
                        ),
                    ],
                    |s, length| s.state.ui.look_transition_length = length,
                )),
        )
        .map(|col| {
            if has_saved {
                col.child(saved)
            } else {
                col.child(field_label("Press S any time to save a look here."))
            }
        })
        .when(has_files, |col| {
            col.child(div().pt(px(6.0)).child(heading("From my patterns")))
                .child(files)
        })
        .child(div().pt(px(6.0)).child(heading("Ready-made")))
        .child(others)
}

fn pad(store: &Store, look: &Look, cx: &App) -> AnyElement {
    let snapshot = store.read(cx);
    let showing = snapshot.is_showing_look(&look.state);
    let still = snapshot.stills.get(&look.still_key).cloned();
    let load = {
        let (store, look) = (store.clone(), look.state.clone());
        Rc::new(move |cx: &mut App| {
            store.update(cx, |s, cx| {
                if s.select_look(&look, Instant::now()) {
                    cx.notify();
                }
            });
        })
    };
    let on_key = Rc::clone(&load);
    let help = if look.saved.is_some() {
        "look.chip"
    } else {
        "preset.item"
    };
    // The one that shows has a bright bar and frame and says LIVE. It stays dark, so that it
    // does not light up the face of whoever plays in a dark room.
    let (edge, bar, back) = if showing {
        (
            palette::accent_bright(),
            palette::accent_bright(),
            palette::panel_bg(),
        )
    } else {
        (
            palette::surface_elevated(),
            palette::surface_elevated(),
            palette::surface_elevated(),
        )
    };
    div()
        .id(ElementId::Name(look.pad.clone().into()))
        .test_support()
        .role(Role::Button)
        .aria_label(look.name.clone())
        .aria_selected(showing)
        .tab_index(0)
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(5.0))
        .border_1()
        .border_color(edge)
        .bg(back)
        .cursor_pointer()
        .when(!showing, |pad| {
            pad.hover(|s| s.border_color(palette::border_strong()))
        })
        .focus_visible(|s| s.border_color(palette::text_subtle()))
        .active(|s| s.border_color(palette::accent_bright()))
        .on_hover(hover_help(store, help))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            // The keyboard stays where it is, for the shortcuts.
            window.prevent_default();
            cx.stop_propagation();
            load(cx);
        })
        .on_click(move |event, _, cx| {
            if event.is_keyboard() {
                on_key(cx);
            }
        })
        .child(div().h(px(3.0)).w_full().bg(bar))
        .child(
            div()
                .relative()
                .h(px(PICTURE_HEIGHT))
                .w_full()
                .bg(palette::well())
                .children(still.map(|still| img(still).size_full().object_fit(ObjectFit::Cover)))
                .when(showing, |picture| {
                    picture.child(badge("LIVE", palette::accent_bright()))
                }),
        )
        .child(
            div()
                .h(px(NAME_HEIGHT))
                .px(px(5.0))
                .flex()
                .items_center()
                .text_size(px(13.0))
                .line_height(px(15.0))
                .font_family(FONT_NARROW)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette::text_primary())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .line_clamp(2)
                        .child(look.name.clone()),
                ),
        )
        .into_any_element()
}

/// A word in the corner of the picture on a pad.
fn badge(label: &'static str, color: Hsla) -> Div {
    div()
        .absolute()
        .top(px(4.0))
        .right(px(4.0))
        .px(px(5.0))
        .rounded(px(3.0))
        .bg(color)
        .text_size(px(10.0))
        .font_weight(FontWeight::BOLD)
        .text_color(palette::dark_ink())
        .child(label)
}

/// Rename and Delete below a saved look, or the field for its new name.
fn edit_row(
    store: &Store,
    ui_state: &Entity<LooksUiState>,
    id: &str,
    name: &str,
    cx: &App,
) -> AnyElement {
    let ui = ui_state.read(cx);
    if let Some(renaming) = ui.renaming.as_ref().filter(|r| r.id == id) {
        let end = |keep: bool| {
            let (store, ui) = (store.clone(), ui_state.clone());
            move |window: &mut Window, cx: &mut App| {
                ui.update(cx, |ui, cx| {
                    ui.end_rename(&store, keep, true, window, cx);
                });
            }
        };
        let (cancel, done) = (end(false), end(true));
        return div()
            .id("look-name-row")
            .capture_action(move |_: &Escape, window, cx| {
                cx.stop_propagation();
                cancel(window, cx);
            })
            .on_mouse_down_out(move |_, window, cx| done(window, cx))
            .child(
                Input::new(&renaming.input)
                    .id("look-name-input")
                    .aria_label("Name of the look")
                    .small(),
            )
            .into_any_element();
    }
    let armed = ui.is_delete_armed(id, cx);
    let button_id = |kind: &str| ElementId::Name(format!("{kind}-{id}").into());
    div()
        .flex()
        .flex_row()
        .gap(px(4.0))
        .child({
            let (store, ui) = (store.clone(), ui_state.clone());
            let (id, name) = (id.to_string(), name.to_string());
            text_button(button_id("look-rename"), "Rename")
                .compact()
                .flex_1()
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    ui.update(cx, |ui, cx| ui.start_rename(&store, &id, &name, window, cx));
                })
        })
        .child({
            let (store_click, ui, id) = (store.clone(), ui_state.clone(), id.to_string());
            text_button(
                button_id("look-del"),
                if armed { "Sure?" } else { "Delete" },
            )
            .compact()
            .flex_1()
            .when(armed, |b| b.danger())
            .on_hover(hover_help(store, "look.delete"))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if ui.update(cx, |ui, cx| ui.confirms_delete(&id, cx)) {
                    store_click.update(cx, |s, cx| {
                        let looks = &s.state.snapshots;
                        if let Some(at) = looks.iter().position(|look| look.id == id) {
                            s.state.delete_snapshot(at);
                            cx.notify();
                        }
                    });
                }
            })
        })
        .into_any_element()
}
