//! The body of the Output panel:
//!
//! 1. **Projector**: display picker, output window, line-up, alignment grid mode/style and alignment reset.
//! 2. **Mapped shapes** (collapsible): the multi-surface list with diagnostics, the selected
//!    surface editor (warp/cut, source, look editing, opacity, blend, cut points), and the
//!    saved looks, alignments and media libraries.
//! 3. **AI app** (collapsible): the connection for an AI app on this computer.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, ElementId, Entity, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};
use lumenlab_core::{
    BlendMode, GeneratorType, PatternMode, PatternType, ProjectionSourceContext, ProjectionSurface,
    SurfaceEditMode, SurfacePulse, SurfaceSourceMode, builtin_presets,
    get_projection_surface_source_meta,
};

use crate::commands::{AppStoreEntity, DisplayInfo, UiCommand};
use crate::controls::{
    act, field_label, heading, hover_help, icon_button, menu_item, segmented, text_button,
    toggle_button, toggle_row,
};
use crate::theme::palette;
use crate::widgets::{LumenParamRow, LumenSliderEvent, LumenSliderState, ParamRowConfig};

/// Ephemeral UI state for the Output panel (owned & observed by [`crate::PanelsShell`]).
pub struct OutputPanelUiState {
    shapes_open: bool,
    assistant_open: bool,
    confirm_delete_surface: Option<String>,
    opacity: Entity<LumenSliderState>,
    _subscriptions: Vec<Subscription>,
}

impl OutputPanelUiState {
    pub fn new(store: &Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        let initial = selected_opacity(store.read(cx));
        let opacity = cx.new(|_| LumenSliderState::new(0.1, 1.0, 0.01, 1.0, initial));
        let store_set = store.clone();
        let subscriptions = vec![
            cx.subscribe(&opacity, move |_, _, event: &LumenSliderEvent, cx| {
                store_set.update(cx, |s, cx| {
                    let Some(id) = selected_surface(s).map(|surf| surf.id.clone()) else {
                        return;
                    };
                    match *event {
                        LumenSliderEvent::DragStart => s.state.push_shapes_undo(),
                        LumenSliderEvent::Change(v) | LumenSliderEvent::Release(v) => {
                            s.state
                                .update_projection_surface(&id, |sf| sf.opacity = v as f64);
                            cx.notify();
                        }
                    }
                });
            }),
            cx.observe(&opacity, |_, _, cx| cx.notify()),
            cx.observe(store, |this, store, cx| {
                let value = selected_opacity(store.read(cx));
                this.opacity.update(cx, |o, cx| o.set_value(value, cx));
            }),
        ];
        Self {
            shapes_open: false,
            assistant_open: false,
            confirm_delete_surface: None,
            opacity,
            _subscriptions: subscriptions,
        }
    }
}

/// The explicitly selected surface, or the first one.
fn selected_surface(store: &AppStoreEntity) -> Option<&ProjectionSurface> {
    let proj = &store.state.projection;
    match proj.selected_surface_id.as_deref() {
        Some(id) => proj.surfaces.iter().find(|s| s.id == id),
        None => proj.surfaces.first(),
    }
}

fn selected_opacity(store: &AppStoreEntity) -> f32 {
    selected_surface(store).map_or(1.0, |s| s.opacity as f32)
}

/// The chosen display, falling back to the first non-primary one.
fn selected_display(store: &AppStoreEntity) -> Option<&DisplayInfo> {
    let displays = &store.displays;
    store
        .state
        .projection
        .display_id
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .and_then(|id| displays.iter().find(|d| d.id == id))
        .or_else(|| displays.iter().find(|d| !d.is_primary))
        .or_else(|| displays.first())
}

fn display_label(display: &DisplayInfo) -> String {
    // `label` already carries the resolution.
    if display.is_primary {
        format!("{} · main", display.label)
    } else {
        display.label.clone()
    }
}

/// The title of a part of the panel that opens and closes with a click.
fn fold(
    store: &Entity<AppStoreEntity>,
    ui_state: &Entity<OutputPanelUiState>,
    id: &'static str,
    title: String,
    help: &'static str,
    is_open: bool,
    toggle: fn(&mut OutputPanelUiState),
) -> impl IntoElement {
    let ui_state = ui_state.clone();
    div()
        .pt(px(10.0))
        .border_t_1()
        .border_color(palette::border_subtle())
        .child(
            div()
                .id(id)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(28.0))
                .cursor_pointer()
                .on_hover(hover_help(store, help))
                .on_click(move |_, _, cx| {
                    ui_state.update(cx, |ui, cx| {
                        toggle(ui);
                        cx.notify();
                    });
                })
                .child(heading(title))
                .child(
                    Icon::new(if is_open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .small()
                    .text_color(palette::text_muted()),
                ),
        )
}

