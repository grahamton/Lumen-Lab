//! The Pattern files panel: adds patterns from files, and shows which ones are here and how they do.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _, px,
};

use crate::commands::UiCommand;
use crate::controls::{Store, act, field_label, hover_help, icon_button, text_button};
use crate::sections::LooksUiState;
use crate::theme::palette;

/// How a pattern file does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternFileState {
    Ready,
    /// It is being tried out, or waits for that.
    Checking,
    /// It was on when the app stopped, so it waits until somebody turns it on.
    Off,
    /// What is wrong with it.
    Failed(String),
}

/// One file in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternFileRow {
    /// The copy that the app keeps.
    pub path: PathBuf,
    pub name: String,
    pub author: String,
    pub state: PatternFileState,
    /// What to know about a pattern that works, such as that it is slow.
    pub note: Option<String>,
}

/// All that the panel shows. The app fills it in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatternFilesView {
    pub rows: Vec<PatternFileRow>,
    /// The patterns that are being tried out before they are added.
    pub adding: Option<String>,
    /// Why the last file was not added.
    pub problem: Option<String>,
}

fn small(text: impl Into<gpui_kit::SharedString>, color: gpui_kit::Hsla) -> Div {
    div()
        .text_size(px(12.0))
        .line_height(px(16.0))
        .text_color(color)
        .child(text.into())
}

pub(crate) fn render_pattern_files(
    store: &Store,
    ui_state: &Entity<LooksUiState>,
    cx: &App,
) -> Div {
    let view = &store.read(cx).pattern_files;
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            text_button("pattern-add-btn", "Add pattern")
                .icon(IconName::Plus)
                .w_full()
                .on_hover(hover_help(store, "patternfiles.add"))
                .on_click(act(store, |s, cx| {
                    s.emit_command(UiCommand::PickPatternFile, cx);
                })),
        )
        .child(field_label("Or drop a pattern file on the window."))
        .when_some(view.adding.as_ref(), |col, name| {
            col.child(
                small(format!("Checking {name}…"), palette::text_primary())
                    .id("pattern-adding")
                    .test_support(),
            )
        })
        .when_some(view.problem.as_ref(), |col, problem| {
            col.child(
                div()
                    .id("pattern-problem")
                    .test_support()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(4.0))
                    .pl(px(8.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(palette::amber_accent())
                    .child(
                        small(problem.clone(), palette::amber_text())
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        icon_button("pattern-problem-close", IconName::X, "Close")
                            .on_click(act(store, |s, cx| {
                                s.emit_command(UiCommand::ClosePatternProblem, cx)
                            })),
                    ),
            )
        })
        .when(!view.rows.is_empty(), |col| {
            col.children(
                (view.rows.iter().enumerate())
                    .map(|(at, row)| render_row(store, ui_state, at, row, cx)),
            )
        })
}

fn render_row(
    store: &Store,
    ui_state: &Entity<LooksUiState>,
    at: usize,
    row: &PatternFileRow,
    cx: &App,
) -> AnyElement {
    let id = |kind: &str| ElementId::Name(format!("pattern-{kind}-{at}").into());
    let command = |command: UiCommand| act(store, move |s, cx| s.emit_command(command.clone(), cx));
    let path = row.path.clone();
    // The whole path, so that the second click never means another file.
    let delete_id = row.path.to_string_lossy().into_owned();
    let armed = ui_state.read(cx).is_delete_armed(&delete_id, cx);
    let (ui, store_remove) = (ui_state.clone(), store.clone());
    let again = match row.state {
        PatternFileState::Off => Some("Turn on"),
        PatternFileState::Failed(_) => Some("Check again"),
        PatternFileState::Ready | PatternFileState::Checking => None,
    };
    let note = match &row.state {
        PatternFileState::Ready => row.note.clone(),
        PatternFileState::Checking => Some("Checking…".into()),
        PatternFileState::Off => Some("Off, as Lumen Lab stopped while it was on.".into()),
        PatternFileState::Failed(problem) => Some(format!("{problem}.")),
    };
    let note_color = if row.state == PatternFileState::Checking {
        palette::text_muted()
    } else {
        palette::amber_text()
    };
    let remove = if armed {
        Button::new(id("remove"))
            .label("Click again")
            .danger()
            .small()
    } else {
        icon_button(
            id("remove"),
            IconName::Trash,
            format!("Remove {}", row.name),
        )
    };
    div()
        .id(id("row"))
        .test_support()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .pl(px(8.0))
        .pr(px(4.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .bg(palette::surface_elevated())
        .on_hover(hover_help(store, "patternfiles.row"))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette::text_primary())
                                .child(row.name.clone()),
                        )
                        .when(!row.author.is_empty(), |col| {
                            let by = format!("by {}", row.author);
                            col.child(small(by, palette::text_muted()).truncate())
                        }),
                )
                .when_some(again, |buttons, label| {
                    let turn_on = UiCommand::TurnOnPatternFile(path.clone());
                    buttons.child(text_button(id("on"), label).on_click(command(turn_on)))
                })
                .child(
                    icon_button(
                        id("show"),
                        IconName::FolderOpen,
                        format!("Show the file of {}", row.name),
                    )
                    .on_click(command(UiCommand::ShowPatternFile(path.clone()))),
                )
                .child(remove.on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if ui.update(cx, |ui, cx| ui.confirms_delete(&delete_id, cx)) {
                        store_remove.update(cx, |s, cx| {
                            s.emit_command(UiCommand::RemovePatternFile(path.clone()), cx);
                        });
                    }
                })),
        )
        .when_some(note, |col, note| col.child(small(note, note_color)))
        .into_any_element()
}
