//! Everything around the live picture ([`PanelsShell`]):
//! - The top bar with the show controls, which can not be closed
//! - Source and Music on the left, Looks and Output on the right, the faders in a row below
//! - The Panels menu, and a line of help for whatever the mouse is over
//!
//! The panels have fixed places. Closing one gives its room to the others and to the picture.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, FocusHandle,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    Window, anchored, deferred, div, prelude::FluentBuilder as _, px, relative,
};
use lumenlab_core::{
    AudioSource, BEND_CHOICES, CanvasShape, DRIFT_CHOICES, GeneratorType, HitPart, IDLE_HELP,
    MIDI_LEARN_HELP, MIDI_UNAVAILABLE_HELP, MIRROR_CHOICES, OpenPanels, PanelId, PanelLayout,
    REPEAT_CHOICES, TilingType, file_patterns,
};

use crate::actions::{
    CONTEXT_PANELS_MENU, PanelsMenuClose, PanelsMenuNext, PanelsMenuPick, PanelsMenuPrev,
};
use crate::commands::{AppStoreEntity, UiCommand};
use crate::controls::{
    act, heading, hover_help, icon_button, menu_item, panel_header, segmented, text_button,
    toggle_button,
};
use crate::look_pads::render_looks_buttons;
use crate::mcp_panel::{render_mcp_backdrop, render_mcp_button};
use crate::pattern_files_panel::render_pattern_files;
use crate::picture_handles::has_room_for_handles;
use crate::projection_panel::{OutputPanelUiState, render_output_section};
use crate::sections::{
    LooksUiState, SliderBank, render_bare_slider, render_open_mover, render_param_fader,
    render_param_row, render_section_presets,
};
use crate::tempo_bar::render_tempo;
use crate::theme::palette;
use crate::widgets::{AudioMeterBars, format_mm_ss};

/// Room at the sides inside a panel.
const PAD: f32 = 12.0;

/// Room between panels.
const GAP: f32 = 6.0;

/// Width of the columns beside the picture. Output needs more for its lists.
const SIDE_WIDTH: f32 = 240.0;
/// Looks and Output, so that a pad has room for its picture and its name.
const RIGHT_WIDTH: f32 = 320.0;

/// Height of the row below the picture: a header and the faders.
const CONSOLE_HEIGHT: f32 = 288.0;

/// Below this height the faders step aside while lining up or editing shapes.
const LOW_WINDOW: f32 = 800.0;

/// From this width on, the top bar has room for a note.
const ROOMY_WINDOW: f32 = 1100.0;

/// Height of the name and buttons at the top of a panel.
const HEADER_HEIGHT: f32 = 36.0;

/// Height of the top bar.
const TOP_BAR: f32 = 40.0;

/// Height of the row of choices above the faders. Panels without choices keep it free, so that all
/// faders are level.
const CHOICE_ROW: f32 = 28.0;

/// The longest name of a pattern that fits in half of the Source panel.
const HALF_NAME: usize = 14;

/// The panels and the state of their controls. It has no view of its own, as the picture is in
/// the middle of it: the window calls [`PanelsShell::frame`].
pub struct PanelsShell {
    store: Entity<AppStoreEntity>,
    sliders: SliderBank,
    looks_ui: Entity<LooksUiState>,
    output_ui: Entity<OutputPanelUiState>,
    source_scroll: ScrollHandle,
    music_scroll: ScrollHandle,
    looks_scroll: ScrollHandle,
    output_scroll: ScrollHandle,
    files_scroll: ScrollHandle,
    console_scroll: ScrollHandle,
    /// The panels that were on screen last, or `None` while they are hidden.
    was_open: Option<OpenPanels>,
    menu_focus: FocusHandle,
    was_menu_open: bool,
    /// The entry of the Panels menu that Enter picks.
    menu_at: usize,
    _subscriptions: Vec<Subscription>,
}

fn menu_len() -> usize {
    PanelLayout::ALL.len() + PanelId::all().count()
}

impl PanelsShell {
    pub fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        let sliders = SliderBank::new(&store, cx);
        let looks_ui = cx.new(LooksUiState::new);
        let output_ui = cx.new(|cx| OutputPanelUiState::new(&store, cx));
        let subscriptions = vec![
            cx.observe(&looks_ui, |_, _, cx| cx.notify()),
            cx.observe(&output_ui, |_, _, cx| cx.notify()),
            // Never inside `frame`, which only draws.
            cx.observe(&store, |this, store, cx| {
                let snapshot = store.read(cx);
                let ui = &snapshot.state.ui;
                let open = ui.controls_open.then(|| ui.open_panels.clone());
                let state = snapshot.state.clone();
                let open_mover = snapshot.open_mover.clone();
                if open != this.was_open {
                    // The fader being dragged may be gone.
                    this.sliders.cancel_all_drags(cx);
                    this.was_open = open;
                }
                this.sliders
                    .sync_from_state(&state, open_mover.as_deref(), cx);
                cx.notify();
            }),
        ];
        let ui = &store.read(cx).state.ui;
        let was_open = ui.controls_open.then(|| ui.open_panels.clone());