/// Renders the complete body of the Output panel.
pub fn render_output_section(
    store: &Entity<AppStoreEntity>,
    ui_state: &Entity<OutputPanelUiState>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ui = ui_state.read(cx);
    let (shapes_open, assistant_open) = (ui.shapes_open, ui.assistant_open);
    let surface_count = store.read(cx).state.projection.surfaces.len();

    column()
        .child(render_projector(store, cx))
        .child(fold(
            store,
            ui_state,
            "output-advanced-toggle",
            format!("Mapped shapes ({surface_count})"),
            "output.advanced",
            shapes_open,
            |ui| ui.shapes_open = !ui.shapes_open,
        ))
        .when(shapes_open, |col| {
            col.child(render_shapes(store, ui_state, cx))
                .children(render_surface_editor(store, ui_state, cx))
                .child(render_libraries(store, cx))
        })
        .child(fold(
            store,
            ui_state,
            "output-assistant-toggle",
            "AI app".into(),
            "output.assistant",
            assistant_open,
            |ui| ui.assistant_open = !ui.assistant_open,
        ))
        .when(assistant_open, |col| col.child(render_assistant(store, cx)))
        .into_any_element()
}

fn render_projector(store: &Entity<AppStoreEntity>, cx: &App) -> impl IntoElement {
    let snapshot = store.read(cx);
    let proj = &snapshot.state.projection;
    let output_open = proj.output_window_open;
    let display = selected_display(snapshot);
    let display_id = display.map(|d| d.id);
    let display_text = display.map_or_else(|| "No display found".to_string(), display_label);
    let store_menu = store.clone();

    let grid_mode = "output.grid-mode";
    let grid_style = "output.grid-style";

    column()
        .child(labelled(
            "Projector display",
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div().flex_1().min_w_0().child(
                        text_button("output-display-picker", display_text)
                            .icon(IconName::Monitor)
                            .dropdown_caret(true)
                            .w_full()
                            .on_hover(hover_help(store, "output.display"))
                            .dropdown_menu(move |menu, _, cx| {
                                store_menu.read(cx).displays.iter().fold(menu, |menu, d| {
                                    let id = d.id;
                                    menu.item(menu_item(
                                        &store_menu,
                                        display_label(d),
                                        display_id == Some(id),
                                        move |s, cx| {
                                            s.state.projection.display_id = Some(id.to_string());
                                            if s.state.projection.output_window_open {
                                                // Opening it again moves it.
                                                s.emit_command(
                                                    UiCommand::OpenProjectionWindow(Some(id)),
                                                    cx,
                                                );
                                            }
                                        },
                                    ))
                                })
                            }),
                    ),
                )
                .child(
                    icon_button(
                        "output-refresh-displays",
                        IconName::RefreshCw,
                        "Look for displays again",
                    )
                    .on_click(act(store, |s, cx| {
                        s.emit_command(UiCommand::RefreshDisplays, cx);
                    })),
                ),
        ))
        .child(
            Button::new("output-window-toggle-btn")
                .label(if output_open {
                    "Close output window"
                } else {
                    "Open output window"
                })
                .icon(IconName::MonitorPlay)
                .small()
                .primary()
                .when(output_open, |b| b.outline())
                .on_hover(hover_help(store, "output.window"))
                .on_click(act(store, move |s, cx| {
                    let cmd = if s.state.projection.output_window_open {
                        UiCommand::CloseProjectionWindow
                    } else {
                        UiCommand::OpenProjectionWindow(display_id)
                    };
                    s.emit_command(cmd, cx);
                })),
        )
        .child(render_scan(store, cx))
        .child(
            toggle_button(
                "output-line-up-btn",
                if proj.calibrating {
                    "Finish"
                } else {
                    "Line up"
                },
                proj.calibrating,
            )
            .icon(IconName::Crosshair)
            .on_hover(hover_help(store, "output.line-up"))
            .on_click(act(store, |s, _| {
                let next = !s.state.projection.calibrating;
                s.state.set_projection_calibrating(next);
                if next {
                    s.state.projection.editing_surfaces = false;
                }
            })),
        )
        .child(labelled(
            "Alignment grid",
            segmented(
                store,
                "choice-grid-mode",
                proj.pattern_mode,
                &[
                    ("grid-off", "Off", grid_mode, PatternMode::Off),
                    ("grid-over", "Overlay", grid_mode, PatternMode::Overlay),
                    ("grid-rep", "Replace", grid_mode, PatternMode::Replace),
                ],
                |s, mode| s.state.projection.pattern_mode = mode,
            ),
        ))
        .when(proj.pattern_mode != PatternMode::Off, |col| {
            col.child(labelled(
                "Grid style",
                segmented(
                    store,
                    "choice-grid-style",
                    proj.pattern_type,
                    &[
                        ("style-grid", "Grid", grid_style, PatternType::Grid),
                        (
                            "style-cross",
                            "Crosshair",
                            grid_style,
                            PatternType::Crosshair,
                        ),
                        ("style-check", "Checker", grid_style, PatternType::Checker),
                    ],
                    |s, style| s.state.projection.pattern_type = style,
                ),
            ))
        })
        .child(
            text_button("output-reset-align-btn", "Reset alignment")
                .icon(IconName::RotateCcw)
                .on_hover(hover_help(store, "output.reset-alignment"))
                .on_click(act(store, |s, cx| {
                    s.state.edit_shapes(|state| state.reset_projection());
                    s.emit_command(
                        UiCommand::TriggerToast("Projection alignment reset".into()),
                        cx,
                    );
                })),
        )
}

