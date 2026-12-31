//! 4-step `HelpModal` (both declarative deferred overlay and `gpui_kit::component::dialog::Dialog`
//! helper) plus the centered blank-canvas [`EmptyStateCard`].

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::{
    App, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    RenderOnce, StatefulInteractiveElement as _, Styled as _, Window, deferred, div, px, relative,
};
use lumenlab_core::HELP_SHORTCUTS;

use crate::controls::{heading, icon_button};
use crate::theme::palette;

const TOUR_STEPS: &[(&str, &str, &str)] = &[
    (
        "1",
        "Pick a look",
        "Click a ready-made look on the right, or press Surprise me. In Source, choose a pattern, or add your own picture or video. Pattern files adds new patterns. You can also drop any of these on the window.",
    ),
    (
        "2",
        "Shape it",
        "Move the faders under the picture, or drag the handles on it. Mirror folds it, Bend turns it into a tunnel, and Finish adds glow and grain. Double-click a fader to reset it.",
    ),
    (
        "3",
        "Let the music move it",
        "In Music, choose Mic or Computer. Ink Channels, Filament, Ferrofluid, Liquid Light, Ice Dye, Under the Bark, Poi Flowers, Whip Dance and Gates hear the music by themselves. For anything else, press + Move under a fader. The Bass, Mids and Highs sliders set how hard each part pushes. Tap along with T to set the tempo.",
    ),
    (
        "4",
        "Keep it and show it",
        "Press S to save a look and R to record a video. For a projector, open Output, press Open output window, then Line up to fit the picture to your wall.",
    ),
];

type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Declarative deferred 4-step Help modal bound to `state.ui.help_open`.
#[derive(IntoElement)]
pub struct HelpModalOverlay {
    on_close: Option<CloseCallback>,
}

impl HelpModalOverlay {
    pub fn new() -> Self {
        Self { on_close: None }
    }

    pub fn on_close(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(cb));
        self
    }
}

impl Default for HelpModalOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for HelpModalOverlay {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let on_close_backdrop = self.on_close.clone();
        let on_close_btn = self.on_close.clone();
        let on_close_cta = self.on_close.clone();

        deferred(
            div()
                .id("lumen-help-modal-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .bg(palette::pill_backdrop())
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if let Some(cb) = &on_close_backdrop {
                        cb(window, cx);
                    }
                })
                .child(
                    div()
                        .id("lumen-help-modal-card")
                        .w(px(600.0))
                        .max_w(relative(0.94))
                        .max_h(relative(0.94))
                        .p(px(20.0))
                        .rounded(px(12.0))
                        .bg(palette::panel_bg())
                        .border_1()
                        .border_color(palette::border_strong())
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(17.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette::text_primary())
                                                .child("Welcome to Lumen Lab"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(palette::text_muted())
                                                .child("Live visuals that move with your music"),
                                        ),
                                )
                                .child(
                                    icon_button("lumen-help-close-x", IconName::X, "Close (Esc)")
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            if let Some(cb) = &on_close_btn {
                                                cb(window, cx);
                                            }
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("lumen-help-scroll")
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(render_help_body()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .pt(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(palette::text_subtle())
                                        .child("Press Esc or ? any time to toggle this guide."),
                                )
                                .child(
                                    Button::new("lumen-help-start-creating-btn")
                                        .label("Start creating")
                                        .primary()
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            if let Some(cb) = &on_close_cta {
                                                cb(window, cx);
                                            }
                                        }),
                                ),
                        ),
                ),
        )
        .with_priority(30)
    }
}

/// Opens the 4-step Help guide inside a native `gpui-kit` `Dialog` overlay via `WindowExt`.
pub fn open_help_dialog(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, _| {
        dialog
            .title("Welcome to Lumen Lab")
            .w(px(560.0))
            .child(render_help_body())
    });
}

fn render_help_body() -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(TOUR_STEPS.iter().map(|(num, title, desc)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(10.0))
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(palette::surface_elevated())
                        .border_1()
                        .border_color(palette::border_subtle())
                        .child(
                            div()
                                .size(px(20.0))
                                .flex_shrink_0()
                                .rounded(px(999.0))
                                .bg(palette::accent_tint())
                                .border_1()
                                .border_color(palette::accent())
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.0))
                                .text_color(palette::accent_bright())
                                .child(*num),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(palette::text_primary())
                                        .child(*title),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(palette::text_muted())
                                        .child(*desc),
                                ),
                        )
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .pt(px(4.0))
                .child(heading("Keyboard shortcuts"))
                .child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap(px(6.0))
                        .children(HELP_SHORTCUTS.iter().map(|&(key, action)| {
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px(px(6.0))
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .bg(palette::surface_elevated())
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(palette::text_muted())
                                        .child(action),
                                )
                                .child(Kbd::label(key))
                        })),
                ),
        )
}

/// Centered translucent empty-state prompt displayed when no generator, media,
/// renderable projection surface, blackout, or test pattern is active.
#[derive(IntoElement)]
pub struct EmptyStateCard {
    title: gpui_kit::SharedString,
    text: gpui_kit::SharedString,
}

impl EmptyStateCard {
    pub fn new() -> Self {
        Self {
            title: "Nothing to show yet".into(),
            text: "Pick a pattern, drop in a picture or video, or press Surprise Me.".into(),
        }
    }

    /// For a look whose pattern comes from a file that is not here, or is not checked yet.
    pub fn missing_pattern(name: &str, is_checking: bool) -> Self {
        if is_checking {
            return Self {
                title: format!("Checking {name}").into(),
                text: "The picture comes on as soon as the pattern is checked.".into(),
            };
        }
        Self {
            title: format!("This look needs the pattern {name}").into(),
            text: "Open Pattern files to add it or turn it on, or pick another look.".into(),
        }
    }
}

impl Default for EmptyStateCard {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for EmptyStateCard {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        deferred(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .max_w(px(300.0))
                        .px(px(22.0))
                        .py(px(16.0))
                        .rounded(px(12.0))
                        .bg(palette::pill_backdrop())
                        .border_1()
                        .border_color(palette::border_subtle())
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .text_color(palette::text_primary())
                                .text_center()
                                .child(self.title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(palette::text_muted())
                                .text_center()
                                .child(self.text),
                        ),
                ),
        )
        .with_priority(5)
    }
}