        Self {
            store,
            sliders,
            looks_ui,
            output_ui,
            source_scroll: ScrollHandle::new(),
            music_scroll: ScrollHandle::new(),
            looks_scroll: ScrollHandle::new(),
            output_scroll: ScrollHandle::new(),
            files_scroll: ScrollHandle::new(),
            console_scroll: ScrollHandle::new(),
            was_open,
            menu_focus: cx.focus_handle(),
            was_menu_open: false,
            menu_at: 0,
            _subscriptions: subscriptions,
        }
    }

    /// Puts the open panels around `picture`, or only the picture while they are hidden.
    pub fn frame(
        &mut self,
        picture: impl IntoElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let snapshot = self.store.read(cx);
        let ui = &snapshot.state.ui;
        let menu_open = snapshot.panels_menu && ui.controls_open;
        let mcp_open = snapshot.mcp_open;
        let projection = &snapshot.state.projection;
        let on_picture = projection.calibrating || projection.editing_surfaces;
        let open_mover = snapshot.open_mover.clone();
        let (shown, open, learning) = (
            ui.controls_open,
            ui.open_panels.clone(),
            ui.midi_learn_active,
        );
        if menu_open && !self.was_menu_open {
            self.menu_at = 0;
            let focus = self.menu_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        self.was_menu_open = menu_open;

        if !shown {
            return div().size_full().flex().child(picture).into_any_element();
        }
        let column = || {
            div()
                .h_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(GAP))
        };
        let has_left = open.has(PanelId::Source) || open.has(PanelId::Music);
        let has_output = open.has(PanelId::Output);
        let has_files = open.has(PanelId::PatternFiles);
        // In a low window the dots and their bar need the room of the faders.
        let is_low = window.viewport_size().height < px(LOW_WINDOW);
        let has_console =
            PanelId::CONSOLE.iter().any(|id| open.has(*id)) && !(is_low && on_picture);
        // Only while the strip is on screen, so that nothing unseen ever takes the clicks.
        let mover_open = has_console
            && open_mover.as_ref().is_some_and(|path| {
                let scene = self.store.read(cx).state.effective_authored_scene_state();
                (PanelId::CONSOLE.into_iter().filter(|id| open.has(*id)))
                    .flat_map(|id| id.params_for_scene(&scene))
                    .any(|(section, param)| *path == format!("{section}.{param}"))
            });

        div()
            .id("lumen-panels")
            .test_support()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .px(px(8.0))
            .bg(palette::desk())
            .child(self.render_top_bar(window, cx))
            .when(learning, |col| col.child(self.render_midi_banner(cx)))
            .children(self.render_authoring_banner(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .gap(px(GAP))
                    .when(has_left, |row| {
                        row.child(
                            column()
                                .w(px(SIDE_WIDTH))
                                .when(open.has(PanelId::Source), |col| {
                                    col.child(self.short(
                                        PanelId::Source,
                                        Some(self.render_files_button(cx)),
                                        &self.source_scroll,
                                        self.render_source(cx),
                                    ))
                                })
                                .when(open.has(PanelId::Music), |col| {
                                    col.child(self.short(
                                        PanelId::Music,
                                        Some(self.render_music_status(cx)),
                                        &self.music_scroll,
                                        self.render_music(cx),
                                    ))
                                }),
                        )
                    })
                    .child(div().flex_1().min_w_0().h_full().flex().child(picture))
                    .when(open.has(PanelId::Looks) || has_output || has_files, |row| {
                        row.child(
                            column()
                                .w(px(RIGHT_WIDTH))
                                // First, and never more than half, as the others take what is left.
                                .when(has_files, |col| {
                                    let body =
                                        render_pattern_files(&self.store, &self.looks_ui, cx);
                                    let panel = self.short(
                                        PanelId::PatternFiles,
                                        None,
                                        &self.files_scroll,
                                        body,
                                    );
                                    col.child(panel.flex_shrink_0().max_h(relative(0.5)))
                                })
                                .when(open.has(PanelId::Looks), |col| {
                                    let body =
                                        render_section_presets(&self.store, &self.looks_ui, cx);
                                    let buttons =
                                        render_looks_buttons(&self.store, &self.looks_ui, cx);
                                    col.child(self.scrolling(
                                        PanelId::Looks,
                                        Some(buttons),
                                        &self.looks_scroll,
                                        body,
                                    ))
                                })
                                .when(has_output, |col| {
                                    let body = render_output_section(
                                        &self.store,
                                        &self.output_ui,
                                        window,
                                        cx,
                                    );
                                    col.child(self.scrolling(
                                        PanelId::Output,
                                        None,
                                        &self.output_scroll,
                                        body,
                                    ))
                                }),
                        )
                    }),
            )
            .when(has_console, |col| col.child(self.render_console(&open, cx)))
            .child(self.render_help_line(cx))
            .when(mover_open, |root| root.child(self.render_mover_backdrop()))
            .when(mcp_open, |root| {
                root.child(render_mcp_backdrop(&self.store))
            })
            .when(menu_open, |root| root.child(self.render_menu(&open, cx)))
            .into_any_element()
    }

    /// A panel with its name and its close button. `extra` goes between them. `in_use` puts a dot
    /// by the name.
    fn panel(&self, id: PanelId, in_use: bool, extra: Option<AnyElement>) -> Div {
        let name = id.name();
        div()
            .flex()
            .flex_col()
            .rounded(px(6.0))
            .bg(palette::panel_bg())
            .child(
                panel_header(name, in_use).children(extra).child(
                    icon_button(
                        ElementId::Name(format!("close-{name}").into()),
                        IconName::X,
                        format!("Close {name}"),
                    )
                    .on_click(act(&self.store, move |s, _| s.set_panel(id, false))),
                ),
            )
    }

    /// A panel that shares its column, with a body that scrolls.
    fn scrolling(
        &self,
        id: PanelId,
        extra: Option<AnyElement>,
        scroll: &ScrollHandle,
        body: AnyElement,
    ) -> Div {
        self.panel(id, false, extra).flex_1().min_h_0().child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id(ElementId::Name(format!("body-{}", id.name()).into()))
                        .test_support()
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .px(px(PAD))
                        .pb(px(PAD))
                        .child(body),
                )
                .vertical_scrollbar(scroll),
        )
    }

    /// A panel as tall as its body. In a low window it gets smaller and scrolls, so that its close
    /// button stays in reach.
    fn short(
        &self,
        id: PanelId,
        extra: Option<AnyElement>,
        scroll: &ScrollHandle,
        body: Div,
    ) -> Div {
        self.panel(id, false, extra).min_h_0().child(
            div()
                .relative()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(ElementId::Name(format!("body-{}", id.name()).into()))
                        .test_support()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .px(px(PAD))
                        .pb(px(PAD))
                        .child(body),
                )
                .vertical_scrollbar(scroll),
        )
    }

    fn render_top_bar(&self, window: &Window, cx: &App) -> impl IntoElement {
        let store = &self.store;
        let snapshot = store.read(cx);
        let state = &snapshot.state;
        let learning = state.ui.midi_learn_active;
        let output = state.ui.open_panels.has(PanelId::Output);
        let handles = state.ui.show_handles;
        let midi_tooltip = match state.midi.inputs.len() {
            0 => "MIDI learn (no controller)".to_string(),
            1 => format!("MIDI learn ({})", state.midi.inputs[0].name),
            n => format!("MIDI learn ({n} controllers)"),
        };
        let closed = snapshot.closed_panel.map(|id| {
            let name = id.name();
            let note = if id.in_use(state) {
                format!("{name} closed. Still in use")
            } else {
                format!("{name} closed")
            };
            (id, note)
        });
        // A narrow window has no room for the note, so its button says it.
        let has_room = window.viewport_size().width >= px(ROOMY_WINDOW);

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            // A narrow window needs the room for the stage buttons.
            .gap(px(if has_room { 4.0 } else { 2.0 }))
            .h(px(TOP_BAR))
            .pl(px(4.0))
            .when(has_room, |bar| {
                bar.child(
                    div()
                        .pr(px(8.0))
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .whitespace_nowrap()
                        .text_color(palette::text_primary())
                        .child("Lumen Lab"),
                )
            })
            .child(
                toggle_button("top-output-btn", "Output", output)
                    .on_hover(hover_help(store, "ui.output"))
                    .on_click(act(store, move |s, _| {
                        s.set_panel(PanelId::Output, !output);
                    })),
            )
            .child(render_tempo(store, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .text_size(px(12.0))
                    .text_color(palette::text_muted())
                    .when_some(closed, |row, (id, note)| {
                        let label = if has_room {
                            "Bring it back".to_string()
                        } else {
                            format!("Reopen {}", id.name())
                        };
                        row.when(has_room, |row| {
                            row.child(div().min_w_0().truncate().child(note))
                        })
                        .child(
                            text_button("panel-bring-back", label)
                                .on_click(act(store, move |s, _| s.set_panel(id, true))),
                        )
                    }),
            )
            .child(
                icon_button("hdr-undo", IconName::Undo2, "Undo (Ctrl+Z)")
                    .disabled(!snapshot.can_undo())
                    .on_click(act(store, |s, cx| {
                        if s.undo() {
                            s.emit_command(UiCommand::TriggerToast("Undo".into()), cx);
                        }
                    })),
            )
            .child(
                icon_button("hdr-redo", IconName::Redo2, "Redo (Ctrl+Shift+Z)")
                    .disabled(!snapshot.can_redo())
                    .on_click(act(store, |s, cx| {
                        if s.redo() {
                            s.emit_command(UiCommand::TriggerToast("Redo".into()), cx);
                        }
                    })),
            )
            .child(
                icon_button(
                    "hdr-handles",
                    IconName::Move,
                    if handles {
                        "Hide handles on the picture"
                    } else {
                        "Show handles on the picture"
                    },
                )
                .toggled(handles)
                .when(handles, |b| b.primary())
                .disabled(!has_room_for_handles(state))
                .on_click(act(store, move |s, _| s.state.ui.show_handles = !handles)),
            )
            .child(render_mcp_button(store, cx))
            .child(
                icon_button("hdr-midi", IconName::KeyboardMusic, midi_tooltip)
                    .toggled(learning)
                    .when(learning, |b| b.primary())
                    .on_click(act(store, move |s, _| {
                        s.state.set_midi_learn(!learning);
                        // It would cover what the banner says.
                        s.tempo_open = false;
                    })),
            )
            .child(
                icon_button("hdr-help", IconName::CircleQuestionMark, "Help (?)").on_click(act(
                    store,
                    |s, _| {
                        s.state.ui.help_open = !s.state.ui.help_open;
                    },
                )),
            )
            .child(
                icon_button(
                    "hdr-hide",
                    IconName::Maximize2,
                    "Hide the panels (H or Tab)",
                )
                .on_click(act(store, |s, _| {
                    s.state.ui.controls_open = false;
                })),
            )
            .child(
                toggle_button("top-panels-btn", "Panels", snapshot.panels_menu)
                    .when(has_room, |b| b.icon(IconName::LayoutDashboard))
                    .on_hover(hover_help(store, "ui.panels"))
                    .on_click(act(store, |s, _| {
                        s.panels_menu = !s.panels_menu;
                        s.tempo_open = false;
                    })),
            )
            .child(self.render_transport(cx))
    }

    /// Freeze, Record and Blackout: bigger than the rest, always at the right end, and each says
    /// what is happening while it is on. Blackout stands apart, so that it is not hit by mistake.
    fn render_transport(&self, cx: &App) -> Div {
        let store = &self.store;
        let state = &store.read(cx).state;
        let frozen = state.ui.global_pause;
        let recording = state.recording.is_active;
        let dark = state.projection.blackout;
        let seconds = state.recording.progress.floor().max(0.0) as u32;
        let button = |id: &'static str, label: String, width: f32, on: bool| {
            text_button(id, label)
                .toggled(on)
                // Selected, so that hovering does not take the colour of a state away.
                .selected(on)
                .w(px(width))
                .h(px(32.0))
                .px_0()
        };
        let amber = |b: Button| {
            b.bg(palette::amber_accent())
                .border_color(palette::amber_accent())
                .text_color(palette::dark_ink())
        };
        let freeze_label = if frozen { "FROZEN" } else { "Freeze" };
        let record_label = if recording {
            format!("REC {}", format_mm_ss(seconds))
        } else {
            "Record".to_string()
        };
        let blackout_label = if dark { "BLACKOUT ON" } else { "Blackout" };
        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .gap(px(4.0))
            .pr(px(4.0))
            .child(
                button("top-freeze-btn", freeze_label.to_string(), 72.0, frozen)
                    .when(frozen, amber)
                    .on_hover(hover_help(store, "ui.freeze"))
                    .on_click(act(store, move |s, _| s.state.ui.global_pause = !frozen)),
            )
            .child(
                button("top-rec-btn", record_label, 78.0, recording)
                    .when(recording, |b| {
                        b.bg(palette::surface_elevated())
                            .border_2()
                            .border_color(palette::rose_accent())
                            .text_color(palette::rose_accent())
                    })
                    .on_hover(hover_help(store, "ui.record"))
                    .on_click(act(store, |s, cx| {
                        s.emit_command(UiCommand::ToggleRecord, cx);
                    })),
            )
            .child(
                button("top-blackout-btn", blackout_label.to_string(), 104.0, dark)
                    .ml(px(12.0))
                    .border_2()
                    .map(|b| {
                        if dark {
                            amber(b)
                        } else {
                            b.bg(palette::well())
                                .border_color(palette::amber_accent())
                                .text_color(palette::amber_text())
                        }
                    })
                    .on_hover(hover_help(store, "ui.blackout"))
                    .on_click(act(store, move |s, _| {
                        s.state.projection.blackout = !dark;
                    })),
            )
    }

    /// Opens the Pattern files panel. Beside the name, as the end of Source is often out of sight.
    fn render_files_button(&self, cx: &App) -> AnyElement {
        let id = PanelId::PatternFiles;
        let is_open = self.store.read(cx).state.ui.open_panels.has(id);
        toggle_button("source-files-btn", id.name(), is_open)
            .on_hover(hover_help(&self.store, "patternfiles.panel"))
            .on_click(act(&self.store, move |s, _| s.set_panel(id, !is_open)))
            .into_any_element()
    }

    /// Generator grid, `Surprise me`, and the media picker.
    fn render_source(&self, cx: &App) -> Div {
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

        // The patterns that hear the music come first.
        let generators = [
            (
                "gen-ink",
                "Ink Channels",
                "generator.ferroink",
                IconName::Droplet,
                GeneratorType::FerroInk,
            ),
            (
                "gen-fer",
                "Ferrofluid",
                "generator.ferrofluid",
                IconName::Magnet,
                GeneratorType::Ferrofluid,
            ),
            (
                "gen-lig",
                "Liquid Light",
                "generator.lightshow",
                IconName::Lightbulb,
                GeneratorType::LightShow,
            ),
            (
                "gen-fil",
                "Filament",
                "generator.filament",
                IconName::Spline,
                GeneratorType::Filament,
            ),
            (
                "gen-ice",
                "Ice Dye",
                "generator.icedye",
                IconName::Snowflake,
                GeneratorType::IceDye,
            ),
            (
                "gen-bark",
                "Under the Bark",
                "generator.bark",
                IconName::Sprout,
                GeneratorType::Bark,
            ),
            (
                "gen-poi",
                "Poi Flowers",
                "generator.poi",
                IconName::Flower2,
                GeneratorType::Poi,
            ),
            (
                "gen-whip",
                "Whip Dance",
                "generator.whip",
                IconName::Wind,
                GeneratorType::Whip,
            ),
            (
                "gen-gat",
                "Gates",
                "generator.gates",
                IconName::Frame,
                GeneratorType::Gates,
            ),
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

        let app_patterns = div()
            .grid()
            .grid_cols(2)
            .gap_x(px(6.0))
            .gap_y(px(4.0))
            .children(
                generators
                    .into_iter()
                    .map(|(id, label, help, icon, gen_type)| {
                        toggle_button(id, label, active_gen == gen_type)
                            .icon(icon)
                            // The longest name just fits.
                            .px(px(1.0))
                            .w_full()
                            .on_hover(hover_help(store, help))
                            .on_click(act(store, move |s, _| {
                                s.state.set_generator(|g| g.choose(gen_type));
                            }))
                    }),
            )
            .child(
                Button::new("source-surprise-btn")
                    .label("Surprise me")
                    .icon(IconName::Dices)
                    .outline()
                    .small()
                    // Its name just fits.
                    .px(px(4.0))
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
                        let active_id = (active.generator.generator_type == GeneratorType::None)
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
            });
        let files = file_patterns();
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            // First, as a window of the usual size does not show all of this panel.
            .when(!files.is_empty(), |col| {
                let mine = files.into_iter().map(|pattern| {
                    let gen_type = GeneratorType::File(pattern.id);
                    let id = ElementId::Name(format!("gen-file-{}", pattern.id).into());
                    toggle_button(id, pattern.name, active_gen == gen_type)
                        .px(px(1.0))
                        .w_full()
                        .when(pattern.name.chars().count() > HALF_NAME, |b| {
                            b.col_span_full()
                        })
                        .on_hover(hover_help(store, "generator.file"))
                        .on_click(act(store, move |s, _| {
                            s.state.set_generator(|g| g.choose(gen_type));
                        }))
                });
                col.child(heading("My patterns"))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap_x(px(6.0))
                            .gap_y(px(4.0))
                            .children(mine),
                    )
                    .child(div().h(px(1.0)).w_full().bg(palette::border_subtle()))
            })
            .child(app_patterns)
    }

    /// What it listens to and whether it hears something, beside the name of the panel.
    fn render_music_status(&self, cx: &App) -> AnyElement {
        let store = &self.store;
        let snapshot = store.read(cx);
        let audio = &snapshot.state.audio;
        let monitor = &snapshot.audio_monitor;
        let source_label = match (monitor.device.as_deref(), monitor.status) {
            (Some(device), _) => device.to_string(),
            (None, crate::AudioSignalStatus::NoDevice) => "No audio input".to_string(),
            (None, crate::AudioSignalStatus::Off) if !audio.enabled => "Off".to_string(),
            _ => match audio.source {
                AudioSource::Mic => "Mic".to_string(),
                AudioSource::System => "Computer".to_string(),
                AudioSource::File => audio
                    .file_name
                    .clone()
                    .unwrap_or_else(|| "Audio file".to_string()),
            },
        };

        let (status_word, status_color) = match monitor.status {
            crate::AudioSignalStatus::Off => ("", palette::text_subtle()),
            crate::AudioSignalStatus::Hearing => ("hearing", palette::text_primary()),
            crate::AudioSignalStatus::VeryQuiet => ("very quiet", palette::amber_text()),
            crate::AudioSignalStatus::Silent => ("silent", palette::text_subtle()),
            crate::AudioSignalStatus::NoDevice => ("no device", palette::rose_accent()),
            crate::AudioSignalStatus::Blocked => ("blocked", palette::rose_accent()),
            crate::AudioSignalStatus::BadFile => ("can't play file", palette::rose_accent()),
        };

        div()
            .id("music-status")
            .test_support()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .max_w(px(140.0))
            .gap(px(8.0))
            .text_size(px(11.0))
            .on_hover(hover_help(store, "audio.status"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(palette::text_subtle())
                    .child(source_label),
            )
            .when(!status_word.is_empty(), |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_color(status_color)
                        .child(status_word),
                )
            })
            .into_any_element()
    }

    fn render_music(&self, cx: &App) -> Div {
        let store = &self.store;
        let snapshot = store.read(cx);
        let state = &snapshot.state;
        let audio = &state.audio;
        let monitor = &snapshot.audio_monitor;
        let moved = state.effective_authored_scene_state().moved_by_music();

        let mut targets: [Option<SharedString>; 4] = [None, None, None, None];
        for (part, names) in moved {
            let idx = match part {
                HitPart::Kick => 0,
                HitPart::Bass => 1,
                HitPart::Mids => 2,
                HitPart::Highs => 3,
            };
            targets[idx] = Some(SharedString::from(names.join(", ")));
        }

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(segmented(
                store,
                "choice-audio-source",
                audio.enabled.then_some(audio.source),
                &[
                    ("as-off", "Off", "audio.enabled", None),
                    ("as-mic", "Mic", "audio.mic", Some(AudioSource::Mic)),
                    (
                        "as-system",
                        "Computer",
                        "audio.system",
                        Some(AudioSource::System),
                    ),
                ],
                |s, source| {
                    s.state.audio.enabled = source.is_some();
                    if let Some(source) = source {
                        s.state.audio.source = source;
                    }
                    if source.is_none() {
                        s.audio_monitor.status = crate::AudioSignalStatus::Off;
                        s.audio_monitor.device = None;
                    }
                },
            ))
            .child(
                div()
                    .id("music-moves")
                    .test_support()
                    .w_full()
                    .on_hover(hover_help(store, "audio.moves"))
                    .child(
                        AudioMeterBars::new(monitor.drive, monitor.raw, targets, audio.enabled)
                            // Bass has the kick too.
                            .faders(
                                [None, Some("bass"), Some("mid"), Some("high")].map(|param| {
                                    render_bare_slider(store, &self.sliders, "audio", param?, cx)
                                }),
                            ),
                    ),
            )
            .child(render_param_row(
                store,
                &self.sliders,
                "audio",
                "sensitivity",
                cx,
            ))
    }

    /// The row below the picture. It scrolls sideways when the window is too narrow for it.
    fn render_console(&self, open: &OpenPanels, cx: &App) -> impl IntoElement {
        let is_full = PanelId::CONSOLE.iter().all(|id| open.has(*id));
        let panels = PanelId::CONSOLE.into_iter().filter(|id| open.has(*id));
        div()
            .relative()
            .flex_shrink_0()
            .h(px(CONSOLE_HEIGHT))
            .child(
                div()
                    .id("panels-console")
                    .test_support()
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.console_scroll)
                    .flex()
                    .flex_row()
                    .gap(px(GAP))
                    .children(panels.map(|id| self.render_console_panel(id, cx)))
                    .when(!is_full, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_dashed()
                                .border_color(palette::border_strong())
                                .child(
                                    text_button("panels-add", "Add")
                                        .icon(IconName::Plus)
                                        .on_hover(hover_help(&self.store, "ui.panels"))
                                        .on_click(act(&self.store, |s, _| s.panels_menu = true)),
                                ),
                        )
                    }),
            )
            .horizontal_scrollbar(&self.console_scroll)
    }

    fn render_console_panel(&self, id: PanelId, cx: &App) -> impl IntoElement + use<> {
        let store = &self.store;
        let state = &store.read(cx).state;
        let scene = state.effective_authored_scene_state();
        let params: Vec<_> = id.params_for_scene(&scene).collect();
        let mirror = (scene.symmetry.enabled).then_some(scene.symmetry.symmetry_type);
        let drifts = scene.movers.drifts();
        let choices = match id {
            PanelId::Motion => Some(choices(store, drifts, &DRIFT_CHOICES, move |s, on| {
                if on != drifts {
                    s.state.toggle_drift();
                }
            })),
            PanelId::Mirror => Some(choices(store, mirror, &MIRROR_CHOICES, |s, next| {
                s.state.set_symmetry(|sym| {
                    sym.enabled = next.is_some();
                    sym.symmetry_type = next.unwrap_or(sym.symmetry_type);
                });
            })),
            PanelId::Bend => Some(choices(
                store,
                scene.warp.warp_type,
                &BEND_CHOICES,
                |s, next| s.state.set_warp(next),
            )),
            PanelId::Repeat => Some(choices(
                store,
                scene.tiling.tiling_type,
                &REPEAT_CHOICES,
                |s, next| {
                    s.state.set_tiling(|t| {
                        t.tiling_type = next;
                        // A single copy looks the same as none.
                        if next != TilingType::None && t.scale <= 1.0 {
                            t.scale = 2.0;
                        }
                    });
                },
            )),
            _ => None,
        };
        let is_flipped = scene.effects.invert >= 50.0;
        let is_round = state.canvas.shape == CanvasShape::Circle;
        let flag = match id {
            PanelId::Color => Some(
                toggle_button("color-invert-btn", "Flip", is_flipped)
                    .on_hover(hover_help(store, "effects.invert"))
                    .on_click(act(store, move |s, _| {
                        let invert = if is_flipped { 0.0 } else { 100.0 };
                        s.state.set_effects(|fx| fx.invert = invert);
                    })),
            ),
            PanelId::Finish => Some(
                toggle_button("fx-round-btn", "Round", is_round)
                    .on_hover(hover_help(store, "canvas.shape"))
                    .on_click(act(store, move |s, _| {
                        s.state.push_undo();
                        s.state.canvas.shape = if is_round {
                            CanvasShape::Rectangle
                        } else {
                            CanvasShape::Circle
                        };
                    })),
            ),
            _ => None,
        };
        let faders = params.len() as f32;
        // Room for the names of the choices side by side. Wider than this, and the last panel of a
        // full row is off screen in a window 1440 wide.
        let choice_width = match id {
            PanelId::Repeat => 138.0,
            PanelId::Mirror => 132.0,
            PanelId::Bend => 122.0,
            PanelId::Motion => 122.0,
            _ => 0.0,
        };
        // A name and a button next to it need more.
        let least_header = if flag.is_some() { 184.0 } else { 122.0 };
        // The row scrolls when a pattern has many faders, and long names still fit below them.
        let per_fader = if faders > 5.0 { 52.0 } else { 46.0 };
        let least = (faders * per_fader + 16.0)
            .max(least_header)
            .max(choice_width);
        let in_use = id.in_use(state);
        let name = id.name();
        let reset = icon_button(
            ElementId::Name(format!("reset-{name}").into()),
            IconName::RotateCcw,
            format!("Reset {name}"),
        )
        .on_click(act(store, move |s, _| id.reset(&mut s.state)));
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .children(flag)
            .child(reset);
        self.panel(id, in_use, Some(header.into_any_element()))
            .bg(palette::console_bg())
            .id(ElementId::Name(format!("panel-{}", id.name()).into()))
            .test_support()
            .relative()
            .h_full()
            .flex_grow(faders.max(0.6))
            .flex_shrink_0()
            .flex_basis(px(least))
            .min_w_0()
            .max_w(px((faders * 96.0).max(least)))
            .child(
                div()
                    .h(px(CHOICE_ROW))
                    .flex_shrink_0()
                    .px(px(4.0))
                    .children(choices),
            )
            .child(div().flex().flex_row().gap(px(GAP)).px(px(8.0)).children(
                params.into_iter().map(|(section, param)| {
                    // Pale while the choice next to it makes it do nothing.
                    let idle = PanelId::idle_reason(&scene, section, param).is_some();
                    let opacity = if idle { 0.35 } else { 1.0 };
                    let strip = render_open_mover(store, &self.sliders, section, param, cx);
                    let fader = render_param_fader(store, &self.sliders, section, param, cx);
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .child(div().opacity(opacity).child(fader))
                        .when_some(strip, |column, strip| column.child(anchor_strip(strip)))
                }),
            ))
    }

    /// Covers the window below the top bar while a strip is open, so that a click beside it only
    /// closes it. Freeze, Record and Blackout stay in reach.
    fn render_mover_backdrop(&self) -> impl IntoElement {
        deferred(
            div()
                .id("mover-backdrop")
                .test_support()
                .absolute()
                .top(px(TOP_BAR))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .on_click(act(&self.store, |s, _| s.open_mover = None)),
        )
        .with_priority(24)
    }

    /// One line, always in the same place, so that nothing moves away from the mouse.
    fn render_help_line(&self, cx: &App) -> impl IntoElement {
        let help = self.store.read(cx).active_help_entry();
        div()
            .id("panels-help-line")
            .test_support()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap(px(8.0))
            .h(px(24.0))
            .mb(px(4.0))
            .px(px(4.0))
            .text_size(px(12.0))
            .text_color(palette::text_muted())
            .when_some(help, |line, help| {
                line.child(
                    div()
                        .flex_shrink_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette::text_primary())
                        .child(help.name),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(help.map_or(IDLE_HELP, |help| help.tip)),
            )
    }

    fn step_menu(&mut self, by: isize, cx: &mut Context<Self>) {
        let len = menu_len() as isize;
        self.menu_at = (self.menu_at as isize + by).rem_euclid(len) as usize;
        cx.notify();
    }

    fn pick_in_menu(&mut self, cx: &mut Context<Self>) {
        let at = self.menu_at;
        self.store.update(cx, |s, cx| {
            if let Some(layout) = PanelLayout::ALL.get(at) {
                s.set_layout(*layout);
            } else if let Some(id) = PanelId::all().nth(at - PanelLayout::ALL.len()) {
                s.set_panel(id, !s.state.ui.open_panels.has(id));
            }
            cx.notify();
        });
    }

    fn render_menu(&self, open: &OpenPanels, cx: &mut Context<Self>) -> impl IntoElement {
        let store = &self.store;
        let state = &store.read(cx).state;
        let layouts = PanelLayout::ALL.len();
        // Where Enter picks. Not the browser kind of focus, as that would take the arrow keys away.
        let marked = |at: usize| {
            let is_marked = at == self.menu_at;
            div()
                .flex_1()
                .rounded(px(6.0))
                .border_1()
                .border_color(if is_marked {
                    palette::accent()
                } else {
                    gpui_kit::transparent_black()
                })
        };
        let entry = |at: usize, id: PanelId| {
            let name = id.name();
            let is_open = open.has(id);
            marked(layouts + at).child(
                Button::new(ElementId::Name(format!("menu-{name}").into()))
                    .ghost()
                    .small()
                    .w_full()
                    .toggled(is_open)
                    .on_click(act(store, move |s, _| s.set_panel(id, !is_open)))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(check_box(is_open))
                            .child(name)
                            .child(div().flex_1())
                            .when(!is_open && id.in_use(state), |row| {
                                row.child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(palette::text_muted())
                                        .child("In use"),
                                )
                            }),
                    ),
            )
        };
        let grid = || div().grid().grid_cols(2).gap_x(px(8.0)).gap_y(px(2.0));
        let sides = PanelId::SIDES.len();

        deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .id("panels-menu-backdrop")
                .on_click(act(store, |s, _| s.panels_menu = false))
                .child(
                    div()
                        .id("panels-menu")
                        .test_support()
                        .key_context(CONTEXT_PANELS_MENU)
                        .track_focus(&self.menu_focus)
                        .on_action(cx.listener(|this, _: &PanelsMenuNext, _, cx| {
                            this.step_menu(1, cx);
                        }))
                        .on_action(cx.listener(|this, _: &PanelsMenuPrev, _, cx| {
                            this.step_menu(-1, cx);
                        }))
                        .on_action(cx.listener(|this, _: &PanelsMenuPick, _, cx| {
                            this.pick_in_menu(cx);
                        }))
                        .on_action(cx.listener(|this, _: &PanelsMenuClose, _, cx| {
                            this.store.update(cx, |s, cx| {
                                s.panels_menu = false;
                                cx.notify();
                            });
                        }))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .absolute()
                        .top(px(44.0))
                        .right(px(8.0))
                        .w(px(420.0))
                        .p(px(12.0))
                        .rounded(px(6.0))
                        .bg(palette::surface_elevated())
                        .border_1()
                        .border_color(palette::border_strong())
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(heading("Layout"))
                        .child(
                            div().flex().flex_row().gap(px(4.0)).children(
                                PanelLayout::ALL
                                    .into_iter()
                                    .enumerate()
                                    .map(|(at, layout)| {
                                        let name = layout.name();
                                        marked(at).child(
                                            toggle_button(
                                                ElementId::Name(format!("layout-{name}").into()),
                                                name,
                                                open.is(layout),
                                            )
                                            .w_full()
                                            .px(px(4.0))
                                            .on_click(act(store, move |s, _| s.set_layout(layout))),
                                        )
                                    }),
                            ),
                        )
                        .child(div().pt(px(6.0)).child(heading("Around the picture")))
                        .child(grid().children(
                            (PanelId::SIDES.into_iter().enumerate()).map(|(at, id)| entry(at, id)),
                        ))
                        .child(div().pt(px(6.0)).child(heading("Below the picture")))
                        .child(
                            grid().children(
                                (PanelId::CONSOLE.into_iter().enumerate())
                                    .map(|(at, id)| entry(sides + at, id)),
                            ),
                        ),
                ),
        )
        .with_priority(28)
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
            banner(palette::accent())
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
                                .on_click(act(&self.store, |s, _| {
                                    s.finish_look_transition();
                                    s.state.stop_scene_edit(true);
                                })),
                        )
                        .child(
                            text_button("authoring-use-main-btn", "Use on main").on_click(act(
                                &self.store,
                                |s, _| {
                                    s.finish_look_transition();
                                    s.state.stop_scene_edit(false);
                                },
                            )),
                        ),
                ),
        )
    }
}