/// Where AI apps on this computer connect.
pub const ASSISTANT_PORT: u16 = 47810;

/// Switches for the connection to an AI app.
fn render_assistant(store: &Entity<AppStoreEntity>, cx: &App) -> impl IntoElement {
    let snapshot = store.read(cx);
    let enabled = snapshot.state.ui.assistant_enabled;
    let share_pictures = snapshot.share_pictures;
    let share_look = snapshot.share_look;
    let address = format!("http://127.0.0.1:{ASSISTANT_PORT}/mcp");
    let command = format!("claude mcp add --transport http --scope user lumenlab {address}");
    column()
        .child(toggle_row(
            store,
            "output-assistant",
            "Let an AI app help",
            "output.assistant",
            enabled,
            |s, on| {
                s.state.ui.assistant_enabled = on;
                s.share_pictures = false;
                s.share_look = false;
            },
        ))
        .when(enabled, |col| {
            col.child(toggle_row(
                store,
                "output-assistant-look",
                "Let it see the picture",
                "output.assistant-look",
                share_look,
                |s, on| s.share_look = on,
            ))
            .child(toggle_row(
                store,
                "output-assistant-see",
                "Let it see the room",
                "output.assistant-see",
                share_pictures,
                |s, on| s.share_pictures = on,
            ))
            .child(field_label(address))
            .child(
                text_button("output-assistant-copy", "Copy command for Claude Code")
                    .icon(IconName::Copy)
                    .on_hover(hover_help(store, "output.assistant-copy"))
                    .on_click(act(store, move |s, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                        s.emit_command(UiCommand::TriggerToast("Command copied".into()), cx);
                    })),
            )
        })
}

/// Camera scan button, its progress, and the switch for the scanned picture.
fn render_scan(store: &Entity<AppStoreEntity>, cx: &App) -> impl IntoElement {
    let scan = &store.read(cx).scan;
    let output_open = store.read(cx).state.projection.output_window_open;
    let running = scan.running.clone();
    let is_running = running.is_some();
    let label = if is_running {
        "Cancel scan"
    } else if scan.ready {
        "Scan again"
    } else {
        "Scan scene with camera"
    };
    column()
        .child(
            text_button("output-scan-btn", label)
                .icon(if is_running {
                    IconName::X
                } else {
                    IconName::ScanLine
                })
                .on_hover(hover_help(store, "output.scan"))
                .on_click(act(store, move |s, cx| {
                    s.emit_command(
                        if is_running {
                            UiCommand::CancelSceneScan
                        } else {
                            UiCommand::StartSceneScan
                        },
                        cx,
                    );
                })),
        )
        .children(running.map(field_label))
        .when(scan.ready && !is_running, |col| {
            col.child(toggle_row(
                store,
                "output-scan-show",
                "Show scan behind shapes",
                "output.scan-show",
                scan.show,
                |s, on| s.scan.show = on,
            ))
            .child(
                text_button("output-scan-save", "Save scan pictures")
                    .on_hover(hover_help(store, "output.scan-save"))
                    .on_click(act(store, |s, cx| {
                        s.emit_command(UiCommand::SaveSceneScan, cx);
                    })),
            )
        })
        .when(!scan.ready && !is_running, |col| {
            col.child(
                text_button("output-scan-load", "Load saved scan")
                    .on_hover(hover_help(store, "output.scan-load"))
                    .on_click(act(store, |s, cx| {
                        s.emit_command(UiCommand::LoadSceneScan, cx);
                    })),
            )
        })
        .when(scan.ready && scan.depth && !is_running, |col| {
            // Each only where it can be seen: behind the shapes, and in the output window.
            col.when(scan.show, |col| {
                col.child(toggle_row(
                    store,
                    "output-scan-depth",
                    "Show as depth",
                    "output.scan-depth",
                    scan.show_depth,
                    |s, on| s.scan.show_depth = on,
                ))
            })
            .when(output_open, |col| {
                col.child(toggle_row(
                    store,
                    "output-scan-sweep",
                    "Sweep through depth",
                    "output.scan-sweep",
                    scan.sweep,
                    |s, on| s.scan.sweep = on,
                ))
            })
        })
}

/// Diagnostics, bulk actions and the surface list.
fn render_shapes(
    store: &Entity<AppStoreEntity>,
    ui_state: &Entity<OutputPanelUiState>,
    cx: &App,
) -> impl IntoElement {
    let snapshot = store.read(cx);
    let state = &snapshot.state;
    let surfaces = &state.projection.surfaces;
    let selected_id = selected_surface(snapshot).map(|s| s.id.clone());
    let confirm_delete = ui_state.read(cx).confirm_delete_surface.clone();

    let source_ctx = ProjectionSourceContext {
        live_state: Some(state.live_scene_snapshot()),
        media_library: &state.media_library,
        scenes: &state.scenes,
        user_presets: &state.user_presets,
        builtin_presets: builtin_presets(),
        active_scene_id: state.active_authored_scene_id(),
        active_scene_draft_state: state.active_authored_scene_draft_state(),
    };
    let metas: Vec<_> = surfaces
        .iter()
        .map(|surf| get_projection_surface_source_meta(surf, &source_ctx))
        .collect();

    let (mut live, mut own, mut missing) = (0usize, 0usize, 0usize);
    for (_, meta) in surfaces.iter().zip(&metas).filter(|(s, _)| s.visible) {
        if !meta.is_valid {
            missing += 1;
        } else if meta.is_live {
            live += 1;
        } else {
            own += 1;
        }
    }

    column()
        .when(!surfaces.is_empty(), |col| {
            col.child(
                div()
                    .id("output-shape-summary")
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .on_hover(hover_help(store, "output.shape-summary"))
                    .child(badge(format!("{live} on main"), palette::accent()))
                    .child(badge(
                        format!("{own} on their own"),
                        palette::emerald_accent(),
                    ))
                    .when(missing > 0, |row| {
                        row.child(badge(format!("{missing} missing"), palette::rose_accent()))
                    }),
            )
        })
        .child(
            pair()
                .child(
                    text_button("out-add-shape-btn", "Add shape")
                        .icon(IconName::Plus)
                        .w_full()
                        .on_hover(hover_help(store, "output.new-shape"))
                        .on_click(act(store, |s, _| {
                            s.state
                                .edit_shapes(|state| state.add_projection_surface(None));
                        })),
                )
                .child(
                    text_button("out-add-mask-btn", "New mask")
                        .icon(IconName::Plus)
                        .w_full()
                        .on_hover(hover_help(store, "output.new-mask"))
                        .on_click(act(store, |s, _| {
                            s.add_mask_shape(None);
                        })),
                ),
        )
        .when(!surfaces.is_empty(), |col| {
            col.child(
                text_button("out-all-live-btn", "All on main")
                    .on_hover(hover_help(store, "output.all-main"))
                    .on_click(act(store, |s, _| {
                        s.state
                            .edit_shapes(|state| state.set_projection_surfaces_live());
                    })),
            )
        })
        .children(surfaces.iter().zip(metas).map(|(surf, meta)| {
            let selected = selected_id.as_deref() == Some(surf.id.as_str());
            let armed = confirm_delete.as_deref() == Some(surf.id.as_str());
            let id = |kind: &str| ElementId::Name(format!("{kind}-{}", surf.id).into());
            let sid = surf.id.clone();
            let (sid_vis, sid_dup, sid_del) = (sid.clone(), sid.clone(), sid.clone());
            let store_del = store.clone();
            let ui_del = ui_state.clone();

            list_row()
                .id(id("surf-row"))
                .border_1()
                .cursor_pointer()
                .map(|el| {
                    if selected {
                        el.bg(palette::accent_tint())
                            .border_color(palette::accent())
                    } else {
                        el.border_color(palette::border_subtle())
                            .hover(|h| h.border_color(palette::border_strong()))
                    }
                })
                .on_hover(hover_help(store, "output.shape-row"))
                .on_click(act(store, move |s, _| {
                    s.state.projection.selected_surface_id = Some(sid.clone());
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(row_name(
                            surf.name.clone(),
                            if surf.visible {
                                palette::text_primary()
                            } else {
                                palette::text_subtle()
                            },
                        ))
                        .child(row_name(
                            if meta.is_live {
                                "Main visual".to_string()
                            } else {
                                meta.label.clone()
                            },
                            if !meta.is_valid {
                                palette::rose_accent()
                            } else if meta.is_live {
                                palette::accent()
                            } else {
                                palette::emerald_accent()
                            },
                        )),
                )
                .child(
                    if surf.visible {
                        icon_button(id("surf-vis"), IconName::Eye, "Hide shape")
                    } else {
                        icon_button(id("surf-vis"), IconName::EyeOff, "Show shape")
                    }
                    .on_click(act(store, move |s, _| {
                        edit_surface(s, &sid_vis, |sf| sf.visible = !sf.visible);
                    })),
                )
                .child(
                    icon_button(id("surf-dup"), IconName::Copy, "Copy shape").on_click(act(
                        store,
                        move |s, _| {
                            s.state
                                .edit_shapes(|state| state.duplicate_projection_surface(&sid_dup));
                        },
                    )),
                )
                .child(
                    if armed {
                        icon_button(id("surf-del"), IconName::Trash, "Click again to delete")
                            .danger()
                    } else {
                        icon_button(id("surf-del"), IconName::Trash, "Delete shape")
                    }
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        ui_del.update(cx, |u, cx| {
                            u.confirm_delete_surface = (!armed).then(|| sid_del.clone());
                            cx.notify();
                        });
                        if armed {
                            store_del.update(cx, |s, cx| {
                                s.state
                                    .edit_shapes(|state| state.remove_projection_surface(&sid_del));
                                cx.notify();
                            });
                        }
                    }),
                )
        }))
}