fn check_box(checked: bool) -> impl IntoElement {
    div()
        .size(px(14.0))
        .flex_shrink_0()
        .rounded(px(3.0))
        .border_1()
        .border_color(palette::text_muted())
        .when(checked, |b| b.bg(palette::accent()))
}

/// The strip of a fader's movement, above its panel and over the picture, as there is no room
/// under a fader. A bar at the top of the panel shows which fader it belongs to.
fn anchor_strip(strip: AnyElement) -> Div {
    let top = px(-(HEADER_HEIGHT + CHOICE_ROW));
    div()
        .absolute()
        .top(top)
        .left_0()
        .right_0()
        .h(px(3.0))
        .bg(palette::accent_bright())
        .child(
            div().absolute().top(px(-4.0)).left(relative(0.5)).child(
                deferred(
                    anchored()
                        .anchor(Anchor::BottomCenter)
                        .snap_to_window_with_margin(px(8.0))
                        .child(
                            div()
                                .occlude()
                                .w(px(300.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(palette::border_strong())
                                .bg(palette::surface_elevated())
                                .child(strip),
                        ),
                )
                .with_priority(26),
            ),
        )
}

/// A row of choices above the faders. Options are `(id, label, help key, value)`.
fn choices<T: Copy + PartialEq + 'static>(
    store: &Entity<AppStoreEntity>,
    current: T,
    options: &[(&'static str, &'static str, &'static str, T)],
    set: impl Fn(&mut AppStoreEntity, T) + Clone + 'static,
) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(1.0))
        .children(options.iter().map(|&(id, label, help, value)| {
            let set = set.clone();
            toggle_button(id, label, current == value)
                .compact()
                // Longer names get more of the row.
                .flex_auto()
                .min_w_0()
                .px_0()
                .text_size(px(11.0))
                .h(px(CHOICE_ROW - 4.0))
                .on_hover(hover_help(store, help))
                .on_click(act(store, move |s, _| set(s, value)))
        }))
}

/// A notice above the picture, with its buttons on the right.
fn banner(color: gpui_kit::Hsla) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .px(px(PAD))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(palette::surface_elevated())
        .border_1()
        .border_color(color)
        .text_size(px(12.0))
        .line_height(px(16.0))
        .text_color(palette::text_muted())
}