/// Points surface `sid` at a new source.
fn assign(s: &mut AppStoreEntity, sid: &str, mode: SurfaceSourceMode, source_id: &str) {
    s.state.edit_shapes(|state| {
        state.assign_projection_surface_source(Some(sid), mode, source_id, None)
    });
}

/// Changes surface `sid` as one step of undo.
fn edit_surface(s: &mut AppStoreEntity, sid: &str, update: impl FnOnce(&mut ProjectionSurface)) {
    s.state
        .edit_shapes(|state| state.update_projection_surface(sid, update));
}

/// Dropdown choosing what surface `sid` shows.
fn source_picker(store: &Entity<AppStoreEntity>, sid: &str, label: String) -> impl IntoElement {
    let store_menu = store.clone();
    let sid = sid.to_string();
    text_button("surf-source-picker", label)
        .dropdown_caret(true)
        .w_full()
        .on_hover(hover_help(store, "output.shape-source"))
        .dropdown_menu(move |mut menu, window, cx| {
            type Entry = (String, SurfaceSourceMode, String);

            let state = &store_menu.read(cx).state;
            let Some(surf) = state.projection.surfaces.iter().find(|s| s.id == sid) else {
                return menu;
            };
            let current = (surf.source_mode, surf.source_id.clone());
            let scenes: Vec<Entry> = state
                .scenes
                .iter()
                .map(|s| (s.name.clone(), SurfaceSourceMode::Scene, s.id.clone()))
                .collect();
            let media: Vec<Entry> = state
                .media_library
                .iter()
                .map(|m| (m.name.clone(), SurfaceSourceMode::Media, m.id.clone()))
                .collect();
            let ready_made: Vec<Entry> = builtin_presets()
                .iter()
                .enumerate()
                .map(|(i, p)| (p.name.into(), SurfaceSourceMode::Builtin, i.to_string()))
                .collect();
            let saved: Vec<(String, String)> = state
                .snapshots
                .iter()
                .map(|look| (look.name.clone(), look.id.clone()))
                .collect();
            let presets: Vec<Entry> = state
                .user_presets
                .iter()
                .map(|p| (p.name.clone(), SurfaceSourceMode::User, p.id.clone()))
                .collect();

            let entry = |store: &Entity<AppStoreEntity>, sid: &str, checked, item: Entry| {
                let (name, mode, source_id) = item;
                let sid = sid.to_string();
                menu_item(store, name, checked, move |s, _| {
                    assign(s, &sid, mode, &source_id);
                })
            };

            menu = menu.item(entry(
                &store_menu,
                &sid,
                current.0 == SurfaceSourceMode::Live,
                ("Main visual".into(), SurfaceSourceMode::Live, "live".into()),
            ));
            if !scenes.is_empty() {
                menu = menu.separator().item(PopupMenuItem::label("Shape looks"));
                for item in scenes {
                    let checked = current.0 == SurfaceSourceMode::Scene && current.1 == item.2;
                    menu = menu.item(entry(&store_menu, &sid, checked, item));
                }
            }
            menu = menu.separator();
            if !saved.is_empty() {
                let (store, sid) = (store_menu.clone(), sid.clone());
                menu = menu.submenu("Saved look", window, cx, move |menu, _, _| {
                    let menu = menu.scrollable(true).max_h(px(420.0));
                    saved.iter().cloned().fold(menu, |menu, (name, look)| {
                        let sid = sid.clone();
                        menu.item(menu_item(&store, name, false, move |s, _| {
                            s.state.edit_shapes(|state| {
                                state.put_saved_look_on_shape(&look, &sid);
                            });
                        }))
                    })
                });
            }
            for (label, items) in [
                ("Picture or video", media),
                ("Ready-made look", ready_made),
                ("Your preset", presets),
            ] {
                if items.is_empty() {
                    continue;
                }
                let store = store_menu.clone();
                let sid = sid.clone();
                menu = menu.submenu(label, window, cx, move |menu, _, _| {
                    items
                        .iter()
                        .cloned()
                        .fold(menu.scrollable(true).max_h(px(420.0)), |menu, item| {
                            menu.item(entry(&store, &sid, false, item))
                        })
                });
            }
            menu
        })
}

fn render_surface_editor(
    store: &Entity<AppStoreEntity>,
    ui_state: &Entity<OutputPanelUiState>,
    cx: &App,
) -> Option<impl IntoElement> {
    let snapshot = store.read(cx);
    let state = &snapshot.state;
    let proj = &state.projection;
    let surf = selected_surface(snapshot)?;
    let sid = surf.id.clone();
    let mask_len = surf.mask_points.len();
    let selected_mask_point = proj.selected_mask_point;

    // A look used by several shapes is copied before editing, so say so up front.
    let is_shared_look = surf.source_mode == SurfaceSourceMode::Scene
        && !surf.source_id.is_empty()
        && proj
            .surfaces
            .iter()
            .filter(|s| s.source_mode == SurfaceSourceMode::Scene && s.source_id == surf.source_id)
            .count()
            > 1;

    let source_ctx = ProjectionSourceContext {
        live_state: Some(state.live_scene_snapshot()),
        media_library: &state.media_library,
        scenes: &state.scenes,
        user_presets: &state.user_presets,
        builtin_presets: builtin_presets(),
        active_scene_id: state.active_authored_scene_id(),
        active_scene_draft_state: state.active_authored_scene_draft_state(),
    };
    let source_label = if surf.source_mode == SurfaceSourceMode::Live {
        "Main visual".to_string()
    } else {
        get_projection_surface_source_meta(surf, &source_ctx).label
    };

    let edit_button = |id: &'static str, label: &'static str, icon, help, mode| {
        toggle_button(
            id,
            label,
            proj.editing_surfaces && proj.surface_edit_mode == mode,
        )
        .icon(icon)
        .w_full()
        .on_hover(hover_help(store, help))
        .on_click(act(store, move |s, _| {
            let proj = &mut s.state.projection;
            proj.editing_surfaces = !(proj.editing_surfaces && proj.surface_edit_mode == mode);
            proj.calibrating = false;
            proj.surface_edit_mode = mode;
            if s.is_editing_mask() {
                s.edit_mask();
            }
        }))
    };

    let blend = "output.shape-blend";
    let (sid_edit, sid_blend, sid_opacity) = (sid.clone(), sid.clone(), sid.clone());
    let (pulse, sid_pulse) = ("output.shape-pulse", sid.clone());
    let (sid_add, sid_del, sid_reset) = (sid.clone(), sid.clone(), sid.clone());
    let opacity = ui_state.read(cx).opacity.clone();
    let opacity_reset = opacity.clone();
    let store_opacity = store.clone();
    let store_hover = store.clone();

    Some(
        column()
            .p(px(10.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(palette::border_strong())
            .child(heading(surf.name.clone()))
            .child(
                pair()
                    .child(edit_button(
                        "sel-edit-warp-btn",
                        "Move corners",
                        IconName::Move,
                        "output.shape-edit",
                        SurfaceEditMode::Warp,
                    ))
                    .child(edit_button(
                        "sel-cut-shape-btn",
                        "Cut shape",
                        IconName::Scissors,
                        "output.shape-edit-mode",
                        SurfaceEditMode::Mask,
                    )),
            )
            .child(edit_button(
                "sel-mask-btn",
                "Mask",
                IconName::Wand,
                "output.shape-mask",
                SurfaceEditMode::Paint,
            ))
            .child(labelled("Shows", source_picker(store, &sid, source_label)))
            .child(
                text_button(
                    "surf-edit-look-btn",
                    if is_shared_look {
                        "Copy and edit this look"
                    } else {
                        "Edit this look"
                    },
                )
                .icon(IconName::Pencil)
                .on_hover(hover_help(store, "output.look-new-edit"))
                .on_click(act(store, move |s, _| {
                    s.state.edit_shapes(|state| {
                        state.author_projection_surface_scene(Some(&sid_edit), false, None)
                    });
                })),
            )
            .child(
                LumenParamRow::new(
                    opacity,
                    ParamRowConfig {
                        id: "param-surface-opacity".into(),
                        learn_id: "output.shape-opacity".into(),
                        label: "Opacity".into(),
                        formatted_value: format!("{}%", (surf.opacity * 100.0).round()).into(),
                        midi_learn_active: false,
                        is_learning: false,
                        midi_mapping_label: None,
                        disabled: false,
                    },
                )
                .on_reset(move |_, cx| {
                    opacity_reset.update(cx, |o, cx| o.cancel_drag(cx));
                    store_opacity.update(cx, |s, cx| {
                        edit_surface(s, &sid_opacity, |sf| sf.opacity = 1.0);
                        cx.notify();
                    });
                })
                .on_hover_help(move |key, _, cx| {
                    store_hover.update(cx, |s, cx| {
                        s.set_hover_help(key.map(|k| k.to_string()), cx);
                    });
                }),
            )
            .child(labelled(
                "Blend",
                segmented(
                    store,
                    "choice-blend",
                    surf.blend_mode,
                    &[
                        ("bm-screen", "Lighten", blend, BlendMode::Screen),
                        ("bm-normal", "Solid", blend, BlendMode::Normal),
                        ("bm-add", "Glow", blend, BlendMode::Add),
                        ("bm-mult", "Darken", blend, BlendMode::Multiply),
                    ],
                    move |s, mode| {
                        edit_surface(s, &sid_blend, |sf| sf.blend_mode = mode);
                    },
                ),
            ))
            .child(labelled(
                "Pulse with music",
                segmented(
                    store,
                    "choice-pulse",
                    surf.pulse,
                    &[
                        ("sp-off", "Off", pulse, SurfacePulse::Off),
                        ("sp-bass", "Kick", pulse, SurfacePulse::Bass),
                        ("sp-mid", "Mids", pulse, SurfacePulse::Mid),
                        ("sp-high", "Highs", pulse, SurfacePulse::High),
                    ],
                    move |s, part| {
                        edit_surface(s, &sid_pulse, |sf| sf.pulse = part);
                    },
                ),
            ))
            .child(
                div()
                    .id("surf-cut-points")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .on_hover(hover_help(store, "output.cut-points"))
                    .child(
                        div()
                            .flex_1()
                            .child(field_label(format!("Cut points ({mask_len})"))),
                    )
                    .child(
                        icon_button("mask-pt-del", IconName::Minus, "Remove a cut point")
                            .disabled(mask_len <= 3)
                            .on_click(act(store, move |s, _| {
                                s.state.edit_shapes(|state| {
                                    state.remove_projection_surface_mask_point(
                                        &sid_del,
                                        selected_mask_point,
                                    )
                                });
                            })),
                    )
                    .child(
                        icon_button("mask-pt-add", IconName::Plus, "Add a cut point").on_click(
                            act(store, move |s, _| {
                                s.state.edit_shapes(|state| {
                                    state.add_projection_surface_mask_point(
                                        &sid_add,
                                        selected_mask_point,
                                    )
                                });
                            }),
                        ),
                    )
                    .child(
                        icon_button("mask-pt-rst", IconName::RotateCcw, "Reset the cut").on_click(
                            act(store, move |s, _| {
                                s.state.edit_shapes(|state| {
                                    state.reset_projection_surface_mask(&sid_reset)
                                });
                            }),
                        ),
                    ),
            ),
    )
}

/// Saved shape looks, saved alignments and media.
fn render_libraries(store: &Entity<AppStoreEntity>, cx: &App) -> impl IntoElement {
    let state = &store.read(cx).state;
    let next_profile = state.projection.profiles.len() + 1;

    let looks = state.scenes.iter().map(|sc| {
        let id = |kind: &str| ElementId::Name(format!("{kind}-{}", sc.id).into());
        let live = sc.id.clone();
        let (edit, dup, del) = (live.clone(), live.clone(), live.clone());
        named_row(sc.name.clone(), palette::text_primary())
            .child(
                icon_button(id("sc-live"), IconName::Play, "Show on the main visual").on_click(
                    act(store, move |s, _| {
                        s.state.load_scene_to_live(&live);
                    }),
                ),
            )
            .child(
                icon_button(id("sc-edit"), IconName::Pencil, "Edit look").on_click(act(
                    store,
                    move |s, _| {
                        s.state.start_scene_edit(&edit);
                    },
                )),
            )
            .child(
                icon_button(id("sc-dup"), IconName::Copy, "Copy look").on_click(act(
                    store,
                    move |s, _| {
                        s.state.duplicate_scene(&dup, None, false, None);
                    },
                )),
            )
            .child(
                icon_button(id("sc-del"), IconName::Trash, "Delete look").on_click(act(
                    store,
                    move |s, _| {
                        s.state.delete_scene(&del);
                    },
                )),
            )
    });

    let profiles = state.projection.profiles.iter().map(|prof| {
        let id = |kind: &str| ElementId::Name(format!("{kind}-{}", prof.id).into());
        let (apply, del) = (prof.id.clone(), prof.id.clone());
        named_row(prof.name.clone(), palette::text_primary())
            .child(
                icon_button(id("prof-apply"), IconName::Check, "Use this alignment").on_click(act(
                    store,
                    move |s, _| {
                        s.state
                            .edit_shapes(|state| state.apply_projection_profile(&apply));
                    },
                )),
            )
            .child(
                icon_button(id("prof-del"), IconName::Trash, "Delete alignment").on_click(act(
                    store,
                    move |s, _| {
                        s.state.delete_projection_profile(&del);
                    },
                )),
            )
    });

    let media = state.media_library.iter().map(|asset| {
        let id = |kind: &str| ElementId::Name(format!("{kind}-{}", asset.id).into());
        let active = state.active_media_id.as_deref() == Some(asset.id.as_str());
        let (show, del) = (asset.id.clone(), asset.id.clone());
        named_row(
            asset.name.clone(),
            if active {
                palette::accent_bright()
            } else {
                palette::text_primary()
            },
        )
        .child(
            icon_button(id("ml-use"), IconName::Play, "Show on the main visual").on_click(act(
                store,
                move |s, _| {
                    s.state.set_active_media_asset(&show);
                    s.state
                        .set_generator(|g| g.generator_type = GeneratorType::None);
                },
            )),
        )
        .child(
            icon_button(id("ml-del"), IconName::Trash, "Remove from library").on_click(act(
                store,
                move |s, _| {
                    s.state.remove_media_asset(&del);
                },
            )),
        )
    });

    column()
        .when(!state.scenes.is_empty(), |col| {
            col.child(heading("Shape looks")).children(looks)
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(heading("Saved alignments"))
                .child(
                    text_button("save-profile-btn", "Save current")
                        .on_hover(hover_help(store, "output.save-alignment"))
                        .on_click(act(store, move |s, cx| {
                            let name = format!("Room {next_profile}");
                            let msg = match s.state.save_projection_profile(name.clone()) {
                                Some(_) => format!("Saved as {name}"),
                                None => "Nothing to save yet. Use Line up first".to_string(),
                            };
                            s.emit_command(UiCommand::TriggerToast(msg), cx);
                        })),
                ),
        )
        .children(profiles)
        .when(!state.media_library.is_empty(), |col| {
            col.child(heading("Media")).children(media)
        })
}

fn column() -> gpui_kit::Div {
    div().flex().flex_col().gap(px(8.0))
}

/// Two equal columns.
fn pair() -> gpui_kit::Div {
    div().grid().grid_cols(2).gap(px(6.0))
}

fn labelled(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(field_label(label))
        .child(control)
}

fn list_row() -> gpui_kit::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .pl(px(8.0))
        .pr(px(4.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .bg(palette::surface_elevated())
}

fn named_row(name: impl Into<SharedString>, color: Hsla) -> gpui_kit::Div {
    list_row().child(div().flex_1().min_w_0().child(row_name(name, color)))
}

fn row_name(name: impl Into<SharedString>, color: Hsla) -> impl IntoElement {
    div()
        .truncate()
        .text_size(px(12.0))
        .line_height(px(16.0))
        .text_color(color)
        .child(name.into())
}

fn badge(label: String, color: Hsla) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(color)
        .text_size(px(11.0))
        .text_color(color)
        .child(label)
}
